// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router';
import { useProviderDirectory } from '@/shell/useProviderDirectory';
import ProvidersRoute from '@/features/providers/page';
import { saveLocale } from '@/shell/ui-locale';

let activeDashboardContext: Record<string, unknown> = {};
vi.mock('@/shell/dashboard-context', async importOriginal => {
  const orig = await importOriginal<typeof import('@/shell/dashboard-context')>();
  return {
    ...orig,
    useDashboardContext: () => activeDashboardContext,
  };
});

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-probe">{`${loc.pathname}${loc.search}${loc.hash}`}</div>;
}

function DirectoryHookHarness() {
  useProviderDirectory(
    'tok-admin',
    { kind: 'installation', permissions: { platform_admin: true, write: true } } as never,
    true,
    '127-0-0-1-5596',
  );
  return <LocationProbe />;
}

describe('BL1 (.151) full-page provider redirect & BQ1 (.156) invalid/interrupted provider links', () => {
  beforeEach(() => {
    localStorage.clear();
    saveLocale('zh-CN');
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it.each([
    ['/admin/providers/127-0-0-1-5596/models', '/admin/models?provider=127-0-0-1-5596'],
    ['/admin/providers/127-0-0-1-5596/offers', '/admin/models?provider=127-0-0-1-5596'],
    ['/admin/providers/127-0-0-1-5596/consumption', '/admin/providers/127-0-0-1-5596/usage'],
    ['/admin/providers/127-0-0-1-5596/settlements', '/admin/providers/127-0-0-1-5596/usage'],
  ])('BL1: useProviderDirectory preserves %s -> %s instead of chopping to Keys', async (initial, expected) => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        new Response(
          JSON.stringify({
            data: [{ id: '11111111-1111-4111-8111-111111111111', slug: '127-0-0-1-5596', name: '127.0.0.1:5596' }],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        ),
      ),
    );

    render(
      <MemoryRouter initialEntries={[initial]}>
        <Routes>
          <Route path="*" element={<DirectoryHookHarness />} />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('location-probe').textContent).toBe(expected);
    });
  });

  it('BQ1 (433): missing provider on /usage shows neutral unavailable link state with single Back to providers button and no loading copy', () => {
    activeDashboardContext = {
      token: 'tok-admin',
      session: { kind: 'installation', permissions: { platform_admin: true, write: true } },
      providerDirectory: [{ id: '11111111-1111-4111-8111-111111111111', slug: 'jev', name: 'Jev' }],
      providerDirectoryLoading: false,
      providerDirectoryError: '',
    };

    render(
      <MemoryRouter initialEntries={['/admin/providers/missing-slug/usage']}>
        <Routes>
          <Route path="/admin/providers/:providerId/:section" element={<ProvidersRoute />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(screen.getByText('此供应商链接不可用')).toBeTruthy();
    expect(screen.getByRole('link', { name: '返回供应商列表' }).getAttribute('href')).toBe('/admin/providers');
    expect(screen.queryByText(/正在加载/)).toBeNull();
    expect(screen.queryByText(/missing-slug/)).toBeNull();
    expect(screen.queryByRole('button', { name: /重试/ })).toBeNull();
  });

  it('BQ1 (434): transient directory error on /usage keeps route intact and explains automatic recovery', () => {
    activeDashboardContext = {
      token: 'tok-admin',
      session: { kind: 'installation', permissions: { platform_admin: true, write: true } },
      providerDirectory: [],
      providerDirectoryLoading: false,
      providerDirectoryError: 'Failed to fetch',
    };

    render(
      <MemoryRouter initialEntries={['/admin/providers/127-0-0-1-5596/usage?days=30']}>
        <Routes>
          <Route path="/admin/providers/:providerId/:section" element={<ProvidersRoute />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(screen.getByText('暂时无法连接')).toBeTruthy();
    expect(screen.getByText('恢复连接后将自动显示用量与结算。')).toBeTruthy();
    expect(screen.getByRole('link', { name: '返回供应商列表' }).getAttribute('href')).toBe('/admin/providers');
    expect(screen.queryByText(/正在加载/)).toBeNull();
  });
});
