import { PlatformCurrencyProvider } from '@/shell/platform-currency';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import ConnectionModelHealth from '@/features/providers/components/ConnectionModelHealth';
import { providerAvailability } from '@/features/providers/provider-setup';
import { buildResolvedModelRow } from '@/features/provider-business/provider-model-actions';
import type { ProviderOffer } from '@niu-io/sdk/admin';
import type { ProviderConnection, ProviderModel } from '@/features/providers/api';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('ConnectionModelHealth evidence-only recovery & Retry-After gating', () => {
  it('separates a saved protocol change from a one-model access grant and blocks stale reviews', async () => {
    const posts: Record<string, unknown>[] = [];
    const model = { vendor_id: 'one', alias: 'example', upstream_model: 'upstream', revision: 9, configured_enabled: true };
    let revision = 10;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/currency')) return Response.json({ data: { currency: 'USD' } });
      if (url.endsWith('/models')) return Response.json({ data: [{ ...model, revision }] });
      if (init?.method === 'POST') {
        posts.push(JSON.parse(String(init.body)));
        return Response.json({ data: { results: [{ status: 'uncertain', actual_cost_nanos: null }], probe_spent_nanos: 1 } });
      }
      return Response.json({ data: [] });
    }));
    render(
      <PlatformCurrencyProvider>
        <ConnectionModelHealth token="admin" vendorId="one" modelAlias="example" expectedRevision={4} savedRoute={model} />
      </PlatformCurrencyProvider>,
    );
    const button = () => screen.getByRole('button', { name: 'Verify this model' }) as HTMLButtonElement;
    const review = async () => {
      await waitFor(() => expect(button().disabled).toBe(false));
      fireEvent.click(button());
      const confirmation = screen.getByRole('button', { name: /Confirm verification/ }) as HTMLButtonElement;
      await waitFor(() => expect(confirmation.disabled).toBe(false));
      return confirmation;
    };
    await review();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    fireEvent.click(await review());
    await screen.findByText(/The model changed/);
    expect(posts).toHaveLength(0);
    revision = 9;
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    fireEvent.click(await review());
    await screen.findByText(/Final cost pending/);
    expect(posts).toEqual([expect.objectContaining({
      aliases: ['example'], limit: 1, expected_revision: 4, expected_model_revision: 9,
      probe_budget_authorized: true, probe_budget_cap_nanos: 2_000_000,
    })]);
  });

  it('keeps an isolated model review bound to the selected mapping, even on a pooled key', async () => {
    const posts: Record<string, unknown>[] = [];
    const onChanged = vi.fn();
    vi.stubGlobal('fetch', vi.fn(async (_url: string, init?: RequestInit) => {
      if (init?.method === 'POST') {
        posts.push(JSON.parse(String(init.body)));
        return Response.json({ data: { results: [{ status: 'skipped_changed' }], probe_spent_nanos: 0 } });
      }
      return Response.json({ data: [{ model_alias: 'example', status: 'refused', active_unhealthy: true }] });
    }));
    const view = (revision?: number) => (
      <ConnectionModelHealth token="admin" vendorId="peer" modelAlias="example"
        expectedRevision={2} expectedModelRevision={revision} onChanged={onChanged} />
    );
    const panel = render(view());
    const button = () => screen.getByRole('button', { name: 'Verify this model' }) as HTMLButtonElement;
    await screen.findByText(/Refresh the model list/);
    expect(button().disabled).toBe(true);
    panel.rerender(view(7));
    fireEvent.click(button());
    fireEvent.click(screen.getByRole('button', { name: /Confirm verification/ }));
    await screen.findByText(/Review the updated model/);
    expect(posts).toEqual([expect.objectContaining({
      aliases: ['example'], limit: 1, expected_revision: 2, expected_model_revision: 7,
    })]);
    expect(onChanged).not.toHaveBeenCalled();
    expect(button().disabled).toBe(true);
  });

  it('blocks probing during active upstream Retry-After and never renders manual clear', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json({
          data: [
            {
              vendor_id: 'v-1',
              model_alias: 'openai/qwen2.5-0.5b-instruct',
              status: 'rate_limited',
              http_status: 429,
              consecutive_failures: 1,
              last_checked_at: '2026-12-16T00:00:00Z',
              last_failure_at: '2026-12-16T00:00:00Z',
              unhealthy_until: '2026-12-16T02:00:00Z',
              retry_after_seconds: 7200,
              retry_after_until: '2026-12-16T02:00:00Z',
              retry_after_remaining_seconds: 7195,
              active_unhealthy: true,
              cooling_down: true,
              awaiting_verification: false,
              auto_recheck_state: 'scheduled',
            },
          ],
        }),
      ),
    );

    render(<ConnectionModelHealth token="admin" vendorId="v-1" expectedRevision={4} />);

    await screen.findByText(/^Rate limited$/i);
    expect(screen.getAllByText(/1h 59m|2h/i).length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByRole('button', { name: /Clear flags/i })).toBeNull();
    const verifyBtn = screen.getByRole('button', { name: /Verify models/i }) as HTMLButtonElement;
    expect(verifyBtn.disabled).toBe(true);
  });

  it('requires inline single-run budget confirmation and sends expected_revision + idempotency_key', async () => {
    const requests: Array<{ method: string; body: unknown }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: RequestInfo | URL, init?: RequestInit) => {
        const method = init?.method ?? 'GET';
        const body = init?.body ? JSON.parse(String(init.body)) : null;
        requests.push({ method, body });
        if (method === 'POST') {
          return Response.json({
            data: {
              job_id: '11111111-1111-1111-1111-111111111111',
              replayed: false,
              probed: 1,
              healthy: 1,
              unhealthy: 0,
              skipped: 0,
              probe_budget_cap_nanos: 2_000_000,
              probe_spent_nanos: 45_000,
              results: [
                {
                  alias: 'openai/qwen2.5-0.5b-instruct',
                  upstream_model: 'qwen2.5-0.5b-instruct',
                  status: 'healthy',
                  http_status: 200,
                  duration_ms: 120,
                  actual_cost_nanos: 45_000,
                },
              ],
            },
          });
        }
        return Response.json({
          data: [
            {
              vendor_id: 'v-1',
              model_alias: 'openai/qwen2.5-0.5b-instruct',
              status: 'refused',
              http_status: 403,
              consecutive_failures: 1,
              last_checked_at: '2026-12-16T00:00:00Z',
              last_failure_at: '2026-12-16T00:00:00Z',
              unhealthy_until: '2026-12-16T00:05:00Z',
              retry_after_seconds: null,
              retry_after_until: null,
              retry_after_remaining_seconds: null,
              active_unhealthy: true,
              cooling_down: false,
              awaiting_verification: true,
              auto_recheck_state: 'budget_required',
            },
          ],
        });
      }),
    );

    render(<ConnectionModelHealth token="admin" vendorId="v-1" expectedRevision={7} />);

    await screen.findByText(/Access denied · recheck/i);
    expect(screen.queryByText(/Expired backoff/i)).toBeNull();
    expect(screen.queryByRole('button', { name: /Clear flags/i })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Verify models/i }));
    await screen.findByTestId('health-probe-confirm');
    // Inline confirmation inside existing dialog, never a nested dialog
    expect(screen.queryByRole('dialog')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Confirm verification/i }));

    await waitFor(() => {
      expect(requests.some(req => req.method === 'POST')).toBe(true);
    });
    const post = requests.find(req => req.method === 'POST');
    expect(post).toBeDefined();
    expect(post?.body).toMatchObject({
      probe_budget_authorized: true,
      probe_budget_cap_nanos: 2_000_000,
      expected_revision: 7,
    });
    expect(typeof (post?.body as Record<string, unknown> | undefined)?.idempotency_key).toBe('string');
  });
});

describe('Admin provider & model availability truthfulness under upstream isolation', () => {
  it('marks providers with only isolated offers as Upstream isolated instead of Ready', () => {
    const state = providerAvailability({
      api_keys: 2,
      configured_api_keys: 2,
      enabled_api_keys: 2,
      models: 1,
      offers: 1,
      ready_offers: 0,
      isolated_offers: 1,
    });
    expect(state.usable).toBe(false);
    expect(state.isolated).toBe(true);
    expect(state.label).toBe('Upstream isolated');
  });

  it('distinguishes configured-enabled upstream-isolated models from inactive/unpriced models', () => {
    const connection: ProviderConnection = {
      id: 'v-1',
      name: 'Magnolia Local',
      adapter: 'openai',
      api_base: 'http://127.0.0.1:5607/v1',
      enabled: true,
      revision: 2,
      has_credential: true,
    };
    const model: ProviderModel = {
      id: 'm-1',
      alias: 'magnolia-local/qwen2.5-0.5b-instruct',
      public_model_id: 'openai/qwen2.5-0.5b-instruct',
      upstream_model: 'qwen2.5-0.5b-instruct',
      enabled: true,
      available: false,
      configured_enabled: true,
      upstream_isolated: true,
      health_issue: 'upstream_refused',
      revision: 1,
      capabilities: {
        supports_tool_calls: true,
        supports_streaming_tool_calls: true,
        supports_structured_output: true,
        supports_embeddings: false,
        supports_embedding_dimensions: false,
        supports_embedding_base64: false,
        supports_responses: true,
        supports_messages: true,
        supports_messages_streaming: true,
        supports_messages_tools: true,
        supports_messages_streaming_tools: true,
      },
    };
    const offer: ProviderOffer = {
      id: 'o-1',
      model_alias: 'magnolia-local/qwen2.5-0.5b-instruct',
      public_model_id: 'openai/qwen2.5-0.5b-instruct',
      revision: '1',
      active: true,
      qualified: true,
      route_ready: false,
      route_configured_enabled: true,
      upstream_isolated: true,
      health_issue: 'upstream_refused',
      currency: 'USD',
      prompt_rate: '1000',
      completion_rate: '2000',
    };

    const row = buildResolvedModelRow({
      alias: model.alias,
      entriesByAlias: new Map([[model.alias, [{ connection, model }]]]),
      offerByAlias: new Map([[model.alias, offer]]),
      retailPrices: new Map([
        [
          'openai/qwen2.5-0.5b-instruct',
          {
            currency: 'USD',
            version: '1',
            effective_from: '2026-12-01T00:00:00Z',
            schedule: {
              kind: 'text',
              prompt_rate: '1000',
              completion_rate: '2000',
              cached_prompt_rate: null,
              cache_write_prompt_rate: null,
              reasoning_completion_rate: null,
              context_tiers: [],
              minimum_charge_nanos: '0',
              request_fee_nanos: '0',
            },
          },
        ],
      ]),
      upstreamPrices: new Map(),
      commercialEnabled: true,
      platformCurrency: 'USD',
      connections: [connection],
    });

    expect(row.isActive).toBe(false);
    expect(row.isConfiguredEnabled).toBe(true);
    expect(row.isUpstreamIsolated).toBe(true);
    expect(row.healthIssue).toBe('upstream_refused');
    expect(row.offer).not.toBeNull();
    expect(row.retail).not.toBeNull();
    expect(row.offerActiveButMissingRetail).toBe(false);
  });
});
