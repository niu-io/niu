// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter } from 'react-router';
import ProviderList from '../../../app/features/providers/ProviderList';
import {
  looksLikePastedSecret,
  matchesProviderOrModelQuery,
  matchProviderKeyQuery,
} from '../../../app/features/providers/provider-presets';
import { invalidateForMutation } from '../../../app/lib/query-cache';
import { saveLocale } from '../../../app/shell/ui-locale';

vi.mock('../../../app/shell/dashboard-context', () => ({
  useDashboardContext: () => ({
    token: 'admin-token',
    refreshWorkspace: vi.fn().mockResolvedValue(undefined),
  }),
}));

const PRESETS_RESPONSE = {
  data: [
    {
      id: 'anthropic',
      name: 'Anthropic',
      protocol: 'anthropic',
      api_base: 'https://api.anthropic.com',
      website: 'https://anthropic.com',
      model_families: ['anthropic', 'claude'],
      known_model_names: ['claude-sonnet-4'],
    },
    {
      id: 'openai',
      name: 'OpenAI',
      protocol: 'openai',
      api_base: 'https://api.openai.com/v1',
      website: 'https://openai.com',
      model_families: ['openai', 'gpt'],
      known_model_names: ['gpt-4.1'],
    },
    {
      id: 'google',
      name: 'Google AI Studio',
      protocol: 'gemini',
      api_base: 'https://generativelanguage.googleapis.com',
      website: 'https://aistudio.google.com',
      model_families: ['google', 'gemini'],
      known_model_names: ['gemini-2.5-flash'],
    },
    {
      id: 'deepseek',
      name: 'DeepSeek',
      protocol: 'openai',
      api_base: 'https://api.deepseek.com/v1',
      website: 'https://deepseek.com',
      model_families: ['deepseek'],
      known_model_names: ['deepseek-chat'],
    },
    {
      id: 'typesafe',
      name: 'TypeSafe',
      protocol: 'openai',
      api_base: 'https://api.typesafe.ai/v1',
      website: 'https://typesafe.ai',
      model_families: ['typesafe', 'jev'],
      known_model_names: ['jev-1'],
    },
  ],
};

const CONFIGURED_RESPONSE = {
  data: [
    {
      id: 'prov-anthropic',
      slug: 'anthropic',
      name: 'Anthropic',
      integration_type: 'anthropic',
      ready_models: 3,
      configured_api_keys: 2,
      known_model_names: ['claude-sonnet-4'],
      keys: [
        {
          id: 'conn-anth-1',
          name: 'Anthropic key 1',
          adapter: 'anthropic',
          api_base: 'https://api.anthropic.com',
          enabled: true,
          revision: 1,
          has_credential: true,
          key_ordinal: 1,
          credential_hint: '•••• 8M4R',
          verification_status: 'verified',
          last_used_at: '2026-12-15T10:30:00Z',
          created_at: '2026-12-10T08:00:00Z',
        },
        {
          id: 'conn-anth-2',
          name: 'Anthropic key 2',
          adapter: 'anthropic',
          api_base: 'https://api.anthropic.com',
          enabled: true,
          revision: 2,
          has_credential: true,
          key_ordinal: 2,
          credential_hint: '•••• 7K2P',
          verification_status: 'verified',
          last_used_at: '2026-12-15T10:45:00Z',
          created_at: '2026-12-12T09:15:00Z',
        },
      ],
    },
    {
      id: 'prov-openai',
      slug: 'openai',
      name: 'OpenAI',
      integration_type: 'openai',
      ready_models: 2,
      configured_api_keys: 1,
      known_model_names: ['gpt-4.1'],
      keys: [
        {
          id: 'conn-oai-1',
          name: 'OpenAI key 1',
          adapter: 'openai',
          api_base: 'https://api.openai.com/v1',
          enabled: true,
          revision: 1,
          has_credential: true,
          key_ordinal: 1,
          credential_hint: '•••• 5K7T',
          verification_status: 'verified',
          last_used_at: '2026-12-15T10:20:00Z',
          created_at: '2026-12-11T08:00:00Z',
        },
      ],
    },
  ],
  pending_connect_jobs: [],
};

describe('BE1 .140/.141 provider directory compact view and exact key lookup (384–391)', () => {
  beforeEach(() => {
    saveLocale('zh-CN');
    invalidateForMutation('admin-token', '/api/v1/admin/providers', 'POST');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('matches localized brand aliases and exact key ordinals/suffixes while rejecting pasted secrets', () => {
    expect(
      matchesProviderOrModelQuery('谷歌', {
        id: 'google',
        name: 'Google AI Studio',
        integrationType: 'google',
      }),
    ).toBe(true);
    expect(
      matchesProviderOrModelQuery('谷歌 AI', {
        id: 'google',
        name: 'Google AI Studio',
        integrationType: 'google',
      }),
    ).toBe(true);
    expect(looksLikePastedSecret('sk-live-secret-1234567890abcdef')).toBe(true);
    expect(looksLikePastedSecret('AIzaSyD-1234567890abcdefg')).toBe(true);
    expect(looksLikePastedSecret('7K2P')).toBe(false);
    expect(looksLikePastedSecret('https://api.example.com/v1')).toBe(false);

    const keys = [
      { id: 'k1', key_ordinal: 1, credential_hint: '•••• 8M4R' },
      { id: 'k2', key_ordinal: 2, credential_hint: '•••• 7K2P' },
    ];
    expect(matchProviderKeyQuery('密钥 2', keys).matchedKeys.map(k => k.id)).toEqual(['k2']);
    expect(matchProviderKeyQuery('Key 2', keys).matchedKeys.map(k => k.id)).toEqual(['k2']);
    expect(matchProviderKeyQuery('7K2P', keys).matchedKeys.map(k => k.id)).toEqual(['k2']);
    expect(matchProviderKeyQuery('sk-live-secret-1234567890abcdef', keys).matchedKeys).toEqual([]);
  });

  it('384–391: collapses healthy keys behind one disclosure, finds 谷歌/Jev/密钥 2/7K2P cleanly, suppresses pasted secrets, and provides Show all + blank custom endpoint on no-match', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/api/v1/admin/providers/presets')) {
        return Response.json(PRESETS_RESPONSE);
      }
      if (url.endsWith('/api/v1/admin/providers')) {
        return Response.json(CONFIGURED_RESPONSE);
      }
      return Response.json({ data: {} });
    });
    vi.stubGlobal('fetch', fetchMock);

    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/admin/providers']}>
        <ProviderList />
      </MemoryRouter>,
    );

    // 384: Healthy keys are compact behind a single disclosure showing count + masked suffixes;
    // unconfigured presets (Google AI Studio, DeepSeek, TypeSafe) appear directly below.
    const disclosure = await screen.findByRole('button', { name: /2 把密钥 · 8M4R、7K2P/ });
    expect(disclosure.getAttribute('aria-expanded')).toBe('false');
    expect(screen.getByRole('button', { name: /1 把密钥 · 5K7T/ })).toBeTruthy();
    expect(screen.queryByRole('button', { name: '替换' })).toBeNull();
    const available = await screen.findByRole('list', { name: '可接入的供应商' });
    expect(within(available).getByText('Google AI Studio')).toBeTruthy();
    expect(within(available).getByText('TypeSafe')).toBeTruthy();
    expect(within(available).getByText('Jev')).toBeTruthy();
    // DeepSeek should NOT repeat "DeepSeek" below itself (387)
    expect(within(available).getAllByText('DeepSeek')).toHaveLength(1);

    // 386: Search "谷歌" finds Google AI Studio, and search box uses single accessible clear button
    const search = screen.getByLabelText('搜索供应商、模型或密钥尾号') as HTMLInputElement;
    expect(search.getAttribute('data-has-clear-button')).toBe('true');
    await user.type(search, '谷歌');
    expect(screen.getByText('Google AI Studio')).toBeTruthy();
    expect(screen.queryByText('OpenAI')).toBeNull();
    const clearBtn = screen.getByRole('button', { name: '清除搜索' });
    expect(clearBtn.getAttribute('data-search-clear')).toBe('true');
    await user.click(clearBtn);
    expect(search.value).toBe('');

    // 388: Search "7K2P" shows ONLY Key 2 with ONE Replace button (never Key 1!)
    await user.type(search, '7K2P');
    expect(screen.getByText(/密钥 2 · •••• 7K2P/)).toBeTruthy();
    expect(screen.queryByText(/8M4R/)).toBeNull();
    expect(screen.queryByText(/5K7T/)).toBeNull();
    const replaceBtns = screen.getAllByRole('button', { name: '替换' });
    expect(replaceBtns).toHaveLength(1);

    // 389: Search "密钥 2" ALSO isolates Key 2 only
    await user.click(screen.getByRole('button', { name: '清除搜索' }));
    await user.type(search, '密钥 2');
    expect(screen.getByText(/密钥 2 · •••• 7K2P/)).toBeTruthy();
    expect(screen.queryByText(/8M4R/)).toBeNull();

    // 390: Pasting a full secret is NEVER echoed in input/DOM and triggers ZERO extra network calls
    const callsBeforeSecret = fetchMock.mock.calls.length;
    await user.click(screen.getByRole('button', { name: '清除搜索' }));
    await user.click(search);
    await user.paste('sk-live-secret-1234567890abcdef');
    expect(search.value).toBe('');
    expect(screen.queryByText(/sk-live-secret/)).toBeNull();
    expect(screen.getByText(/此处不支持粘贴完整密钥搜索/)).toBeTruthy();
    expect(fetchMock.mock.calls.length).toBe(callsBeforeSecret);

    // 391: No-match shows "没有匹配的供应商", "显示全部", and "+ 添加自定义接口" (without copying arbitrary query!)
    await user.type(search, '星云服务');
    expect(screen.getByText('没有匹配的供应商')).toBeTruthy();
    expect(screen.getByRole('button', { name: '显示全部' })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: '添加自定义接口' }));
    const customDialog = await screen.findByRole('dialog');
    const urlInput = within(customDialog).queryByDisplayValue('星云服务');
    expect(urlInput).toBeNull();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await user.click(screen.getByRole('button', { name: '显示全部' }));
    expect(search.value).toBe('');
  });
});
