import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

const GRACE_MS = 1_500;
const STALE_BACKOFF_MS = [2_000, 5_000, 15_000, 30_000] as const;

export function parseTimestampMs(iso: string | null | undefined): number | null {
  if (!iso) return null;
  const parsed = Date.parse(iso);
  return Number.isFinite(parsed) ? parsed : null;
}

/**
 * True when a scheduled check timestamp has arrived or passed relative to `nowMs`.
 * O1 152–153: once a scheduled time arrives, retire future tense immediately rather
 * than promising a past timestamp as the next automatic check.
 */
export function isScheduledTimeDue(iso: string | null | undefined, nowMs: number): boolean {
  const ts = parseTimestampMs(iso);
  return ts !== null && ts <= nowMs;
}

/**
 * Shared due-time & visibility-change coalesced refresh hook (O1 .63 / Q1 .65).
 *
 * Guarantees:
 * - Zero idle or continuous polling (.55): schedules at most ONE timer to the
 *   soonest future `next_check_at` across enabled receipts (+1.5s grace), OR a
 *   bounded backoff (`2s -> 5s -> 15s -> 30s`, max 4 reads) while a due receipt
 *   or active background job is still catching up on the server.
 * - Stops immediately when the browser tab is hidden and performs one coalesced
 *   refresh when returning to a visible screen if any timestamp became due or
 *   active work was in progress.
 * - Exposes `nowMs` (updated strictly at transitions, never ticking every second)
 *   and `refreshIfStale()` for opening detail dialogs without manual page reloads.
 */
export function useScheduledDueRefresh({
  dueTimestamps,
  hasActiveWork = false,
  enabled = true,
  onRefresh,
}: {
  dueTimestamps: ReadonlyArray<string | null | undefined>;
  hasActiveWork?: boolean;
  enabled?: boolean;
  onRefresh: () => void;
}) {
  const [nowMs, setNowMs] = useState(() => Date.now());
  const onRefreshRef = useRef(onRefresh);
  onRefreshRef.current = onRefresh;

  const staleAttemptRef = useRef(0);
  const lastSignatureRef = useRef('');

  const parsedTimes = useMemo(() => {
    const valid: number[] = [];
    for (const raw of dueTimestamps) {
      const ms = parseTimestampMs(raw);
      if (ms !== null) valid.push(ms);
    }
    valid.sort((a, b) => a - b);
    return valid;
  }, [dueTimestamps]);

  const signature = useMemo(
    () => `${hasActiveWork ? '1' : '0'}:${parsedTimes.join(',')}`,
    [hasActiveWork, parsedTimes],
  );

  // Reset bounded backoff whenever the server returns a genuinely new receipt signature.
  if (lastSignatureRef.current !== signature) {
    lastSignatureRef.current = signature;
    staleAttemptRef.current = 0;
  }

  const hasOverdue = useMemo(
    () => parsedTimes.some(ts => ts <= nowMs),
    [parsedTimes, nowMs],
  );

  const soonestFuture = useMemo(
    () => parsedTimes.find(ts => ts > nowMs) ?? null,
    [parsedTimes, nowMs],
  );

  const refreshIfStale = useCallback(() => {
    if (!enabled) return;
    const current = Date.now();
    setNowMs(current);
    const anyDue = parsedTimes.some(ts => ts <= current);
    if (anyDue || hasActiveWork) {
      onRefreshRef.current();
    }
  }, [enabled, parsedTimes, hasActiveWork]);

  // Schedule ONE timer for either:
  // 1) bounded backoff when a due timestamp has arrived or active background work is running, or
  // 2) exact next future `next_check_at` (+1.5s grace).
  useEffect(() => {
    if (!enabled) return;
    if (typeof document !== 'undefined' && document.hidden) return;

    if (hasOverdue || hasActiveWork) {
      const attempt = staleAttemptRef.current;
      if (attempt >= STALE_BACKOFF_MS.length) {
        return;
      }
      const delay = STALE_BACKOFF_MS[attempt];
      const timer = window.setTimeout(() => {
        if (typeof document !== 'undefined' && document.hidden) return;
        staleAttemptRef.current = attempt + 1;
        setNowMs(Date.now());
        onRefreshRef.current();
      }, delay);
      return () => window.clearTimeout(timer);
    }

    if (soonestFuture !== null) {
      // Cap single setTimeout delay to 6 hours to avoid 32-bit timer overflow.
      const waitMs = Math.min(
        Math.max(500, soonestFuture - Date.now() + GRACE_MS),
        6 * 60 * 60 * 1000,
      );
      const timer = window.setTimeout(() => {
        if (typeof document !== 'undefined' && document.hidden) return;
        setNowMs(Date.now());
        onRefreshRef.current();
      }, waitMs);
      return () => window.clearTimeout(timer);
    }
  }, [enabled, hasOverdue, hasActiveWork, soonestFuture, signature, nowMs]);

  // Refresh once when returning to a visible tab if any receipt became due while hidden.
  useEffect(() => {
    if (!enabled || typeof document === 'undefined') return;
    const handleVisibility = () => {
      if (document.hidden) return;
      const current = Date.now();
      setNowMs(current);
      if (parsedTimes.some(ts => ts <= current) || hasActiveWork) {
        staleAttemptRef.current = 0;
        onRefreshRef.current();
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);
    return () => document.removeEventListener('visibilitychange', handleVisibility);
  }, [enabled, parsedTimes, hasActiveWork]);

  return { nowMs, hasOverdue, refreshIfStale };
}
