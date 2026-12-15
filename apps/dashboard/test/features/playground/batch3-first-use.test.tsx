import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { resolveWorkspaceChoice } from '@/shell/workspace-selection';
import { canonicalCustomerTariffSignature } from '@/lib/tariff-signature';
import { splitReasoningAndAnswer } from '@/features/playground/answer-boundary';
import SystemOnePanel, { buildSystemOnePayload, isSystemOneModelId } from '@/features/playground/components/SystemOnePanel';
import type { Workspace } from '@/shell/dashboard-context';

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const WS_DEFAULT: Workspace = {
  id: 'ws-1',
  slug: 'default',
  name: 'Default workspace',
  organization_id: 'org-1',
  organization_name: 'Personal',
};
const WS_ART: Workspace = {
  id: 'ws-2',
  slug: 'art-studio',
  name: 'Art Studio',
  organization_id: 'org-1',
  organization_name: 'Personal',
};

describe('workspace explicit payer resolution', () => {
  it('preserves explicit second workspace and never silently falls back on lost explicit workspace', () => {
    const second = resolveWorkspaceChoice({
      workspaces: [WS_DEFAULT, WS_ART],
      explicitStoredId: WS_ART.id,
    });
    expect(second.workspace?.id).toBe(WS_ART.id);
    expect(second.ambiguous).toBe(false);

    const realDefault = resolveWorkspaceChoice({
      workspaces: [WS_DEFAULT, WS_ART],
      requestedSegment: 'default',
      explicitStoredId: WS_ART.id,
    });
    expect(realDefault.workspace?.id).toBe(WS_DEFAULT.id);

    const lost = resolveWorkspaceChoice({
      workspaces: [WS_DEFAULT],
      requestedSegment: 'art-studio',
      explicitStoredId: WS_DEFAULT.id,
      operatorProjectId: WS_DEFAULT.id,
    });
    expect(lost.workspace).toBeNull();
    expect(lost.missingSegment).toBe('art-studio');

    const ambiguous = resolveWorkspaceChoice({
      workspaces: [WS_DEFAULT, WS_ART],
    });
    expect(ambiguous.workspace).toBeNull();
    expect(ambiguous.ambiguous).toBe(true);
  });
});

describe('canonicalCustomerTariffSignature', () => {
  it('ignores transient selected_at timestamps while detecting genuine rate changes', () => {
    const base = {
      id: 'google/gemini-2.5-flash',
      billing_source: 'niu_credits' as const,
      customer_pricing: {
        currency: 'USD',
        prompt_rate: '1000000000',
        completion_rate: '2000000000',
        cached_prompt_rate: null,
        cache_write_prompt_rate: null,
        reasoning_completion_rate: null,
        request_fee_nanos: '0',
        minimum_charge_nanos: '0',
        context_tiers: [],
        selected_at: '1765800001',
      },
    };
    const refreshedLater = {
      ...base,
      customer_pricing: { ...base.customer_pricing, selected_at: '1765800004' },
    };
    const repriced = {
      ...base,
      customer_pricing: { ...base.customer_pricing, prompt_rate: '1250000000', selected_at: '1765800004' },
    };
    expect(canonicalCustomerTariffSignature(base)).toBe(canonicalCustomerTariffSignature(refreshedLater));
    expect(canonicalCustomerTariffSignature(base)).not.toBe(canonicalCustomerTariffSignature(repriced));
  });
});

describe('splitReasoningAndAnswer', () => {
  it('strips stray leading </think> only at protocol boundary and preserves mid-text tags verbatim', () => {
    const stray = splitReasoningAndAnswer('\n</think>\nFinal answer is 42.', 'step 1 think');
    expect(stray.reasoning).toBe('step 1 think');
    expect(stray.content).toBe('Final answer is 42.');

    const block = splitReasoningAndAnswer('<think>internal thought</think>\nVisible reply', '');
    expect(block.reasoning).toBe('internal thought');
    expect(block.content).toBe('Visible reply');

    const codeExample = splitReasoningAndAnswer('Explain how `</think>` appears in prompts.', '');
    expect(codeExample.reasoning).toBe('');
    expect(codeExample.content).toBe('Explain how `</think>` appears in prompts.');
  });
});

describe('SystemOnePanel', () => {
  it('builds official typed question payloads (noul, choice, score, box) with assets and native headers', () => {
    const built = buildSystemOnePayload({
      model: 'typesafe/jev-1.14.0',
      stateInput: '{"message":"Refund please","photo":"img_1"}',
      questions: [
        {
          id: 'q1',
          name: 'is_billing',
          type: 'noul',
          instructions: 'Is this message about billing?',
          noulTrue: 'Mentions refund or charge',
          noulFalse: 'General chat',
          choiceOptions: [],
          scoreLevels: [],
          extraJson: '{"custom_hint":"v1"}',
        },
        {
          id: 'q2',
          name: 'tone',
          type: 'choice',
          instructions: 'What is the tone?',
          noulTrue: '',
          noulFalse: '',
          choiceOptions: [
            { id: 'c1', key: 'angry', description: 'Hostile' },
            { id: 'c2', key: 'calm', description: 'Polite' },
          ],
          scoreLevels: [],
          extraJson: '',
        },
        {
          id: 'q3',
          name: 'urgency',
          type: 'score',
          instructions: 'How urgent?',
          noulTrue: '',
          noulFalse: '',
          choiceOptions: [],
          scoreLevels: ['Can wait', 'This week', 'Today'],
          extraJson: '',
        },
        {
          id: 'q4',
          name: 'logo_box',
          type: 'box',
          instructions: 'Locate the logo.',
          noulTrue: '',
          noulFalse: '',
          choiceOptions: [],
          scoreLevels: [],
          extraJson: '',
        },
      ],
      assets: [{ id: 'a1', placeholder: 'img_1', format: 'png', dataBase64: 'AAAA' }],
      longContext: true,
      topLevelExtraJson: '{"native_ext":true}',
    });

    expect(built.headers).toEqual({
      'TypeSafe-Danger-Zone-Images': 'true',
      'TypeSafe-Danger-Zone-Long-Context': 'true',
    });
    expect(built.body).toEqual({
      model: 'typesafe/jev-1.14.0',
      state: { message: 'Refund please', photo: 'img_1' },
      questions: {
        is_billing: {
          type: 'noul',
          instructions: 'Is this message about billing?',
          criteria: { true: 'Mentions refund or charge', false: 'General chat' },
          custom_hint: 'v1',
        },
        tone: {
          type: 'choice',
          instructions: 'What is the tone?',
          criteria: { angry: 'Hostile', calm: 'Polite' },
        },
        urgency: {
          type: 'score',
          instructions: 'How urgent?',
          criteria: ['Can wait', 'This week', 'Today'],
        },
        logo_box: {
          type: 'box',
          instructions: 'Locate the logo.',
        },
      },
      assets: {
        img_1: { type: 'image', format: 'png', data_base64: 'AAAA' },
      },
      native_ext: true,
    });
  });

  it('detects TypeSafe/Jev models and submits official typed question object payload', async () => {
    expect(isSystemOneModelId('typesafe/jev-1.14.0', 'typesafe')).toBe(true);
    expect(isSystemOneModelId('google/gemini-2.5-flash', 'gemini')).toBe(false);

    const fetchMock = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          model: 'jev-1.14.0',
          answers: { is_ok: { type: 'noul', noul: 0.98 } },
          usage: { input_tokens: 42, output_tokens: 12 },
        }),
        {
          status: 200,
          headers: {
            'content-type': 'application/json',
            'x-niu-cost-nanos': '1764',
            'x-niu-cost-currency': 'USD',
          },
        },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);
    const user = userEvent.setup();
    render(<SystemOnePanel model="typesafe/jev-1.14.0" apiKey="test-token" keyId="k-1" />);
    await user.type(screen.getByLabelText(/Shared state/i), 'Hello world');
    await user.type(screen.getByLabelText(/Instructions/i), 'Is the state non-empty?');
    await user.click(screen.getByRole('button', { name: 'Run structured judgment' }));
    await waitFor(() => expect(screen.getByText(/0\.9800 \(98\.0%\)/)).toBeTruthy());
    expect(fetchMock.mock.calls[0][0]).toBe('/v1/systemone');
    const sent = JSON.parse(String(fetchMock.mock.calls[0][1].body));
    expect(sent).toEqual({
      model: 'typesafe/jev-1.14.0',
      state: 'Hello world',
      questions: {
        is_ok: {
          type: 'noul',
          instructions: 'Is the state non-empty?',
        },
      },
    });
  });
});
