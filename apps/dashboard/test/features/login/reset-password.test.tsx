import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router';
import ResetPasswordRoute from '@/features/login/reset-page';
import { invalidateAuthConfigCache } from '@/lib/auth-config';
import { saveLocale } from '@/shell/locale';

vi.mock('@/shell/branding', () => ({
  useBranding: () => ({ settings: { display_name: 'Niu', logo_data_url: null }, logo: '/favicon.ico' }),
}));
vi.mock('@/shell/dashboard-context', () => ({
  useDashboardContext: () => ({ token: '', sessionChecked: true, session: null, error: '' }),
}));

const token = `niu_reset_${'a'.repeat(64)}`;

function view(entry: string | { pathname: string; search?: string; hash?: string }) {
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

beforeEach(() => invalidateAuthConfigCache());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('password reset page', () => {
  it('shows the self-service forgot-password email form when email delivery is enabled', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === '/api/v1/auth/config') {
        return Response.json({ password_login: true, password_reset_email: true });
      }
      if (url === '/api/v1/auth/password/forgot' && init?.method === 'POST') {
        return Response.json({ status: 'accepted' }, { status: 202 });
      }
      return Response.json({}, { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);
    const user = userEvent.setup();
    view({ pathname: '/reset-password', search: '?email=user%40example.test&returnTo=%2Fgenerations%3Fnew%3D1' });

    const emailInput = await screen.findByLabelText('Email') as HTMLInputElement;
    expect(emailInput.value).toBe('user@example.test');
    await user.click(screen.getByRole('button', { name: 'Send reset link' }));

    expect(await screen.findByRole('heading', { name: 'Check your email' })).toBeTruthy();
    const forgotCall = fetchMock.mock.calls.find(([u]) => String(u) === '/api/v1/auth/password/forgot') as [string, RequestInit];
    expect(JSON.parse(String(forgotCall[1].body))).toEqual({ email: 'user@example.test' });
    const resendButton = screen.getByRole('button', { name: 'Resend email in 60s' }) as HTMLButtonElement;
    expect(resendButton.disabled).toBe(true);
    expect(screen.getByRole('link', { name: 'Back to sign in' }).getAttribute('href')).toBe('/login?email=user%40example.test&returnTo=%2Fgenerations%3Fnew%3D1');
  });

  it('enables resending after the 60-second cooldown and surfaces Retry-After on 429', async () => {
    let forgotAttempts = 0;
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === '/api/v1/auth/config') {
        return Response.json({ password_login: true, password_reset_email: true });
      }
      if (url === '/api/v1/auth/password/forgot' && init?.method === 'POST') {
        forgotAttempts += 1;
        if (forgotAttempts === 3) {
          return Response.json({}, { status: 429, headers: { 'Retry-After': '45' } });
        }
        return Response.json({ status: 'accepted' }, { status: 202 });
      }
      return Response.json({}, { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);
    vi.useFakeTimers();
    view({ pathname: '/reset-password', search: '?email=user%40example.test&returnTo=%2Fgenerations%3Fnew%3D1' });

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect((screen.getByLabelText('Email') as HTMLInputElement).value).toBe('user@example.test');
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Send reset link' }));
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(screen.getByRole('heading', { name: 'Check your email' })).toBeTruthy();
    expect((screen.getByRole('button', { name: 'Resend email in 60s' }) as HTMLButtonElement).disabled).toBe(true);

    // Advance through the 60-second cooldown one second at a time.
    for (let i = 0; i < 60; i += 1) {
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
    }

    const resendReady = screen.getByRole('button', { name: 'Resend email' }) as HTMLButtonElement;
    expect(resendReady.disabled).toBe(false);
    await act(async () => {
      fireEvent.click(resendReady);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(forgotAttempts).toBe(2);
    expect(screen.getByRole('status').textContent).toMatch(/earlier links are no longer valid/);
    expect((screen.getByRole('button', { name: 'Resend email in 60s' }) as HTMLButtonElement).disabled).toBe(true);

    // Next cooldown expires -> backend returns 429 with Retry-After: 45.
    for (let i = 0; i < 60; i += 1) {
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
    }
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Resend email' }));
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(forgotAttempts).toBe(3);
    expect(screen.getByRole('alert').textContent).toMatch(/Too many requests/);
    expect((screen.getByRole('button', { name: 'Resend email in 45s' }) as HTMLButtonElement).disabled).toBe(true);

    // Switching email clears cooldown and returns to the form.
    fireEvent.click(screen.getByRole('button', { name: 'Use a different email' }));
    expect(screen.getByRole('heading', { name: 'Forgot your password?' })).toBeTruthy();
  });

  it('validates the email locally and surfaces 429 rate limits on forgot-password requests', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url === '/api/v1/auth/config') {
        return Response.json({ password_login: true, password_reset_email: true });
      }
      if (url === '/api/v1/auth/password/forgot') {
        return Response.json({}, { status: 429 });
      }
      return Response.json({}, { status: 404 });
    });
    vi.stubGlobal('fetch', fetchMock);
    const user = userEvent.setup();
    view('/reset-password');

    const emailInput = await screen.findByLabelText('Email');
    await user.type(emailInput, 'not-an-email');
    await user.click(screen.getByRole('button', { name: 'Send reset link' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/valid email/);
    expect(fetchMock.mock.calls.filter(([u]) => String(u) === '/api/v1/auth/password/forgot')).toHaveLength(0);

    await user.clear(emailInput);
    await user.type(emailInput, 'member@example.test');
    await user.click(screen.getByRole('button', { name: 'Send reset link' }));
    expect((await screen.findByRole('alert')).textContent).toMatch(/Too many requests/);
  });

  it('explains the administrator-issued link when email delivery is disabled', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({ password_login: true, password_reset_email: false })));
    view('/reset-password');
    expect(await screen.findByText(/Email password recovery is not configured/)).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Forgot your password?' })).toBeTruthy();
    expect(screen.queryByLabelText('New password')).toBeNull();
    expect(screen.getByRole('link', { name: 'Back to sign in' }).getAttribute('href')).toBe('/login');
  });

  it('ignores a malformed secret instead of showing the form', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({ password_login: true, password_reset_email: false })));
    view({ pathname: '/reset-password', hash: '#token=not-a-reset-token' });
    expect(await screen.findByText(/Email password recovery is not configured/)).toBeTruthy();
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
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({ password_login: true, password_reset_email: false })));
    view('/reset-password');
    expect(await screen.findByText(/Email password recovery is not configured/)).toBeTruthy();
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
