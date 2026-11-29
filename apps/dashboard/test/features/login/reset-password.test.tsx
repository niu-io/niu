import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import ResetPasswordRoute from '@/features/login/reset-page';
import { saveLocale } from '@/shell/locale';

vi.mock('@/shell/branding', () => ({
  useBranding: () => ({ settings: { display_name: 'Niu', logo_data_url: null }, logo: '/favicon.ico' }),
}));
vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({ token: '', sessionChecked: true, session: null, error: '' }),
}));

const token = `niu_reset_${'a'.repeat(64)}`;

function view(entry: string | { pathname: string; hash: string }) {
  saveLocale('en');
  vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() })));
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route path="/reset-password" element={<ResetPasswordRoute />} />
        <Route path="/login" element={<p>login page</p>} />
      </Routes>
    </MemoryRouter>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('password reset page', () => {
  it('explains the administrator-issued link when no secret is present', () => {
    view('/reset-password');
    expect(screen.getByRole('heading', { name: 'Forgot your password?' })).toBeTruthy();
    expect(screen.getByText(/does not email password resets/)).toBeTruthy();
    expect(screen.queryByLabelText('New password')).toBeNull();
    expect(screen.getByRole('link', { name: 'Back to sign in' }).getAttribute('href')).toBe('/login');
  });

  it('ignores a malformed secret instead of showing the form', () => {
    view({ pathname: '/reset-password', hash: '#token=not-a-reset-token' });
    expect(screen.getByRole('heading', { name: 'Forgot your password?' })).toBeTruthy();
  });

  it('validates locally, submits the secret once and ends on a sign-in prompt', async () => {
    const fetchMock = vi.fn(async () => Response.json({ sign_in_required: true }));
    vi.stubGlobal('fetch', fetchMock);
    const user = userEvent.setup();
    view({ pathname: '/reset-password', hash: `#token=${token}` });
    expect(screen.getByRole('heading', { name: 'Set a new password' })).toBeTruthy();

    await user.type(screen.getByLabelText('New password'), 'short');
    await user.type(screen.getByLabelText('Confirm new password'), 'short');
    await user.click(screen.getByRole('button', { name: 'Save new password' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/at least 8 characters/);
    expect(fetchMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('New password'));
    await user.clear(screen.getByLabelText('Confirm new password'));
    await user.type(screen.getByLabelText('New password'), 'a long new passphrase');
    await user.type(screen.getByLabelText('Confirm new password'), 'a different passphrase');
    await user.click(screen.getByRole('button', { name: 'Save new password' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/do not match/);
    expect(fetchMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('Confirm new password'));
    await user.type(screen.getByLabelText('Confirm new password'), 'a long new passphrase');
    await user.click(screen.getByRole('button', { name: 'Save new password' }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe('/api/v1/auth/password/reset');
    expect(init.method).toBe('POST');
    expect(JSON.parse(String(init.body))).toEqual({ token, password: 'a long new passphrase' });
    expect(await screen.findByRole('heading', { name: 'Password updated' })).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Sign in' }).getAttribute('href')).toBe('/login');
  });

  it('transitions to the reset form when a valid token hash arrives on an already-open guide page', async () => {
    view('/reset-password');
    expect(screen.getByRole('heading', { name: 'Forgot your password?' })).toBeTruthy();
    window.history.pushState(null, '', `/reset-password#token=${token}`);
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(await screen.findByRole('heading', { name: 'Set a new password' })).toBeTruthy();
    expect(window.location.hash).toBe('');
  });

  it('shows the server explanation for an expired or spent link', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json(
      { error: { message: 'This reset link is invalid or has expired. Ask your administrator for a new one.' } },
      { status: 400 },
    )));
    const user = userEvent.setup();
    view({ pathname: '/reset-password', hash: `#token=${token}` });
    await user.type(screen.getByLabelText('New password'), 'a long new passphrase');
    await user.type(screen.getByLabelText('Confirm new password'), 'a long new passphrase');
    await user.click(screen.getByRole('button', { name: 'Save new password' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/invalid or has expired/);
  });
});
