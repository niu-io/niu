import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { useEffect, useState } from 'react';
import { invalidateQueries, peekQuery, primeQuery } from '@/lib/query-cache';

type ReadinessPayload = { ready: boolean; reason: string | null };
type State = {
  scope: string;
  retainContent: boolean;
  status: 'loading' | 'ready' | 'blocked' | 'error';
  reason: string | null;
};

const FUNDING_CHANNEL_NAME = 'niu-funding-readiness';
const FUNDING_STORAGE_PING_KEY = 'niu.funding-readiness.ping';
const BLOCKED_REVALIDATE_INTERVAL_MS = 5_000;

function readinessCacheKey(organization?: string | null, authorityKey?: string): string {
  return `GET:/api/v1/payments/readiness:${authorityKey ?? ''}:${organization ?? 'default'}`;
}

/**
 * Broadcasts a customer funding/credit/grant update across the current window and
 * other open tabs so active Playground/Overview sessions converge immediately
 * without requiring manual page reloads.
 */
export function notifyFundingChanged(organizationId?: string | null) {
  invalidateQueries(
    full =>
      full.includes('GET:/api/v1/payments/readiness:') ||
      full.includes('/billing/balance') ||
      (organizationId ? full.includes(organizationId) : false),
    { remove: true },
  );
  if (typeof window === 'undefined') return;
  window.dispatchEvent(new CustomEvent('niu:payment-mode', { detail: { organizationId: organizationId ?? null } }));
  try {
    if (typeof BroadcastChannel !== 'undefined') {
      const ch = new BroadcastChannel(FUNDING_CHANNEL_NAME);
      ch.postMessage({ type: 'funding-changed', organizationId: organizationId ?? null, at: Date.now() });
      ch.close();
    }
  } catch {
    // BroadcastChannel may be unavailable in restricted contexts.
  }
  try {
    window.localStorage.setItem(
      FUNDING_STORAGE_PING_KEY,
      JSON.stringify({ organizationId: organizationId ?? null, at: Date.now() }),
    );
  } catch {
    // Ignore storage quota / privacy mode errors.
  }
}

/** Fail closed across unverified scopes, cache verified scopes across SPA transitions, and clear cache on failure. */
export function usePaymentReadiness(token: string, organization?: string | null, authorityKey?: string) {
  const enabled = Boolean(token);
  const scope = JSON.stringify([token, authorityKey ?? '', organization ?? null]);
  const cacheKey = readinessCacheKey(organization, authorityKey);

  const [state, setState] = useState<State>(() => {
    if (!enabled) return { scope: '', retainContent: false, status: 'loading', reason: null };
    const cached = peekQuery<ReadinessPayload>(token, cacheKey);
    if (cached) {
      return {
        scope,
        retainContent: cached.ready,
        status: cached.ready ? 'ready' : 'blocked',
        reason: cached.reason,
      };
    }
    return { scope: '', retainContent: false, status: 'loading', reason: null };
  });
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    if (!enabled) {
      setState({ scope: '', retainContent: false, status: 'loading', reason: null });
      return;
    }
    let alive = true;
    let pending: AbortController | undefined;

    const cached = peekQuery<ReadinessPayload>(token, cacheKey);
    if (cached) {
      setState({
        scope,
        retainContent: cached.ready,
        status: cached.ready ? 'ready' : 'blocked',
        reason: cached.reason,
      });
    }

    const refresh = async () => {
      pending?.abort();
      const controller = new AbortController();
      pending = controller;
      try {
        const response = await fetch(
          '/api/v1/payments/readiness' + (organization ? '?organization=' + encodeURIComponent(organization) : ''),
          { headers: { Authorization: 'Bearer ' + token }, cache: 'no-store', signal: controller.signal },
        );
        if (!response.ok) throw new Error('Readiness unavailable');
        const { data } = await response.json();
        if (typeof data?.ready !== 'boolean' || (data.reason !== null && typeof data.reason !== 'string')) {
          throw new Error('Invalid readiness');
        }
        if (alive && !controller.signal.aborted) {
          primeQuery(token, cacheKey, { ready: data.ready, reason: data.reason });
          setState({
            scope,
            retainContent: data.ready,
            status: data.ready ? 'ready' : 'blocked',
            reason: data.reason,
          });
        }
      } catch {
        if (alive && !controller.signal.aborted) {
          invalidateQueries(full => full === `${token}::${cacheKey}`, { remove: true });
          setState(previous => ({
            scope,
            retainContent: previous.scope === scope && previous.retainContent,
            status: 'error',
            reason: null,
          }));
        }
      }
    };

    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') void refresh();
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key === FUNDING_STORAGE_PING_KEY) void refresh();
    };

    let channel: BroadcastChannel | null = null;
    try {
      if (typeof BroadcastChannel !== 'undefined') {
        channel = new BroadcastChannel(FUNDING_CHANNEL_NAME);
        channel.onmessage = () => {
          void refresh();
        };
      }
    } catch {
      channel = null;
    }

    void refresh();
    window.addEventListener('niu:payment-mode', refresh);
    window.addEventListener('focus', refresh);
    window.addEventListener('online', refresh);
    window.addEventListener('storage', onStorage);
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      alive = false;
      pending?.abort();
      channel?.close();
      window.removeEventListener('niu:payment-mode', refresh);
      window.removeEventListener('focus', refresh);
      window.removeEventListener('online', refresh);
      window.removeEventListener('storage', onStorage);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [enabled, token, organization, scope, cacheKey, revision]);

  // While blocked waiting for funding, lightly revalidate while the tab is visible so
  // external grants/top-ups from another administrator session clear the banner promptly.
  useEffect(() => {
    if (!enabled || state.scope !== scope || state.status !== 'blocked') return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') {
        setRevision(value => value + 1);
      }
    }, BLOCKED_REVALIDATE_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [enabled, scope, state.scope, state.status]);

  const cachedForCurrent =
    enabled && state.scope !== scope ? peekQuery<ReadinessPayload>(token, cacheKey) : undefined;
  const resolved: Omit<State, 'scope'> =
    state.scope === scope
      ? state
      : cachedForCurrent
        ? {
            retainContent: cachedForCurrent.ready,
            status: cachedForCurrent.ready ? 'ready' : 'blocked',
            reason: cachedForCurrent.reason,
          }
        : { retainContent: false, status: 'loading', reason: null };

  return {
    ...resolved,
    retry: () => {
      if (enabled) {
        invalidateQueries(full => full === `${token}::${cacheKey}`, { remove: true });
      }
      setState(previous => ({ ...previous, scope, status: 'loading', reason: null }));
      setRevision(value => value + 1);
    },
  };
}
