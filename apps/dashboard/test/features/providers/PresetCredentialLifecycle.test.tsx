import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ProviderConnection } from '../../../app/features/providers/api';
import {
  matchesProviderOrModelQuery,
  providerPreset,
} from '../../../app/features/providers/provider-presets';
import {
  describeKeyStatus,
  resolveConnectFeedback,
  resolveReplaceFeedback,
  resolveResumeFeedback,
} from '../../../app/features/providers/components/key-display';
import PresetKeyDialog from '../../../app/features/providers/components/PresetKeyDialog';
import PauseKeyDialog from '../../../app/features/providers/components/PauseKeyDialog';
import ProviderList from '../../../app/features/providers/ProviderList';

const refreshWorkspace = vi.fn(async () => {});
vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'test-admin-token',
    organization: { id: 'org-1', name: 'Test Org' },
    refreshWorkspace,
  }),
}));

function jsonResponse(payload: unknown, status = 200) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

const googleDescriptor = {
  id: 'google' as const,
  name: 'Google AI Studio',
  protocol: 'gemini' as const,
  api_base: 'https://generativelanguage.googleapis.com/v1beta',
  website: 'https://aistudio.google.com/apikey',
  api_key_url: 'https://aistudio.google.com/apikey',
  api_key_url_kind: 'direct' as const,
  model_families: ['google', 'gemini', 'gemma', 'imagen', 'veo'],
  known_model_names: [],
  price_support: 'official_catalog_unqualified' as const,
  price_source: 'https://ai.google.dev/gemini-api/docs/pricing',
  adapter_version: '2026-11-06.1',
  capabilities: ['official_endpoint'],
  price_currency: null,
};

const qiniuDescriptor = {
  id: 'qiniu' as const,
  name: 'Qiniu',
  protocol: 'openai' as const,
  api_base: 'https://api.qnaigc.com/v1',
  website: 'https://developer.qiniu.com/aitokenapi/13379/real-time-ai-interface-api',
  api_key_url: 'https://portal.qiniu.com/ai-inference/api-key',
  api_key_url_kind: 'direct' as const,
  model_families: ['qiniu', 'conatus'],
  known_model_names: [],
  price_support: 'official_page_json' as const,
  price_source: 'https://www.qiniu.com/ai/models',
  adapter_version: '2026-11-06.1',
  capabilities: ['public_model_square'],
  price_currency: 'CNY',
};

const fastrouterDescriptor = {
  id: 'fastrouter' as const,
  name: 'FastRouter',
  protocol: 'openai' as const,
  api_base: 'https://fastrouter.wecitytech.com/v1',
  website: 'https://fastrouter-docs.wecitytech.com/en/',
  api_key_url: 'https://fastrouter-docs.wecitytech.com/en/docs/quickstart/get-api-key',
  api_key_url_kind: 'guide' as const,
  model_families: ['fastrouter'],
  known_model_names: [],
  price_support: 'requires_qualification' as const,
  price_source: 'https://fastrouter.wecitytech.com/api/pricing',
  adapter_version: '2026-11-06.1',
  capabilities: ['anonymous_price_feed'],
  price_currency: null,
};

const babelarkDescriptor = {
  id: 'babelark' as const,
  name: 'BabelArk',
  protocol: 'openai' as const,
  api_base: 'https://api.babelark.ai/v1',
  website: 'https://api.babelark.ai',
  model_families: ['babelark'],
  known_model_names: [],
  price_support: 'native_ratios' as const,
  price_source: 'https://api.babelark.ai/api/pricing',
  adapter_version: '2026-11-06.1',
  capabilities: ['native_ratios'],
  price_currency: null,
};

beforeEach(() => {
  refreshWorkspace.mockClear();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('niu-b5il.43: version-agnostic provider and model search', () => {
  it('matches Gemini, dashed IDs, spaced display names, and full catalog IDs before and after setup', () => {
    const preset = providerPreset(googleDescriptor);
    for (const q of ['Gemini', 'gemini-3.8-flash', 'Gemini 3.8 Flash', 'google/gemini-3.8-flash']) {
      expect(
        matchesProviderOrModelQuery(q, {
          id: preset.id,
          name: preset.name,
          integrationType: preset.id,
          preset,
        }),
      ).toBe(true);
    }
    expect(
      matchesProviderOrModelQuery('zzz-nonexistent-model', {
        id: preset.id,
        name: preset.name,
        integrationType: preset.id,
        preset,
      }),
    ).toBe(false);
    // Configured distributor matches when it actually serves the model in knownModelNames.
    expect(
      matchesProviderOrModelQuery('Gemini 3.8 Flash', {
        id: 'prov-or',
        name: 'OpenRouter',
        integrationType: 'openrouter',
        knownModelNames: ['google/gemini-3.8-flash'],
      }),
    ).toBe(true);
  });
});

describe('niu-b5il.44: verified official API key acquisition links', () => {
  it('uses Qiniu direct key URL, FastRouter guide label, and omits BabelArk API root', () => {
    const qiniu = render(
      <PresetKeyDialog
        mode="connect"
        preset={providerPreset(qiniuDescriptor)}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    const qiniuLink = screen.getByRole('link', { name: 'Get key' });
    expect(qiniuLink.getAttribute('href')).toBe('https://portal.qiniu.com/ai-inference/api-key');
    qiniu.unmount();

    const fr = render(
      <PresetKeyDialog
        mode="connect"
        preset={providerPreset(fastrouterDescriptor)}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    const frLink = screen.getByRole('link', { name: 'How to get' });
    expect(frLink.getAttribute('href')).toBe(
      'https://fastrouter-docs.wecitytech.com/en/docs/quickstart/get-api-key',
    );
    fr.unmount();

    const ba = render(
      <PresetKeyDialog
        mode="connect"
        preset={providerPreset(babelarkDescriptor)}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    expect(screen.queryByRole('link')).toBeNull();
    ba.unmount();
  });

  it('never borrows official preset links for custom non-preset endpoints during replacement', () => {
    const customConn: ProviderConnection = {
      id: 'conn-custom',
      name: 'Google AI Studio',
      adapter: 'gemini',
      api_base: 'https://my-proxy.example.com/v1beta',
      enabled: true,
      revision: 2,
      has_credential: true,
      key_ordinal: 1,
      credential_hint: '•••• 1234',
      integration_type: 'custom',
    };
    render(
      <PresetKeyDialog
        mode="replace"
        providerName="Google AI Studio"
        preset={providerPreset(googleDescriptor)}
        connection={customConn}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    expect(screen.queryByRole('link')).toBeNull();
  });
});

describe('Key status, paused replacement copy, and idempotent outcome honesty', () => {
  it('only prompts key replacement on explicit credential_rejected/disabled, never on 451 or retry exhaustion, and cooldown states next check', () => {
    const base: ProviderConnection = {
      id: 'k1',
      name: 'Google',
      adapter: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com/v1beta',
      enabled: true,
      revision: 1,
      has_credential: true,
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
    };

    const regionRestricted = describeKeyStatus(
      {
        ...base,
        last_verification_error_code: 'region_or_access_restricted',
        last_verification_error: 'RAW ENGLISH UPSTREAM TEXT THAT MUST NEVER APPEAR',
      },
      [base],
      'zh-CN',
    );
    expect(regionRestricted.primaryLine).not.toContain('替换');
    expect(regionRestricted.secondaryLine).not.toContain('RAW ENGLISH');
    expect(regionRestricted.secondaryLine).toContain('不代表密钥无效');

    const cooling = describeKeyStatus(
      {
        ...base,
        cooling_down: true,
        cooldown_until: '2026-12-14T15:30:00Z',
      },
      [base],
      'en-US',
      { nowMs: Date.parse('2026-12-14T15:00:00Z') },
    );
    expect(cooling.primaryLine).toContain('Cooling down · next check');
    expect(cooling.primaryLine).not.toMatch(/recover/i);

    const pausedReplacing = describeKeyStatus(
      {
        ...base,
        enabled: false,
        pending_operation: 'replace',
      },
      [base],
      'en-US',
    );
    expect(pausedReplacing.secondaryLine).toContain('Key stays paused while verifying');
    expect(pausedReplacing.secondaryLine).not.toContain('Current key stays active');

    // niu-b5il.48 (P0): a failed replacement candidate (`active_job.operation === 'replace'`)
    // MUST NEVER mark an active healthy current key as rejected/danger or prompt replacement!
    const failedReplaceOnActive = describeKeyStatus(
      {
        ...base,
        enabled: true,
        verification_status: 'verified',
        active_job: {
          id: 'job-fail-replace',
          operation: 'replace',
          status: 'failed',
          attempts: 1,
          max_attempts: 12,
          last_error_code: 'credential_rejected',
        },
      },
      [base],
      'zh-CN',
    );
    expect(failedReplaceOnActive.tone).toBe('default');
    expect(failedReplaceOnActive.primaryLine).toBe('已验证 · 尚无业务调用');
    expect(failedReplaceOnActive.primaryLine).not.toContain('无效');
    expect(failedReplaceOnActive.primaryLine).not.toContain('替换');
    expect(failedReplaceOnActive.secondaryLine).toBe('上次换钥未成功，原密钥未变。');

    // Failed replacement on a paused key keeps paused state + neutral secondary note.
    const failedReplaceOnPaused = describeKeyStatus(
      {
        ...base,
        enabled: false,
        verification_status: 'verified',
        active_job: {
          id: 'job-fail-replace-paused',
          operation: 'replace',
          status: 'failed',
          attempts: 1,
          max_attempts: 12,
          last_error_code: 'credential_rejected',
        },
      },
      [base],
      'zh-CN',
    );
    expect(failedReplaceOnPaused.tone).toBe('paused');
    expect(failedReplaceOnPaused.primaryLine).toContain('已暂停');
    expect(failedReplaceOnPaused.primaryLine).not.toContain('无效');
    expect(failedReplaceOnPaused.secondaryLine).toBe('上次换钥未成功，原密钥未变。');

    // Independent current-key rejection is STILL shown cleanly alongside failed replacement note.
    const independentCurrentKeyRejected = describeKeyStatus(
      {
        ...base,
        enabled: true,
        verification_status: 'failed',
        last_verification_error_code: 'credential_rejected',
        active_job: {
          id: 'job-fail-replace-2',
          operation: 'replace',
          status: 'failed',
          attempts: 1,
          max_attempts: 12,
          last_error_code: 'credential_rejected',
        },
      },
      [base],
      'zh-CN',
    );
    expect(independentCurrentKeyRejected.tone).toBe('danger');
    expect(independentCurrentKeyRejected.primaryLine).toBe('密钥无效 · 请替换密钥');
  });

  it('never treats idempotent outcomes as success when job is running, failed, or canceled, and keeps paused replace copy accurate', () => {
    const failConnect = resolveConnectFeedback(
      'Google AI Studio',
      {
        outcome: 'idempotent',
        job: {
          id: 'j1',
          operation: 'connect',
          status: 'failed',
          attempts: 1,
          max_attempts: 12,
          last_error_code: 'credential_rejected',
        },
      },
      'en-US',
    );
    expect(failConnect.error).toBeTruthy();
    expect(failConnect.banner).toBeUndefined();

    const runningReplacePaused = resolveReplaceFeedback(
      'Google AI Studio',
      {
        outcome: 'idempotent',
        job: {
          id: 'j2',
          operation: 'replace',
          status: 'running',
          attempts: 1,
          max_attempts: 12,
        },
      },
      true,
      'en-US',
    );
    expect(runningReplacePaused.banner).toContain('remains paused');
    expect(runningReplacePaused.banner).not.toContain('continues uninterrupted');

    const failResume = resolveResumeFeedback(
      'Key 1 · •••• 7K2P',
      {
        outcome: 'idempotent',
        job: {
          id: 'j3',
          operation: 'resume',
          status: 'failed',
          attempts: 1,
          max_attempts: 12,
          last_error_code: 'region_or_access_restricted',
        },
      },
      'en-US',
    );
    expect(failResume.error).toContain('region');
    expect(failResume.banner).toBeUndefined();
  });
});

describe('PresetKeyDialog interrupted submit, 451 preservation, and 409 refresh honesty', () => {
  it('reconciles interrupted submit read-only via /jobs and makes terminal failed state recoverable without resending POST', async () => {
    let posts = 0;
    let sawIdemHeader = '';
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'POST') {
          posts += 1;
          const headers = init?.headers as Record<string, string> | undefined;
          sawIdemHeader = headers?.['Idempotency-Key'] ?? '';
          throw new TypeError('Connection reset');
        }
        if (path.startsWith('/api/v1/admin/providers/jobs?')) {
          expect(path).toContain(`idempotency_key=${encodeURIComponent(sawIdemHeader)}`);
          return jsonResponse({
            data: {
              id: 'job-1',
              operation: 'connect',
              status: 'failed',
              attempts: 1,
              max_attempts: 12,
              last_error_code: 'credential_rejected',
            },
            vendor: null,
          });
        }
        throw new Error(`Unexpected ${method} ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <PresetKeyDialog
        mode="connect"
        preset={providerPreset(googleDescriptor)}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    await user.type(screen.getByLabelText('API key'), 'AIzaSyTestBadKey1234');
    await user.click(screen.getByRole('button', { name: 'Confirm' }));

    expect((await screen.findByRole('alert')).textContent).toMatch(/rejected this API key/i);
    expect(posts).toBe(1);
    expect(sawIdemHeader).toBeTruthy();
    // Input is cleared & ready for a new key.
    expect((screen.getByLabelText('API key') as HTMLInputElement).value).toBe('');
  });

  it('preserves input on HTTP 451 region_or_access_restricted and reports 409 reload failure honestly', async () => {
    const conn: ProviderConnection = {
      id: 'conn-1',
      name: 'Google AI Studio',
      adapter: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com/v1beta',
      enabled: false,
      revision: 3,
      has_credential: true,
      key_ordinal: 1,
      credential_hint: '•••• 1111',
      integration_type: 'google',
    };
    let mode: '451' | '409' = '451';
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = String(input);
        const method = init?.method ?? 'GET';
        if (method === 'POST' && mode === '451') {
          return jsonResponse(
            {
              error: {
                type: 'region_or_access_restricted',
                message: 'Region blocked',
              },
            },
            422,
          );
        }
        if (method === 'POST' && mode === '409') {
          return jsonResponse({ error: { type: 'conflict', message: 'Conflict' } }, 409);
        }
        if (path === '/api/v1/admin/providers/connections') {
          throw new TypeError('Offline');
        }
        throw new Error(`Unexpected ${method} ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <PresetKeyDialog
        mode="replace"
        providerName="Google AI Studio"
        preset={providerPreset(googleDescriptor)}
        connection={conn}
        token="t"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    // Paused target copy must NOT claim service continues.
    expect(screen.getByText(/remains paused and will not resume automatically/i)).toBeTruthy();

    await user.type(screen.getByLabelText('New API key'), 'AIzaSyNewKey9999');
    await user.click(screen.getByRole('button', { name: 'Confirm' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/region or network policy/i);
    // Input preserved on HTTP 451!
    expect((screen.getByLabelText('New API key') as HTMLInputElement).value).toBe('AIzaSyNewKey9999');

    // Now test HTTP 409 when reload fails -> must show honest error + Retry!
    mode = '409';
    await user.click(screen.getByRole('button', { name: 'Confirm' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(
      /Could not reload the latest target key state/i,
    );
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
  });
});

describe('PauseKeyDialog live impact and Cancel focus', () => {
  it('defaults focus to Cancel on interruption and refreshes in place on 409 pause_impact_changed', async () => {
    const conn: ProviderConnection = {
      id: 'conn-1',
      name: 'Google AI Studio',
      adapter: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com/v1beta',
      enabled: true,
      revision: 4,
      has_credential: true,
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
    };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = String(input);
        const method = init?.method ?? 'GET';
        if (path.endsWith('/impact') && method === 'GET') {
          return jsonResponse({
            data: {
              vendor_id: 'conn-1',
              revision: 4,
              key_ordinal: 1,
              credential_hint: '•••• 7K2P',
              enabled: true,
              remaining_active_keys: 0,
              taken_over_models: [],
              interrupted_models: [{ model_id: 'google/gemini-3.8-flash', backup_count: 0 }],
              has_interruption: true,
            },
          });
        }
        if (path.endsWith('/pause') && method === 'POST') {
          return jsonResponse(
            {
              error: { type: 'pause_impact_changed', message: 'Impact changed' },
              impact: {
                vendor_id: 'conn-1',
                revision: 5,
                key_ordinal: 1,
                credential_hint: '•••• 7K2P',
                enabled: true,
                remaining_active_keys: 0,
                taken_over_models: [],
                interrupted_models: [
                  { model_id: 'google/gemini-3.8-flash', backup_count: 0 },
                  { model_id: 'google/gemini-2.5-pro', backup_count: 0 },
                ],
                has_interruption: true,
              },
            },
            409,
          );
        }
        throw new Error(`Unexpected ${method} ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <PauseKeyDialog
        token="t"
        connection={conn}
        onClose={vi.fn()}
        onPaused={vi.fn()}
      />,
    );

    expect(await screen.findByText(/google\/gemini-3\.8-flash/)).toBeTruthy();
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' })),
    );

    await user.click(screen.getByRole('button', { name: 'Pause' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/Backup coverage changed concurrently/i);
    expect(screen.getByText(/google\/gemini-2\.5-pro/)).toBeTruthy();
  });
});

describe('ProviderList directory search and shared Button compliance', () => {
  it('renders + Add key with shared shadcn Button and finds unconfigured Google via full catalog ID', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/admin/providers/presets') {
          return jsonResponse({
            data: [googleDescriptor, qiniuDescriptor, fastrouterDescriptor, babelarkDescriptor],
          });
        }
        if (path === '/api/v1/admin/providers') {
          return jsonResponse({
            data: [
              {
                id: 'prov-qiniu',
                slug: 'qiniu',
                name: 'Qiniu',
                integration_type: 'qiniu',
                ready_models: 2,
                known_model_names: ['qiniu/deepseek-v3'],
                keys: [
                  {
                    id: 'k-q1',
                    name: 'Qiniu',
                    adapter: 'openai',
                    api_base: 'https://api.qnaigc.com/v1',
                    enabled: true,
                    revision: 1,
                    has_credential: true,
                    key_ordinal: 1,
                    credential_hint: '•••• 9A2B',
                    verification_status: 'verified',
                  },
                ],
              },
            ],
            pending_connect_jobs: [],
          });
        }
        throw new Error(`Unexpected GET ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ProviderList />
      </MemoryRouter>,
    );

    const addKeyBtn = await screen.findByRole('button', { name: 'Add key' });
    expect(addKeyBtn.getAttribute('data-slot')).toBe('button');

    // Search uninstalled Google via full catalog ID -> Google AI Studio appears with Set up only!
    const search = screen.getByRole('searchbox');
    await user.type(search, 'google/gemini-3.8-flash');
    const available = await screen.findByRole('list', { name: 'Available Providers' });
    expect(within(available).getByText('Google AI Studio')).toBeTruthy();
    expect(within(available).getByRole('button', { name: 'Set up Google AI Studio' })).toBeTruthy();
  });

  it('restores focus strictly back to the row More actions button after pressing Escape in PauseKeyDialog (.47)', async () => {
    let impactCalls = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const path = String(input);
        if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [qiniuDescriptor] });
        if (path === '/api/v1/admin/providers') {
          return jsonResponse({
            data: [
              {
                id: 'prov-qiniu',
                slug: 'qiniu',
                name: 'Qiniu',
                integration_type: 'qiniu',
                ready_models: 1,
                keys: [
                  {
                    id: 'k-q1',
                    name: 'Qiniu',
                    adapter: 'openai',
                    api_base: 'https://api.qnaigc.com/v1',
                    enabled: true,
                    revision: 1,
                    has_credential: true,
                    key_ordinal: 1,
                    credential_hint: '•••• 9A2B',
                    verification_status: 'verified',
                  },
                ],
              },
            ],
            pending_connect_jobs: [],
          });
        }
        if (path.endsWith('/impact')) {
          impactCalls += 1;
          return jsonResponse({
            data: {
              vendor_id: 'k-q1',
              revision: 1,
              key_ordinal: 1,
              credential_hint: '•••• 9A2B',
              enabled: true,
              remaining_active_keys: 0,
              taken_over_models: [],
              interrupted_models: [{ model_id: 'qiniu/deepseek-v3', backup_count: 0 }],
              has_interruption: true,
            },
          });
        }
        throw new Error(`Unexpected GET ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ProviderList />
      </MemoryRouter>,
    );

    await user.click(await screen.findByRole('button', { name: /1 key · 9A2B/ }));
    const moreBtn = await screen.findByRole('button', { name: 'More actions for Key 1 · •••• 9A2B' });
    await user.click(moreBtn);
    await user.click(await screen.findByRole('menuitem', { name: 'Pause' }));

    await screen.findByText(/qiniu\/deepseek-v3/);
    expect(impactCalls).toBe(1);

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(moreBtn));
    expect(impactCalls).toBe(1);
  });

  it('focuses the duplicate existing key row (not the Replace trigger) when replacing Key 1 with Key 2 (.35/.47)', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = String(input);
        const method = init?.method ?? 'GET';
        if (path === '/api/v1/admin/providers/presets') return jsonResponse({ data: [qiniuDescriptor] });
        if (path === '/api/v1/admin/providers') {
          return jsonResponse({
            data: [
              {
                id: 'prov-qiniu',
                slug: 'qiniu',
                name: 'Qiniu',
                integration_type: 'qiniu',
                ready_models: 1,
                keys: [
                  {
                    id: 'k-q1',
                    name: 'Qiniu',
                    adapter: 'openai',
                    api_base: 'https://api.qnaigc.com/v1',
                    enabled: true,
                    revision: 1,
                    has_credential: true,
                    key_ordinal: 1,
                    credential_hint: '•••• 1111',
                    verification_status: 'verified',
                  },
                  {
                    id: 'k-q2',
                    name: 'Qiniu',
                    adapter: 'openai',
                    api_base: 'https://api.qnaigc.com/v1',
                    enabled: true,
                    revision: 1,
                    has_credential: true,
                    key_ordinal: 2,
                    credential_hint: '•••• 2222',
                    verification_status: 'verified',
                  },
                ],
              },
            ],
            pending_connect_jobs: [],
          });
        }
        if (path === '/api/v1/admin/providers/connections/k-q1/replace' && method === 'POST') {
          return jsonResponse({
            outcome: 'duplicate',
            duplicate: true,
            data: { id: 'k-q2' },
          });
        }
        throw new Error(`Unexpected ${method} ${path}`);
      }),
    );

    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ProviderList />
      </MemoryRouter>,
    );

    await user.click(await screen.findByRole('button', { name: /2 keys · 1111, 2222/ }));
    const replaceButtons = await screen.findAllByRole('button', { name: 'Replace' });
    await user.click(replaceButtons[0]);
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('New API key'), 'sk-existing-key-2222');
    await user.click(within(dialog).getByRole('button', { name: 'Confirm' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const row2 = document.querySelector<HTMLLIElement>('li[data-connection-id="k-q2"]');
    expect(row2).toBeTruthy();
    await waitFor(() => expect(document.activeElement).toBe(row2));
  });
});
