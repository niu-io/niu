// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ProviderKeyRow from '@/features/providers/components/ProviderKeyRow';
import PresetKeyDialog from '@/features/providers/components/PresetKeyDialog';
import {
  formatDisambiguatedKeyIdentity,
  optionalOperationalNote,
} from '@/features/providers/components/key-display';
import type { ProviderConnection } from '@/features/providers/api';
import { saveLocale } from '@/shell/ui-locale';

function makeKey(overrides: Partial<ProviderConnection> = {}): ProviderConnection {
  return {
    id: 'key-1',
    name: '127.0.0.1:5596',
    adapter: 'openai',
    api_base: 'http://127.0.0.1:5596/v1',
    enabled: true,
    revision: 1,
    has_credential: true,
    key_ordinal: 1,
    credential_hint: '•••• 7K2P',
    created_at: '2026-12-14T09:35:00Z',
    last_used_at: '2026-12-15T00:16:00Z',
    verification_status: 'verified',
    cooling_down: false,
    ...overrides,
  };
}

describe('BP1 (.155) key identity at a glance, single-level key detail & same-suffix disambiguation (430–432)', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('430: omits generated addresses, repeated provider names, and counters even after provider rename, while preserving deliberate aliases', () => {
    expect(
      optionalOperationalNote(
        { name: '127.0.0.1:5596', key_ordinal: 1, api_base: 'http://127.0.0.1:5596/v1' },
        '星河云',
      ),
    ).toBeNull();
    expect(
      optionalOperationalNote(
        { name: '127.0.0.1:5596 #2', key_ordinal: 2, api_base: 'http://127.0.0.1:5596/v1' },
        '星河云',
      ),
    ).toBeNull();
    expect(
      optionalOperationalNote(
        { name: 'Google AI Studio #2', key_ordinal: 2, api_base: 'https://generativelanguage.googleapis.com' },
        'Google AI Studio',
      ),
    ).toBeNull();
    expect(
      optionalOperationalNote(
        { name: '欧洲团队', key_ordinal: 2, api_base: 'http://127.0.0.1:5596/v1' },
        '星河云',
      ),
    ).toBe('欧洲团队');
  });

  it('430–431: healthy row keeps only ordinal, suffix, and last use (hiding older revalidation/failed replacement), while clicking key opens Key details with zero probes', async () => {
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);

    const k1 = makeKey({
      id: 'k-1',
      name: '127.0.0.1:5596',
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
      last_used_at: '2026-12-15T00:16:00Z',
      last_revalidation_at: '2026-12-15T00:12:00Z',
      last_revalidation_outcome: 'recovered',
      active_job: {
        id: 'job-1',
        operation: 'replace',
        status: 'failed',
        stage: 'verify_credential',
        ready_count: 0,
        recovering_count: 0,
        failed_count: 1,
        attempt_count: 1,
        started_at: '2026-12-15T00:10:00Z',
        finished_at: '2026-12-15T00:10:05Z',
      },
    });
    const k2 = makeKey({
      id: 'k-2',
      name: '127.0.0.1:5596 #2',
      key_ordinal: 2,
      credential_hint: '•••• 3L8J',
      last_used_at: '2026-12-14T23:51:00Z',
    });

    render(
      <ul>
        <ProviderKeyRow
          connection={k1}
          siblings={[k1, k2]}
          providerName="星河云"
          fallbackOrdinal={1}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
      </ul>,
    );

    // 430: Clean healthy row — no generated address, no repeated #2, no added stamp, no old failed replace noise
    expect(screen.getByRole('button', { name: '密钥 1 · •••• 7K2P' })).toBeTruthy();
    expect(screen.getByText(/最近使用/)).toBeTruthy();
    expect(screen.queryByText(/127\.0\.0\.1:5596/)).toBeNull();
    expect(screen.queryByText(/上次替换未通过验证/)).toBeNull();
    expect(screen.queryByText(/添加/)).toBeNull();
    expect(screen.getByRole('button', { name: '替换' })).toBeTruthy();

    // 431: Clicking key identifier opens single-level Key details with full per-key history and zero network calls
    fireEvent.click(screen.getByRole('button', { name: '密钥 1 · •••• 7K2P' }));
    expect(await screen.findByRole('heading', { name: '密钥详情' })).toBeTruthy();
    expect(screen.getByText('最近使用')).toBeTruthy();
    expect(screen.getByText(/调用成功/)).toBeTruthy();
    expect(screen.getByText('自动复查')).toBeTruthy();
    expect(screen.getByText(/原密钥可用/)).toBeTruthy();
    expect(screen.getByText('上次替换')).toBeTruthy();
    expect(screen.getByText(/新密钥未通过验证，原密钥未变/)).toBeTruthy();
    expect(screen.getByText('添加时间')).toBeTruthy();
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('432: disambiguates identical masked suffixes with added time or operator alias and shows observed sibling takeover on active issue', () => {
    const k1 = makeKey({
      id: 'k-1',
      name: 'Google AI Studio',
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
      created_at: '2026-12-14T09:35:00Z',
      last_used_at: '2026-12-15T00:16:00Z',
    });
    const k2 = makeKey({
      id: 'k-2',
      name: '欧洲团队',
      key_ordinal: 2,
      credential_hint: '•••• 7K2P',
      created_at: '2026-12-14T10:00:00Z',
      last_used_at: '2026-12-14T23:00:00Z',
      cooling_down: true,
      revalidation_checking: true,
      isolation_cause: 'authentication_rejected',
    });

    render(
      <ul>
        <ProviderKeyRow
          connection={k1}
          siblings={[k1, k2]}
          providerName="Google AI Studio"
          fallbackOrdinal={1}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
        <ProviderKeyRow
          connection={k2}
          siblings={[k1, k2]}
          providerName="Google AI Studio"
          fallbackOrdinal={2}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
      </ul>,
    );

    // Key 1 has no custom alias -> disambiguated by Added timestamp; Key 2 preserves operator alias 欧洲团队
    expect(screen.getByRole('button', { name: '密钥 1 · •••• 7K2P' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '密钥 2 · •••• 7K2P' })).toBeTruthy();
    expect(screen.getByText(/添加/)).toBeTruthy();
    expect(screen.getByText('欧洲团队')).toBeTruthy();
    // Key 2 is re-checking while Key 1 has more recent observed call -> shows observed takeover
    expect(screen.getByText(/正在复查 · 密钥 1 已接手/)).toBeTruthy();
  });

  it('432: Replace dialog disambiguates two same-suffix credentials by added time or alias and submits strictly against the chosen key ID', async () => {
    const k1 = makeKey({
      id: 'vendor-same-suffix-1',
      name: 'Google AI Studio',
      key_ordinal: 1,
      credential_hint: '•••• 7K2P',
      created_at: '2026-12-14T09:35:00Z',
    });
    const k2 = makeKey({
      id: 'vendor-same-suffix-2',
      name: '欧洲团队',
      key_ordinal: 2,
      credential_hint: '•••• 7K2P',
      created_at: '2026-12-14T10:15:00Z',
    });
    const k3NoAlias = makeKey({
      id: 'vendor-same-suffix-3',
      name: 'Google AI Studio #2',
      key_ordinal: 2,
      credential_hint: '•••• 7K2P',
      created_at: '2026-12-14T11:45:00Z',
    });

    // Helper disambiguates both alias and alias-free same-suffix pairs distinctly
    const label1 = formatDisambiguatedKeyIdentity(k1, [k1, k3NoAlias], 'Google AI Studio', 'zh-CN', 1);
    const label3 = formatDisambiguatedKeyIdentity(k3NoAlias, [k1, k3NoAlias], 'Google AI Studio', 'zh-CN', 2);
    expect(label1).toContain('密钥 1 · •••• 7K2P');
    expect(label1).toContain('添加');
    expect(label3).toContain('密钥 2 · •••• 7K2P');
    expect(label3).toContain('添加');
    expect(label1).not.toBe(label3);

    const fetchMock = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          data: {
            connection: { ...k2, credential_hint: '•••• 9M4Q', revision: 2 },
            job: { id: 'job-replace-2', operation: 'replace', status: 'succeeded' },
          },
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    );
    vi.stubGlobal('fetch', fetchMock);

    // First verify Key 1 (no alias) renders added-time disambiguation in Replace dialog
    const { rerender } = render(
      <PresetKeyDialog
        key="replace-k1"
        mode="replace"
        providerName="Google AI Studio"
        connection={k1}
        siblings={[k1, k2]}
        fallbackOrdinal={1}
        token="tok"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    expect(screen.getAllByText(/密钥 1 · •••• 7K2P · .*添加/).length).toBeGreaterThanOrEqual(1);

    // Now verify Key 2 (with alias) renders its alias disambiguation and submits strictly to k2.id
    rerender(
      <PresetKeyDialog
        key="replace-k2"
        mode="replace"
        providerName="Google AI Studio"
        connection={k2}
        siblings={[k1, k2]}
        fallbackOrdinal={2}
        token="tok"
        onClose={vi.fn()}
        onComplete={vi.fn()}
      />,
    );
    expect(screen.getAllByText(/密钥 2 · •••• 7K2P · 欧洲团队/).length).toBeGreaterThanOrEqual(1);

    const input = screen.getByLabelText(/新 API 密钥|API 密钥/);
    fireEvent.change(input, { target: { value: 'AIzaSyReplacedKey9M4Q' } });
    fireEvent.click(screen.getByRole('button', { name: '确认' }));

    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalled();
    });
    const calledUrl = String(fetchMock.mock.calls[0]?.[0] ?? '');
    expect(calledUrl).toContain('/api/v1/admin/providers/connections/vendor-same-suffix-2/replace');
    expect(calledUrl).not.toContain('vendor-same-suffix-1');
  });
});
