import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import CredentialCooldown from '../../../app/features/providers/components/CredentialCooldown';
import GatewayRequestDetailSheet, {
  buildReplayCurl,
  type GatewayRequest,
} from '../../../app/features/executions/components/GatewayRequestDetailSheet';
import RoutingPreviewDialog from '../../../app/features/routing/RoutingPreviewDialog';
import type { NiuAdminClient, WorkspaceModelPool } from '@niu-io/sdk';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('CredentialCooldown', () => {
  it('renders generalized gateway-safe-cooldown-v2 active state and clears cooldown via DELETE', async () => {
    const calls: Array<{ url: string; method: string }> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? 'GET';
        calls.push({ url, method });
        if (method === 'DELETE') {
          return new Response(
            JSON.stringify({
              data: {
                policy_revision: 'gateway-safe-cooldown-v2',
                failure_threshold: 3,
                window_seconds: 60,
                cooldown_seconds: 60,
                active: false,
                cooldown_until: null,
                qualifying_failures: 0,
              },
            }),
            { status: 200, headers: { 'content-type': 'application/json' } },
          );
        }
        return new Response(
          JSON.stringify({
            data: {
              policy_revision: 'gateway-safe-cooldown-v2',
              failure_threshold: 3,
              window_seconds: 60,
              cooldown_seconds: 60,
              active: true,
              cooldown_until: '2026-12-02T14:00:00Z',
              qualifying_failures: 3,
            },
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        );
      }),
    );

    const onChanged = vi.fn();
    render(
      <CredentialCooldown token="admin-token" vendorId="vendor-123" onChanged={onChanged} />,
    );

    await screen.findByText(/New requests temporarily paused by circuit breaker/i);
    const clearButton = screen.getByRole('button', { name: /Clear cooldown/i });
    fireEvent.click(clearButton);

    await screen.findByText(/No active cooldown/i);
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(calls.some((c) => c.method === 'DELETE' && c.url.endsWith('/vendor-123/cooldown'))).toBe(true);
  });
});

describe('GatewayRequestDetailSheet diagnostics and cURL export', () => {
  it('builds safe replay cURL commands with $NIU_API_KEY placeholder across protocols', () => {
    const chatCurl = buildReplayCurl(
      { model: 'openai/gpt-4o', messages: [{ role: 'user', content: 'hi' }] },
      'openai/gpt-4o',
    );
    expect(chatCurl).toContain('/v1/chat/completions');
    expect(chatCurl).toContain('Authorization: Bearer $NIU_API_KEY');
    expect(chatCurl).toContain('openai/gpt-4o');

    const msgCurl = buildReplayCurl(
      { model: 'anthropic/claude-sonnet-4', max_tokens: 128, system: 'be brief', messages: [{ role: 'user', content: 'hi' }] },
      'anthropic/claude-sonnet-4',
    );
    expect(msgCurl).toContain('/v1/messages');
    expect(msgCurl).toContain('anthropic-version: 2023-06-01');

    const geminiCurl = buildReplayCurl(
      { contents: [{ role: 'user', parts: [{ text: 'hi' }] }] },
      'google/gemini-2.5-flash',
    );
    expect(geminiCurl).toContain('/v1beta/models/google/gemini-2.5-flash:generateContent');
  });

  it('renders clean AI1 268 incomplete-request summary without upstream 401 dumps, empty tokens, or fake next steps', () => {
    const req: GatewayRequest = {
      attempt_id: '11111111-1111-1111-1111-111111111111',
      operation_id: '22222222-2222-2222-2222-222222222222',
      api_key_id: null,
      key_name: null,
      invocation_source: 'workspace_session',
      task_id: null,
      task_evidence: null,
      model: 'Qwen2.5-0.5B-Instruct',
      provider_model: null,
      created_at: '2026-12-15T03:28:40.891Z',
      dispatched_at: '2026-12-15T03:28:40.891Z',
      completed_at: '2026-12-15T03:28:40.910Z',
      duration_ms: 19,
      execution: 'confirmed_not_executed',
      failure: {
        kind: 'upstream_http_error',
        upstream_http_status: 401,
        transport_phase: 'response_headers',
      },
      customer_charge_currency: null,
      customer_charge_nanos: null,
      customer_charge_status: 'not_charged',
      outstanding_hold_nanos: '0',
      outstanding_hold_currency: 'USD',
      subsequent_success_at: '2026-12-15T03:43:12.000Z',
      usage_confidence: 'unknown',
      prompt_tokens: null,
      completion_tokens: null,
    };

    render(
      <MemoryRouter>
        <GatewayRequestDetailSheet
          selectedRequest={req}
          onClose={() => {}}
          detailHeading={{ current: null }}
          detailSheet={{ current: null }}
          requestOpener={{ current: null }}
          requestDurationLabel={() => 'Gateway latency'}
          requestLatency={() => '19 ms'}
          requestCharge={() => 'Not charged'}
          workspaceSegment="default"
          workspaceRoot="/workspaces/default"
          keyPublicSlug={() => undefined}
          token="tok"
          organization="org-1"
          project="proj-1"
          admissionDenial={null}
          failureNextStep={() => 'Review the recorded upstream status and routing.'}
          timestamp={(v) => v}
          requestedKeyName={null}
          payloadLoading={false}
          payloadOwner="id"
          payloadIdentity="id"
          payloadError=""
          onRetryPayload={() => {}}
          payload={null}
          canGoPrevious={false}
          canGoNext={false}
          onPrevious={() => {}}
          onNext={() => {}}
        />
      </MemoryRouter>,
    );

    expect(screen.getByRole('heading', { name: 'Request did not complete' })).toBeTruthy();
    expect(screen.getByText('This request did not execute')).toBeTruthy();
    expect(screen.getByText('Remaining hold')).toBeTruthy();
    expect(screen.getAllByText('$0.00').length).toBe(2);
    expect(screen.getByText('Subsequent request')).toBeTruthy();
    expect(screen.queryByText(/Review the recorded upstream/i)).toBeNull();
    expect(screen.queryByText(/Next steps/i)).toBeNull();
    expect(screen.queryByText(/Input tokens/i)).toBeNull();
    expect(screen.queryByText(/Provider 401/i)).toBeNull();
    expect(screen.getAllByRole('button', { name: 'Close' }).length).toBeGreaterThanOrEqual(2);
  });

  it('displays attempt ID, operation ID retry-chain link, task ID, and Copy as cURL for completed requests', () => {
    const req: GatewayRequest = {
      attempt_id: '11111111-1111-1111-1111-111111111111',
      operation_id: '22222222-2222-2222-2222-222222222222',
      api_key_id: null,
      key_name: 'ci-agent',
      task_id: 'build-job-42',
      task_evidence: null,
      model: 'openai/gpt-4o',
      provider_model: 'gpt-4o-2024-11-20',
      created_at: '2026-12-02T12:00:00Z',
      dispatched_at: '2026-12-02T12:00:00Z',
      completed_at: '2026-12-02T12:00:01Z',
      duration_ms: 850,
      execution: 'confirmed_completed',
      failure: null,
      customer_charge_currency: 'USD',
      customer_charge_nanos: '54000',
      customer_charge_status: 'charged',
      usage_confidence: 'provider_reported',
      prompt_tokens: '42',
      completion_tokens: '6',
    };

    render(
      <MemoryRouter>
        <GatewayRequestDetailSheet
          selectedRequest={req}
          onClose={() => {}}
          detailHeading={{ current: null }}
          detailSheet={{ current: null }}
          requestOpener={{ current: null }}
          requestDurationLabel={() => 'Gateway latency'}
          requestLatency={() => '850 ms'}
          requestCharge={() => '$0.000054'}
          workspaceSegment="default"
          workspaceRoot="/workspaces/default"
          keyPublicSlug={() => undefined}
          token="tok"
          organization="org-1"
          project="proj-1"
          admissionDenial={null}
          failureNextStep={() => 'No action is required on this workspace.'}
          timestamp={(v) => v}
          requestedKeyName={null}
          payloadLoading={false}
          payloadOwner="id"
          payloadIdentity="id"
          payloadError=""
          onRetryPayload={() => {}}
          payload={{
            request: { model: 'openai/gpt-4o', messages: [{ role: 'user', content: 'ping' }] },
            response: '{}',
            content_type: 'application/json',
            complete: true,
            truncated: false,
            expires_at: '2026-12-03T12:00:00Z',
          }}
          canGoPrevious={false}
          canGoNext={false}
          onPrevious={() => {}}
          onNext={() => {}}
        />
      </MemoryRouter>,
    );

    expect(screen.queryByText('11111111-1111-1111-1111-111111111111')).toBeNull();
    expect(screen.queryByText('22222222-2222-2222-2222-222222222222')).toBeNull();
    expect(screen.getByText('build-job-42')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /Timing & cache details/i }));
    expect(screen.getByRole('button', { name: /Copy attempt ID/i })).toBeTruthy();
    expect(screen.getByRole('button', { name: /Copy operation ID/i })).toBeTruthy();
    const retryLink = screen.getByRole('link', { name: /View retry chain/i });
    expect(retryLink.getAttribute('href')).toContain('operationId=22222222-2222-2222-2222-222222222222');
    expect(screen.getByRole('button', { name: /Copy as cURL/i })).toBeTruthy();
  });
});

describe('RoutingPreviewDialog', () => {
  it('runs workspace routing preview and renders candidate eligibility without native select', async () => {
    const previewWorkspaceReviewPool = vi.fn().mockResolvedValue({
      data: {
        configuration_valid: true,
        persisted: false,
        live_model_verification: 'not_performed',
        candidate_count: 2,
        rule_count: 0,
        simulation: {
          protocol: 'chat',
          matched_rule: null,
          outcome: 'candidates',
          selection_basis: 'priority_weight',
          selected_path: null,
          selected_candidate: 'openai/gpt-4o',
          fallback_reason: null,
          price_evaluation: null,
          decision: null,
          live_dispatch: false,
          candidates: [
            {
              alias: 'openai/gpt-4o',
              priority: 1,
              weight: 100,
              eligible: true,
              exclusion_reason: null,
              selection_weight: { numerator: 100, denominator: 100 },
              estimated_customer_charge_nanos: null,
              price_unknown_reason: null,
            },
            {
              alias: 'anthropic/claude-sonnet-4',
              priority: 0,
              weight: 50,
              eligible: false,
              exclusion_reason: 'protocol_not_supported',
              selection_weight: { numerator: 0, denominator: 100 },
              estimated_customer_charge_nanos: null,
              price_unknown_reason: null,
            },
          ],
        },
      },
    });
    const client = { previewWorkspaceReviewPool } as unknown as NiuAdminClient;
    const pool: WorkspaceModelPool = {
      slug: 'coding',
      name: 'Coding Pool',
      description: '',
      enabled: true,
      revision: 1,
      candidates: [
        { alias: 'openai/gpt-4o', priority: 1, weight: 100, enabled: true },
        { alias: 'anthropic/claude-sonnet-4', priority: 0, weight: 50, enabled: true },
      ],
    };

    const { container } = render(
      <RoutingPreviewDialog
        open
        onOpenChange={() => {}}
        triggerRef={{ current: null }}
        client={client}
        workspace="11111111-1111-1111-1111-111111111111"
        pool={pool}
      />,
    );

    expect(container.querySelector('select')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Run preview/i }));

    await waitFor(() => {
      expect(previewWorkspaceReviewPool).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText('protocol_not_supported')).toBeTruthy();
    expect(screen.getByText('100/100')).toBeTruthy();
  });
});
