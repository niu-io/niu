// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ProviderKeyRow from '@/features/providers/components/ProviderKeyRow';
import { resolveConnectFeedback } from '@/features/providers/components/key-display';
import type { ProviderConnection } from '@/features/providers/api';
import { saveLocale } from '@/shell/ui-locale';

function makeKey(overrides: Partial<ProviderConnection> = {}): ProviderConnection {
  return {
    id: 'k-3',
    name: '127.0.0.1:5596',
    adapter: 'openai',
    api_base: 'http://127.0.0.1:5596/v1',
    enabled: true,
    revision: 1,
    credential_effective_revision: 1,
    has_credential: true,
    key_ordinal: 3,
    credential_hint: '•••• ac19',
    created_at: '2026-12-15T00:46:00Z',
    credential_rotated_at: '2026-12-15T00:46:00Z', // Legacy/initial value on v1 MUST NOT fabricate replacement!
    last_used_at: null,
    verification_status: 'verified',
    cooling_down: false,
    active_job: {
      id: 'job-connect-3',
      operation: 'connect',
      status: 'succeeded',
      ready_count: 0,
      attempts: 1,
      max_attempts: 12,
    },
    ...overrides,
  };
}

describe('BR1 (.157/.158, 436–439) initial connect vs replacement, narrow layout & duplicate identity', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('436 & 438: connect result bar names added key + checking state (never generic connected) and duplicate highlights exact key', () => {
    const connectWaiting = resolveConnectFeedback(
      '星河云',
      {
        outcome: 'created',
        data: makeKey(),
        job: { id: 'job-1', operation: 'connect', status: 'succeeded', ready_count: 0, attempts: 1, max_attempts: 12 },
      },
      'zh-CN',
    );
    expect(connectWaiting.banner).toBe('已保存为密钥 3，正在核对采购价。');
    expect(connectWaiting.highlightConnectionId).toBe('k-3');

    const duplicate = resolveConnectFeedback(
      '星河云',
      {
        outcome: 'duplicate',
        duplicate: true,
        data: makeKey(),
      },
      'zh-CN',
    );
    expect(duplicate.banner).toBe('这把密钥已保存为密钥 3。');
    expect(duplicate.highlightConnectionId).toBe('k-3');
  });

  it('436–437 & 439: never fabricates replacement for v1 connect, gives Add agreement its own row moving Replace to More, keeps healthy keys direct Replace, and shows single Added + Purchase agreement in details', async () => {
    const k1 = makeKey({
      id: 'k-1',
      key_ordinal: 1,
      credential_hint: '•••• zzJQ',
      last_used_at: '2026-12-15T00:33:00Z',
      active_job: null,
    });
    const k2 = makeKey({
      id: 'k-2',
      key_ordinal: 2,
      credential_hint: '•••• ac19',
      created_at: '2026-12-14T19:17:00Z',
      last_used_at: '2026-12-15T00:03:00Z',
      active_job: null,
    });
    const k3 = makeKey({
      id: 'k-3',
      key_ordinal: 3,
      credential_hint: '•••• ac19',
      credential_effective_revision: 1,
    });

    // 436: Checking pricing state immediately after connect (never shows "新密钥已验证 · 更换"!)
    const { rerender } = render(
      <ul>
        <ProviderKeyRow
          connection={k3}
          siblings={[k1, k2, k3]}
          providerName="星河云"
          fallbackOrdinal={3}
          checkingPricing
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
      </ul>,
    );
    expect(screen.getByText('正在核对采购价，原有密钥可用。')).toBeTruthy();
    expect(screen.queryByText(/更换|替换/)).toBeNull();

    // 437: Confirmed missing purchase agreement -> dedicated Add agreement button, Replace moved to More, healthy k1 keeps direct Replace
    const onAddAgreement = vi.fn();
    rerender(
      <ul>
        <ProviderKeyRow
          connection={k1}
          siblings={[k1, k2, k3]}
          providerName="星河云"
          fallbackOrdinal={1}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
        <ProviderKeyRow
          connection={k3}
          siblings={[k1, k2, k3]}
          providerName="星河云"
          fallbackOrdinal={3}
          awaitingPricing
          onAddPurchasePrice={onAddAgreement}
          onReplace={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
        />
      </ul>,
    );
    expect(screen.getByText('还需要这把密钥的采购约定。')).toBeTruthy();
    expect(screen.getByRole('button', { name: '补充约定' })).toBeTruthy();
    // Healthy key 1 keeps direct "替换", while exceptional key 3 moved Replace into More
    expect(screen.getAllByRole('button', { name: '替换' })).toHaveLength(1);

    // 439: Key details for v1 connect shows NO "上次替换", ONE "添加时间", and "采购约定: 尚未确认"
    fireEvent.click(screen.getByRole('button', { name: '密钥 3 · •••• ac19' }));
    expect(await screen.findByRole('heading', { name: '密钥详情' })).toBeTruthy();
    expect(screen.queryByText('上次替换')).toBeNull();
    expect(screen.queryByText(/与另一把密钥尾号相同/)).toBeNull();
    expect(screen.getByText('添加时间')).toBeTruthy();
    expect(screen.getByText('采购约定')).toBeTruthy();
    expect(screen.getByText('尚未确认')).toBeTruthy();
  });
});
