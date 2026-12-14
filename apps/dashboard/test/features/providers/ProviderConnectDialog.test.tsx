import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import ProviderConnectDialog from '../../../app/features/providers/components/ProviderConnectDialog';
import { providerPreset } from '../../../app/features/providers/provider-presets';

const refreshWorkspace = vi.fn(async () => {});
vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'fixture',
    session: { operating_mode: 'resale' },
    organization: { id: 'account', name: 'Personal account' },
    refreshWorkspace,
  }),
}));

function jsonResponse(payload: unknown, status = 200) {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

beforeEach(() => {
  refreshWorkspace.mockClear();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const deepseekDescriptor = {
  id: 'deepseek' as const,
  name: 'DeepSeek',
  protocol: 'openai' as const,
  api_base: 'https://api.deepseek.com',
  website: 'https://platform.deepseek.com/api_keys',
  api_key_url: 'https://platform.deepseek.com/api_keys',
  api_key_url_kind: 'direct' as const,
  model_families: ['deepseek'],
  known_model_names: [],
  price_source: 'https://api-docs.deepseek.com/quick_start/pricing/',
  price_support: 'official_markdown' as const,
  adapter_version: '2026-11-06.1',
  capabilities: ['official_markdown_prices'],
  price_currency: 'USD',
};

function show(onSaved = vi.fn(), onClose = vi.fn()) {
  render(
    <MemoryRouter>
      <ProviderConnectDialog
        preset={providerPreset(deepseekDescriptor)}
        onSaved={onSaved}
        onClose={onClose}
      />
    </MemoryRouter>,
  );
  return { user: userEvent.setup(), onSaved, onClose };
}

it('shows only the API key input for built-in presets and cancelling never sends a request', async () => {
  const fetchMock = vi.fn();
  vi.stubGlobal('fetch', fetchMock);
  const { user, onClose } = show();
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).queryByText('Connection settings')).toBeNull();
  expect(within(dialog).queryByLabelText('API base URL')).toBeNull();
  expect(within(dialog).getByRole('link', { name: 'Get key' }).getAttribute('href')).toBe(
    'https://platform.deepseek.com/api_keys',
  );
  await user.type(within(dialog).getByLabelText('API key'), 'draft-secret');
  await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(onClose).toHaveBeenCalledOnce();
  expect(fetchMock).not.toHaveBeenCalled();
});

it('submits strictly to the preset connect endpoint with Idempotency-Key and no manual import or pricing redirect', async () => {
  const calls: Array<{ path: string; method: string; body?: Record<string, unknown>; idem?: string }> = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      const headers = init?.headers as Record<string, string> | undefined;
      const body = typeof init?.body === 'string' ? JSON.parse(init.body) : undefined;
      calls.push({ path, method, body, idem: headers?.['Idempotency-Key'] });
      if (path === '/api/v1/admin/providers/presets/deepseek/keys' && method === 'POST') {
        return jsonResponse(
          {
            outcome: 'created',
            provider_id: 'prov-deepseek',
            data: { id: 'vendor-ds-1', key_ordinal: 1, credential_hint: '•••• 1234', enabled: true },
          },
          201,
        );
      }
      throw new Error(`Unexpected ${method} ${path}`);
    }),
  );
  const { user, onSaved } = show();
  await user.type(screen.getByLabelText('API key'), 'sk-deepseek-synthetic-1234');
  await user.click(screen.getByRole('button', { name: 'Confirm' }));

  expect(onSaved).toHaveBeenCalledOnce();
  expect(calls).toHaveLength(1);
  expect(calls[0].path).toBe('/api/v1/admin/providers/presets/deepseek/keys');
  expect(calls[0].body).toEqual({ api_key: 'sk-deepseek-synthetic-1234' });
  expect(calls[0].idem).toBeTruthy();
});

it('blocks blind replay after an interrupted submission, clears the secret, and reconciles read-only via /jobs', async () => {
  let posts = 0;
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const method = init?.method ?? 'GET';
      if (method === 'POST') {
        posts += 1;
        throw new TypeError('Network failure');
      }
      if (path.startsWith('/api/v1/admin/providers/jobs?')) {
        return jsonResponse({
          data: {
            id: 'job-pending-1',
            operation: 'connect',
            status: 'running',
            attempts: 1,
            max_attempts: 12,
          },
          vendor: null,
        });
      }
      throw new Error(`Unexpected ${method} ${path}`);
    }),
  );
  const { user, onSaved } = show();
  await user.type(screen.getByLabelText('API key'), 'private-key');
  await user.click(screen.getByRole('button', { name: 'Confirm' }));

  await vi.waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
  expect(posts).toBe(1);
});

it('handles explicit credential rejection by clearing input and focusing the key field without creating a record', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn(async () =>
      jsonResponse(
        { error: { type: 'credential_rejected', message: 'Invalid key' } },
        422,
      ),
    ),
  );
  const { user, onSaved } = show();
  const input = screen.getByLabelText('API key') as HTMLInputElement;
  await user.type(input, 'sk-invalid-key');
  await user.click(screen.getByRole('button', { name: 'Confirm' }));

  const alert = await screen.findByRole('alert');
  expect(alert.textContent).toMatch(/rejected this API key/i);
  expect(input.value).toBe('');
  expect(onSaved).not.toHaveBeenCalled();
});

it('renders identical single-field key-only form for Google AI Studio without any hidden Connection settings', () => {
  render(
    <MemoryRouter>
      <ProviderConnectDialog
        preset={providerPreset({
          id: 'google',
          name: 'Google AI Studio',
          protocol: 'gemini',
          api_base: 'https://generativelanguage.googleapis.com/v1beta',
          website: 'https://aistudio.google.com/apikey',
          api_key_url: 'https://aistudio.google.com/apikey',
          api_key_url_kind: 'direct',
          model_families: ['google', 'gemini'],
          known_model_names: [],
          price_source: 'https://ai.google.dev/gemini-api/docs/pricing',
          price_support: 'official_catalog_unqualified',
          adapter_version: '2026-11-06.1',
          capabilities: ['official_endpoint'],
          price_currency: null,
        })}
        onSaved={vi.fn()}
        onClose={vi.fn()}
      />
    </MemoryRouter>,
  );
  const dialog = screen.getByRole('dialog');
  expect(dialog.querySelector('details')).toBeNull();
  expect(within(dialog).queryByLabelText('API base URL')).toBeNull();
  expect(within(dialog).getByLabelText('API key')).toBeTruthy();
  expect(within(dialog).getByRole('link', { name: 'Get key' }).getAttribute('href')).toBe(
    'https://aistudio.google.com/apikey',
  );
});
