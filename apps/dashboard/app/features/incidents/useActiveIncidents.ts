import { useCallback, useEffect, useRef, useState } from 'react';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { loadIncidents, type EnrichedConnectionIncident } from './api';

export const ACTIVE_INCIDENTS_CACHE_KEY = '/api/v1/admin/incidents?status=active:list';
const INCIDENTS_UPDATED_EVENT = 'niu:admin-incidents-updated';
const RETRY_DELAYS_MS = [3_000, 6_000, 12_000, 24_000, 30_000] as const;
const STEADY_RECOVERY_MS = 60_000;
const HEALTHY_REFRESH_MS = 30_000;

export type ActiveIncidentsState = {
  items: EnrichedConnectionIncident[];
  checked: boolean;
  error: boolean;
  retrying: boolean;
  lastObservedAt: string | null;
  refreshNow: () => void;
};

/**
 * BT1 (.160, 442 & 445): Single shared consumer for `/api/v1/admin/incidents?status=active`.
 * - Preserves the last verified incident list and timestamp across transient read failures.
 * - Retries independently with bounded backoff + `online` listener, updating in place
 *   without stealing focus.
 * - Sets `retrying = true` ONLY while a real retry attempt is actually scheduled or running.
 */
export function useActiveIncidents(token: string, enabled = true): ActiveIncidentsState {
  const cachedItems = enabled
    ? peekQuery<EnrichedConnectionIncident[]>(token, ACTIVE_INCIDENTS_CACHE_KEY)
    : undefined;
  const [items, setItems] = useState<EnrichedConnectionIncident[]>(() => cachedItems ?? []);
  const [checked, setChecked] = useState(() => cachedItems !== undefined);
  const [error, setError] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const [lastObservedAt, setLastObservedAt] = useState<string | null>(() =>
    cachedItems !== undefined ? new Date().toISOString() : null,
  );
  const [manualTick, setManualTick] = useState(0);

  const retryAttemptRef = useRef(0);
  const timerRef = useRef<number | null>(null);
  const inFlightRef = useRef(false);

  const refreshNow = useCallback(() => {
    retryAttemptRef.current = 0;
    setManualTick(value => value + 1);
  }, []);

  useEffect(() => {
    if (!enabled || !token) return;
    let disposed = false;
    const controller = new AbortController();

    function clearTimer() {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    }

    async function runFetch() {
      if (disposed || inFlightRef.current) return;
      clearTimer();
      inFlightRef.current = true;
      try {
        const nextItems = await fetchQuery<EnrichedConnectionIncident[]>(
          token,
          ACTIVE_INCIDENTS_CACHE_KEY,
          async signal => {
            const page = await loadIncidents(token, 'active', signal);
            return page.data;
          },
          { freshMs: 0, awaitRevalidate: true, background: true, signal: controller.signal },
        );
        if (disposed || controller.signal.aborted) return;
        const observedAt = new Date().toISOString();
        retryAttemptRef.current = 0;
        setItems(nextItems);
        setLastObservedAt(observedAt);
        setError(false);
        setRetrying(false);
        setChecked(true);
        window.dispatchEvent(
          new CustomEvent(INCIDENTS_UPDATED_EVENT, {
            detail: { items: nextItems, observedAt },
          }),
        );
        timerRef.current = window.setTimeout(() => {
          void runFetch();
        }, HEALTHY_REFRESH_MS);
      } catch {
        if (disposed || controller.signal.aborted) return;
        setError(true);
        setChecked(true);
        const attempt = retryAttemptRef.current;
        const delayMs =
          attempt < RETRY_DELAYS_MS.length
            ? RETRY_DELAYS_MS[attempt]
            : STEADY_RECOVERY_MS;
        retryAttemptRef.current = Math.min(attempt + 1, RETRY_DELAYS_MS.length);
        setRetrying(true);
        timerRef.current = window.setTimeout(() => {
          void runFetch();
        }, delayMs);
      } finally {
        inFlightRef.current = false;
      }
    }

    const handlePeerUpdate = (event: Event) => {
      if (disposed) return;
      const detail = (event as CustomEvent<{ items: EnrichedConnectionIncident[]; observedAt: string }>).detail;
      if (!detail || !Array.isArray(detail.items)) return;
      retryAttemptRef.current = 0;
      setItems(detail.items);
      setLastObservedAt(detail.observedAt);
      setError(false);
      setRetrying(false);
      setChecked(true);
    };

    const handleResumeCheck = () => {
      if (disposed) return;
      if (document.visibilityState === 'hidden') return;
      retryAttemptRef.current = 0;
      void runFetch();
    };

    window.addEventListener(INCIDENTS_UPDATED_EVENT, handlePeerUpdate);
    window.addEventListener('online', handleResumeCheck);
    window.addEventListener('focus', handleResumeCheck);
    document.addEventListener('visibilitychange', handleResumeCheck);
    void runFetch();

    return () => {
      disposed = true;
      clearTimer();
      controller.abort();
      window.removeEventListener(INCIDENTS_UPDATED_EVENT, handlePeerUpdate);
      window.removeEventListener('online', handleResumeCheck);
      window.removeEventListener('focus', handleResumeCheck);
      document.removeEventListener('visibilitychange', handleResumeCheck);
    };
  }, [token, enabled, manualTick]);

  return {
    items,
    checked,
    error,
    retrying,
    lastObservedAt,
    refreshNow,
  };
}
