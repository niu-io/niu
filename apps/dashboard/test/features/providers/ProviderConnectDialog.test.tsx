import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { beforeEach, expect, it, vi } from 'vitest';
import ProviderConnectDialog from '../../../app/features/providers/components/ProviderConnectDialog';
import { providerPreset } from '../../../app/features/providers/provider-presets';
import { request } from '../../../app/features/providers/api';

const refreshWorkspace = vi.fn(async () => {});
vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'fixture',
    session: { operating_mode: 'resale' },
    organization: { id: 'account', name: 'Personal account' },
    refreshWorkspace,
  }),
}));
vi.mock('../../../app/features/providers/api', async original => ({
  ...(await original<typeof import('../../../app/features/providers/api')>()),
  request: vi.fn(),
}));

beforeEach(() => {
  vi.mocked(request).mockReset();
  refreshWorkspace.mockClear();
});

function show(
  presetOverrides: Partial<Parameters<typeof providerPreset>[0]> = {},
  onSaved = vi.fn(),
  onClose = vi.fn(),
) {
  render(
    <MemoryRouter>
      <ProviderConnectDialog
        preset={providerPreset({
          id: 'google',
          name: 'Google AI Studio',
          protocol: 'gemini',
          api_base: 'https://generativelanguage.googleapis.com/v1beta',
          website: 'https://aistudio.google.com/apikey',
          price_source: 'https://aistudio.google.com/docs/pricing.md',
          price_support: 'official_markdown',
          adapter_version: '1',
          capabilities: [],
          price_currency: 'USD',
          ...presetOverrides,
        })}
        onSaved={onSaved}
        onClose={onClose}
      />
    </MemoryRouter>,
  );
  return { user: userEvent.setup(), onSaved, onClose };
}

it('shows concise 2-line disclosure without 0.008 or bounded-probe jargon and collapses detailed conditions & connection settings', async () => {
  const { user, onClose } = show();
  const dialog = screen.getByRole('dialog');
  expect(within(dialog).getByLabelText('Provider API key')).toBeTruthy();
  expect(within(dialog).getByText('Platform pays verification cost, up to $0.002 this run.')).toBeTruthy();
  expect(
    within(dialog).getByText(
      'Use direct provider rates or the OpenRouter reference for other channels. New prices start at cost. Existing prices and access stay unchanged. Review models without a reliable quote separately.',
    ),
  ).toBeTruthy();
  expect(dialog.textContent).not.toMatch(/0\.008|bounded live/i);
  expect(within(dialog).getByRole('button', { name: 'Connect & publish prices' })).toBeTruthy();
  expect(within(dialog).getByRole('button', { name: 'Verify only' })).toBeTruthy();
  expect(within(dialog).getByRole('button', { name: 'Discover & check prices only (free)' })).toBeTruthy();

  const details = dialog.querySelector('details');
  expect(details).toBeTruthy();
  expect(details?.open).toBe(false);
  await user.click(within(dialog).getByText('Details & connection settings'));
  expect((within(dialog).getByLabelText('API base URL') as HTMLInputElement).value).toBe(
    'https://generativelanguage.googleapis.com/v1beta',
  );
  await user.type(within(dialog).getByLabelText('Provider API key'), 'draft-secret');
  await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  expect(onClose).toHaveBeenCalledOnce();
  expect(request).not.toHaveBeenCalled();
});

it('blocks blind replay after uncertain onboarding submission and clears the secret', async () => {
  vi.mocked(request).mockRejectedValue(new TypeError('Network failure'));
  const { user } = show();
  await user.type(screen.getByLabelText('Provider API key'), 'private-key');
  await user.click(screen.getByRole('button', { name: 'Connect & publish prices' }));
  await screen.findByRole('alert');
  expect(screen.queryByLabelText('Provider API key')).toBeNull();
  expect(
    (within(screen.getByRole('dialog')).getByRole('button', { name: 'Connect & publish prices' }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  expect(request).toHaveBeenCalledOnce();
});

it('primary Connect & publish prices explicitly authorizes verification ($0.002 cap) and retail publication at cost', async () => {
  vi.mocked(request).mockResolvedValueOnce({
    data: {
      deduplicated: false,
      vendor: { id: 'vendor-google-1', name: 'Google AI Studio K-01', adapter: 'gemini', api_base: 'https://generativelanguage.googleapis.com/v1beta', enabled: true, revision: 1, has_credential: true },
      identity: { vendor_id: 'vendor-google-1', provider_id: 'prov-google', short_label: 'K-01', key_alias: null, key_last4: '9876', same_last4_disambiguator: 1, account_scope_key: null, added_at: '2026-12-15T10:00:00Z', last_rotated_at: null, paused_at: null, retired_at: null, last_verified_at: null, last_verified_revision: null, last_verification_status: null, last_verification_summary: null, active_vendor_revision: 1 },
      provider_id: 'prov-google',
      provider_slug: 'google-ai-studio',
      provider_name: 'Google AI Studio',
      job: {
        id: 'job-1',
        vendor_id: 'vendor-google-1',
        provider_id: 'prov-google',
        job_kind: 'connect',
        expected_vendor_revision: 1,
        candidate_revision: null,
        candidate_last4: null,
        candidate_account_scope_key: null,
        status: 'succeeded',
        phase: 'done',
        claim_generation: 1,
        probe_budget_authorized: true,
        probe_budget_cap_nanos: 2_000_000,
        probe_spent_nanos: 10_500,
        probe_payer: 'platform',
        auto_publish_standard_price: true,
        retail_publication_consent: true,
        auto_publish_retail_margin_bps: 0,
        retail_publication_policy: { mode: 'pass_through_at_cost', consent_recorded: true },
        discovered_count: 5,
        priced_count: 3,
        verified_count: 2,
        ready_count: 2,
        missing_pricing_count: 2,
        error_code: null,
        error_category: null,
        error_message: null,
        coverage_diff: {},
        attempt_count: 1,
        next_retry_at: null,
        created_at: '2026-12-15T10:00:00Z',
        updated_at: '2026-12-15T10:00:05Z',
        completed_at: '2026-12-15T10:00:05Z',
      },
    },
  });
  const { user, onSaved } = show();
  await user.type(screen.getByLabelText('Provider API key'), 'AIzaSyTestKey9876');
  await user.click(screen.getByRole('button', { name: 'Connect & publish prices' }));

  const nextLink = await screen.findByRole('link', { name: 'Open Provider' });
  expect(nextLink.getAttribute('href')).toBe('/admin/providers/google-ai-studio');
  expect(screen.getByText('K-01')).toBeTruthy();
  expect(screen.getByText('••••9876')).toBeTruthy();
  expect(screen.getByText('Discovered 5 · priced 3 · live-verified 2 · ready 2')).toBeTruthy();
  expect(onSaved).toHaveBeenCalledOnce();
  expect(vi.mocked(request)).toHaveBeenCalledWith(
    'fixture',
    '/api/v1/admin/providers/connections/onboard',
    'POST',
    expect.objectContaining({
      preset_id: 'google',
      api_key: 'AIzaSyTestKey9876',
      probe_budget_authorized: true,
      probe_budget_cap_nanos: 2_000_000,
      auto_publish_standard_price: true,
      retail_publication_consent: true,
    }),
  );
});

it('supports independent Verify only mode and lower custom verification caps', async () => {
  vi.mocked(request).mockResolvedValueOnce({
    data: {
      deduplicated: false,
      vendor: { id: 'vendor-google-2', name: 'Google AI Studio K-02', adapter: 'gemini', api_base: 'https://generativelanguage.googleapis.com/v1beta', enabled: true, revision: 1, has_credential: true },
      identity: { vendor_id: 'vendor-google-2', provider_id: 'prov-google', short_label: 'K-02', key_alias: null, key_last4: '5555', same_last4_disambiguator: 1, account_scope_key: null, added_at: '2026-12-15T10:00:00Z', last_rotated_at: null, paused_at: null, retired_at: null, last_verified_at: null, last_verified_revision: null, last_verification_status: null, last_verification_summary: null, active_vendor_revision: 1 },
      provider_id: 'prov-google',
      provider_slug: 'google-ai-studio',
      provider_name: 'Google AI Studio',
      job: {
        id: 'job-2',
        vendor_id: 'vendor-google-2',
        provider_id: 'prov-google',
        job_kind: 'connect',
        expected_vendor_revision: 1,
        candidate_revision: null,
        candidate_last4: null,
        candidate_account_scope_key: null,
        status: 'succeeded',
        phase: 'done',
        claim_generation: 1,
        probe_budget_authorized: true,
        probe_budget_cap_nanos: 1_000_000,
        probe_spent_nanos: 5_000,
        probe_payer: 'platform',
        auto_publish_standard_price: false,
        retail_publication_consent: false,
        auto_publish_retail_margin_bps: 0,
        retail_publication_policy: { mode: 'manual_pending', consent_recorded: false },
        discovered_count: 3,
        priced_count: 2,
        verified_count: 2,
        ready_count: 0,
        missing_pricing_count: 1,
        error_code: null,
        error_category: null,
        error_message: null,
        coverage_diff: {},
        attempt_count: 1,
        next_retry_at: null,
        created_at: '2026-12-15T10:00:00Z',
        updated_at: '2026-12-15T10:00:05Z',
        completed_at: '2026-12-15T10:00:05Z',
      },
    },
  });
  const { user } = show();
  await user.click(screen.getByText('Details & connection settings'));
  const capInput = screen.getByLabelText('Verification cost cap (USD, max 0.002)');
  await user.clear(capInput);
  await user.type(capInput, '0.001');
  await user.type(screen.getByLabelText('Provider API key'), 'AIzaSyVerifyOnly5555');
  await user.click(screen.getByRole('button', { name: 'Verify only' }));

  await screen.findByText('K-02');
  expect(vi.mocked(request)).toHaveBeenCalledWith(
    'fixture',
    '/api/v1/admin/providers/connections/onboard',
    'POST',
    expect.objectContaining({
      probe_budget_authorized: true,
      probe_budget_cap_nanos: 1_000_000,
      auto_publish_standard_price: false,
      retail_publication_consent: false,
    }),
  );
});

it('offers direct continuation from free discovery into verification & price publication without re-entering the API key', async () => {
  vi.mocked(request)
    .mockResolvedValueOnce({
      data: {
        deduplicated: false,
        vendor: { id: 'vendor-google-disc', name: 'Google AI Studio K-03', adapter: 'gemini', api_base: 'https://generativelanguage.googleapis.com/v1beta', enabled: true, revision: 1, has_credential: true },
        identity: { vendor_id: 'vendor-google-disc', provider_id: 'prov-google', short_label: 'K-03', key_alias: null, key_last4: '1111', same_last4_disambiguator: 1, account_scope_key: null, added_at: '2026-12-15T10:00:00Z', last_rotated_at: null, paused_at: null, retired_at: null, last_verified_at: null, last_verified_revision: null, last_verification_status: 'discovered_unverified', last_verification_summary: null, active_vendor_revision: 1 },
        provider_id: 'prov-google',
        provider_slug: 'google-ai-studio',
        provider_name: 'Google AI Studio',
        job: {
          id: 'job-disc-1',
          vendor_id: 'vendor-google-disc',
          provider_id: 'prov-google',
          job_kind: 'connect',
          expected_vendor_revision: 1,
          candidate_revision: null,
          candidate_last4: null,
          candidate_account_scope_key: null,
          status: 'waiting_verification',
          phase: 'done',
          claim_generation: 1,
          probe_budget_authorized: false,
          probe_budget_cap_nanos: 0,
          probe_spent_nanos: 0,
          probe_payer: 'platform',
          auto_publish_standard_price: false,
          retail_publication_consent: false,
          auto_publish_retail_margin_bps: 0,
          retail_publication_policy: { mode: 'manual_pending', consent_recorded: false },
          discovered_count: 4,
          priced_count: 3,
          verified_count: 0,
          ready_count: 0,
          missing_pricing_count: 1,
          error_code: null,
          error_category: null,
          error_message: null,
          coverage_diff: {},
          attempt_count: 1,
          next_retry_at: null,
          created_at: '2026-12-15T10:00:00Z',
          updated_at: '2026-12-15T10:00:02Z',
          completed_at: null,
        },
      },
    })
    .mockResolvedValueOnce({
      data: {
        id: 'job-verify-2',
        vendor_id: 'vendor-google-disc',
        provider_id: 'prov-google',
        job_kind: 'reverify',
        expected_vendor_revision: 1,
        candidate_revision: null,
        candidate_last4: null,
        candidate_account_scope_key: null,
        status: 'succeeded',
        phase: 'done',
        claim_generation: 1,
        probe_budget_authorized: true,
        probe_budget_cap_nanos: 2_000_000,
        probe_spent_nanos: 4_000,
        probe_payer: 'platform',
        auto_publish_standard_price: true,
        retail_publication_consent: true,
        auto_publish_retail_margin_bps: 0,
        retail_publication_policy: { mode: 'pass_through_at_cost', consent_recorded: true },
        discovered_count: 4,
        priced_count: 3,
        verified_count: 3,
        ready_count: 3,
        missing_pricing_count: 1,
        error_code: null,
        error_category: null,
        error_message: null,
        coverage_diff: {},
        attempt_count: 1,
        next_retry_at: null,
        created_at: '2026-12-15T10:01:00Z',
        updated_at: '2026-12-15T10:01:05Z',
        completed_at: '2026-12-15T10:01:05Z',
      },
    });
  const { user } = show();
  await user.type(screen.getByLabelText('Provider API key'), 'AIzaSyDisc1111');
  await user.click(screen.getByRole('button', { name: 'Discover & check prices only (free)' }));

  const continueBtn = await screen.findByRole('button', { name: 'Verify & publish prices' });
  expect(screen.getByRole('button', { name: 'Verify only' })).toBeTruthy();
  await user.click(continueBtn);

  await screen.findByText('Discovered 4 · priced 3 · live-verified 3 · ready 3');
  expect(vi.mocked(request)).toHaveBeenLastCalledWith(
    'fixture',
    '/api/v1/admin/providers/connections/vendor-google-disc/verify',
    'POST',
    expect.objectContaining({
      expected_revision: 1,
      probe_budget_authorized: true,
      probe_budget_cap_nanos: 2_000_000,
      auto_publish_standard_price: true,
      retail_publication_consent: true,
    }),
  );
});

it('supports discovery-only mode without spend authorization and handles deduplicated paused keys honestly', async () => {
  vi.mocked(request).mockResolvedValueOnce({
    data: {
      deduplicated: true,
      vendor: { id: 'vendor-paused', name: 'Google AI Studio K-01', adapter: 'gemini', api_base: 'https://generativelanguage.googleapis.com/v1beta', enabled: false, revision: 2, has_credential: true },
      identity: { vendor_id: 'vendor-paused', provider_id: 'prov-google', short_label: 'K-01', key_alias: null, key_last4: '4321', same_last4_disambiguator: 1, account_scope_key: null, added_at: '2026-12-15T10:00:00Z', last_rotated_at: null, paused_at: '2026-12-15T10:05:00Z', retired_at: null, last_verified_at: null, last_verified_revision: null, last_verification_status: null, last_verification_summary: null, active_vendor_revision: 2 },
      provider_id: 'prov-google',
      provider_slug: 'google-ai-studio',
      provider_name: 'Google AI Studio',
      job: null,
    },
  });
  const { user } = show();
  await user.type(screen.getByLabelText('Provider API key'), 'AIzaSyPaused4321');
  await user.click(screen.getByRole('button', { name: 'Discover & check prices only (free)' }));

  await screen.findByText('Paused');
  expect(screen.getByText(/currently paused and was not automatically re-enabled/)).toBeTruthy();
  expect(vi.mocked(request)).toHaveBeenCalledWith(
    'fixture',
    '/api/v1/admin/providers/connections/onboard',
    'POST',
    expect.objectContaining({
      probe_budget_authorized: false,
      probe_budget_cap_nanos: 0,
      auto_publish_standard_price: false,
      retail_publication_consent: false,
    }),
  );
});

it('shows an inline Token Plan hint when pasting an sk-sp- key on the pay-as-you-go Qwen preset and clears it on the Token Plan endpoint', async () => {
  const { user } = show({
    id: 'qwen',
    name: 'Qwen (Qianwen AI)',
    protocol: 'openai',
    api_base: 'https://maas.qianwenaiapi.com/compatible-mode/v1',
    website: 'https://platform.qianwenai.com/api-key',
    price_source: 'https://www.qianwenai.com/pricing',
    price_support: 'official_catalog_unqualified',
    price_currency: null,
  });
  const keyInput = screen.getByLabelText('Provider API key');
  await user.type(keyInput, 'sk-ws-standard-key');
  expect(screen.queryByText(/Token Plan subscription/i)).toBeNull();

  await user.clear(keyInput);
  await user.type(keyInput, 'sk-sp-plan-key');
  expect(screen.getByText(/Token Plan subscription/i)).toBeTruthy();
  expect(screen.getByText('https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1')).toBeTruthy();

  await user.click(screen.getByText('Details & connection settings'));
  const baseInput = screen.getByLabelText('API base URL');
  await user.clear(baseInput);
  await user.type(baseInput, 'https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1');
  expect(screen.queryByText(/Token Plan subscription/i)).toBeNull();
});
