import { fetchQuery, invalidateQueries, isAbortError, peekQuery } from './query-cache';

export type OAuthProvider = 'github' | 'google';
export type RegistrationModeConfig = 'disabled' | 'approval_required' | 'open';

export type AuthConfig = {
  password_login?: boolean;
  browser_token_login?: boolean;
  demo_login?: boolean;
  password_reset_email?: boolean;
  setup_required?: boolean;
  registration_mode?: RegistrationModeConfig;
  oauth_providers?: OAuthProvider[];
  [key: string]: unknown;
};

export const AUTH_CONFIG_ENDPOINT = '/api/v1/auth/config';
const AUTH_CONFIG_TIMEOUT_MS = 10_000;

export function peekAuthConfig(): AuthConfig | undefined {
  return peekQuery<AuthConfig>('public', AUTH_CONFIG_ENDPOINT);
}

export function invalidateAuthConfigCache(): void {
  invalidateQueries(key => key.startsWith(`public::${AUTH_CONFIG_ENDPOINT}`));
}

export async function loadAuthConfig(options?: {
  signal?: AbortSignal;
  force?: boolean;
  freshMs?: number;
}): Promise<AuthConfig> {
  try {
    return await fetchQuery<AuthConfig>(
      'public',
      AUTH_CONFIG_ENDPOINT,
      async signal => {
        const timeoutController = new AbortController();
        const forwardAbort = () => timeoutController.abort();
        signal.addEventListener('abort', forwardAbort, { once: true });
        const timer = globalThis.setTimeout(() => timeoutController.abort(), AUTH_CONFIG_TIMEOUT_MS);
        try {
          const response = await fetch(AUTH_CONFIG_ENDPOINT, {
            signal: timeoutController.signal,
            cache: 'no-store',
          });
          if (!response.ok) {
            throw new Error('Sign-in configuration unavailable');
          }
          const value = await response.json();
          if (!value || typeof value !== 'object' || Array.isArray(value)) {
            throw new Error('Invalid capability response');
          }
          return value as AuthConfig;
        } finally {
          globalThis.clearTimeout(timer);
          signal.removeEventListener('abort', forwardAbort);
        }
      },
      {
        signal: options?.signal,
        force: options?.force,
        freshMs: options?.freshMs ?? 5_000,
        awaitRevalidate: true,
        background: true,
      },
    );
  } catch (error) {
    if (!isAbortError(error)) {
      invalidateQueries(key => key.startsWith(`public::${AUTH_CONFIG_ENDPOINT}`));
    }
    throw error;
  }
}
