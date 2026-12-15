import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import { useState } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import AdminRequestsPage from '../../../app/features/activity/AdminRequestsPage';
import { useLocale as useUILocale } from '../../../app/shell/ui-locale';

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

let fetchSpy: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  localStorage.setItem('niu-dashboard-locale', 'en');
  fetchSpy = vi.spyOn(globalThis, 'fetch');
});

afterEach(() => {
  fetchSpy.mockRestore();
});

function LocaleStabilityProbe({
  seenT,
  seenFormat,
  seenSetLocale,
}: {
  seenT: Set<unknown>;
  seenFormat: Set<unknown>;
  seenSetLocale: Set<unknown>;
}) {
  const [count, setCount] = useState(0);
  const { t, format, setLocale } = useUILocale();
  seenT.add(t);
  seenFormat.add(format);
  seenSetLocale.add(setLocale);
  return (
    <button type="button" onClick={() => setCount(c => c + 1)}>
      {t('Tick')} {count}
    </button>
  );
}

it('keeps useUILocale t/format/setLocale referentially stable across re-renders', async () => {
  const seenT = new Set<unknown>();
  const seenFormat = new Set<unknown>();
  const seenSetLocale = new Set<unknown>();

  const user = userEvent.setup();
  render(
    <LocaleStabilityProbe seenT={seenT} seenFormat={seenFormat} seenSetLocale={seenSetLocale} />,
  );
  await user.click(screen.getByRole('button'));
  await user.click(screen.getByRole('button'));
  expect(seenT.size).toBe(1);
  expect(seenFormat.size).toBe(1);
  expect(seenSetLocale.size).toBe(1);
});

it('fetches list and evidence once without looping when opened directly with ?ref and ?workspace', async () => {
  const listUrls: string[] = [];
  const detailUrls: string[] = [];

  fetchSpy.mockImplementation(async input => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
    if (url.includes('/api/v1/admin/requests/run-1000')) {
      detailUrls.push(url);
      return jsonResponse({
        data: {
          reference: 'run-1000',
          customer_name: 'Camellia',
          customer_slug: 'shan-cha',
          workspace_name: 'Default',
          workspace_slug: 'shan-cha',
          attempt_count: 1,
          attempts: [
            {
              reference: 'run-1000',
              attempt_index: 1,
              model_alias: 'openai/qwen3-local',
              routed_model_alias: 'magnolia/qwen3-local',
              provider_model: 'qwen3-local',
              provider_name: 'Magnolia',
              provider_slug: 'magnolia',
              credential_short_label: 'K-01',
              credential_alias: 'Magnolia Key',
              credential_last4: '-002',
              execution: 'confirmed_completed',
              usage_confidence: 'confirmed',
              settlement: 'settled',
              http_status: 200,
              latency_ms: 42,
              created_at: '2026-12-16T00:54:51Z',
              completed_at: '2026-12-16T00:54:51Z',
              prompt_tokens: 41,
              completion_tokens: 7,
              cached_prompt_tokens: 24,
              reasoning_completion_tokens: null,
              cache_write_prompt_tokens: null,
              customer_charge_nanos: '55000',
              customer_charge_currency: 'USD',
              provider_cost_nanos: '27500',
              provider_cost_currency: 'USD',
              settlement_certainty: 'verified',
              reconciliation_status: 'not_required',
              applied_time_band: null,
              agreement_timezone: 'Asia/Shanghai',
            },
          ],
        },
      });
    }
    if (url.includes('/api/v1/admin/requests?')) {
      listUrls.push(url);
      return jsonResponse({
        summary: {
          total_requests: 1,
          direct_completed: 1,
          auto_failover: 0,
          not_executed: 0,
          pending_verification: 0,
          prompt_tokens: '41',
          completion_tokens: '7',
          cached_prompt_tokens: '24',
          customer_charges: [{ currency: 'USD', amount_nanos: '55000' }],
          provider_payables: [{ currency: 'USD', amount_nanos: '27500' }],
        },
        workspaces: [
          {
            workspace_slug: 'shan-cha',
            workspace_name: 'Default',
            customer_slug: 'shan-cha',
            customer_name: 'Camellia',
          },
        ],
        data: [
          {
            reference: 'run-1000',
            created_at: '2026-12-16T00:54:51Z',
            customer_name: 'Camellia',
            customer_slug: 'shan-cha',
            workspace_name: 'Default',
            workspace_slug: 'shan-cha',
            model_alias: 'openai/qwen3-local',
            routed_model_alias: 'magnolia/qwen3-local',
            provider_name: 'Magnolia',
            provider_slug: 'magnolia',
            credential_short_label: 'K-01',
            credential_last4: '-002',
            http_status: 200,
            latency_ms: 42,
            attempt_count: 1,
            outcome: 'direct_completed',
            prompt_tokens: 41,
            completion_tokens: 7,
            cached_prompt_tokens: 24,
            reasoning_completion_tokens: null,
            cache_write_prompt_tokens: null,
            customer_charge_nanos: '55000',
            customer_charge_currency: 'USD',
            provider_cost_nanos: '27500',
            provider_cost_currency: 'USD',
            settlement_certainty: 'verified',
            reconciliation_status: 'not_required',
          },
        ],
        next_before: null,
      });
    }
    throw new Error(`Unexpected fetch URL: ${url}`);
  });

  const user = userEvent.setup();
  render(
    <MemoryRouter initialEntries={['/admin/requests?ref=run-1000&workspace=shan-cha']}>
      <Routes>
        <Route path="/admin/requests" element={<AdminRequestsPage token="admin-token" />} />
      </Routes>
    </MemoryRouter>,
  );

  const dialog = await screen.findByRole('dialog');
  await within(dialog).findByText(/Route branch/);
  expect(within(dialog).getByText(/magnolia\/qwen3-local/)).toBeTruthy();
  expect(within(dialog).getByText(/24 cached/)).toBeTruthy();

  await new Promise(resolve => setTimeout(resolve, 150));
  expect(listUrls).toHaveLength(1);
  expect(detailUrls).toHaveLength(1);

  await user.click(within(dialog).getAllByRole('button', { name: 'Close' })[0]);
  await waitFor(() => {
    expect(screen.queryByRole('dialog')).toBeNull();
  });
  expect(listUrls).toHaveLength(1);
  expect(detailUrls).toHaveLength(1);
});
