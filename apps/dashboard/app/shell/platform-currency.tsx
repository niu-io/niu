import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import type { PlatformUnitInfo } from '../lib/money';
import { fetchQuery, peekQuery } from '@/lib/query-cache';

export type BillingMode = 'currency' | 'credits';

type CurrencyPayload = {
  currency: string;
  billingMode: BillingMode;
  unit: PlatformUnitInfo | null;
  error: string;
};

type CurrencyState = {
  currency: string;
  billingMode: BillingMode;
  unit: PlatformUnitInfo | null;
  error: string;
  ready?: boolean;
  failed?: boolean;
  reload: () => void;
};

const currencyChannel = 'niu:platform-currency-changed';
export function notifyCurrencySaved() {
  try {
    const channel = new BroadcastChannel(currencyChannel);
    channel.postMessage('refresh');
    channel.close();
  } catch {
    // Restricted browsers still have the manual refresh action.
  }
}

const CURRENCY_CACHE_KEY = 'GET:/api/v1/public/currency';

// No guessed currency while durable platform configuration is unavailable.
const CurrencyContext = createContext<CurrencyState>({
  currency: '',
  billingMode: 'currency',
  unit: null,
  error: '',
  ready: false,
  reload: () => {},
});

export function usePlatformCurrency() {
  return useContext(CurrencyContext);
}

export function PlatformCurrencyProvider({ children }: { children: ReactNode }) {
  const initial = peekQuery<CurrencyPayload>('public', CURRENCY_CACHE_KEY, { persist: true });
  const [failed, setFailed] = useState(false);
  const [ready, setReady] = useState(() => initial !== undefined);
  const [currency, setCurrency] = useState(() => initial?.currency ?? '');
  const [billingMode, setBillingMode] = useState<BillingMode>(() => initial?.billingMode ?? 'currency');
  const [unit, setUnit] = useState<PlatformUnitInfo | null>(() => initial?.unit ?? null);
  const [error, setError] = useState(() => initial?.error ?? '');
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    if (currency) return;
    try {
      const channel = new BroadcastChannel(currencyChannel);
      channel.onmessage = event => {
        if (event.data === 'refresh') setRevision(value => value + 1);
      };
      return () => channel.close();
    } catch {
      // No cross-tab messaging available.
    }
  }, [currency]);

  useEffect(() => {
    const controller = new AbortController();
    const cached = peekQuery<CurrencyPayload>('public', CURRENCY_CACHE_KEY, { persist: true });
    if (!cached) {
      setError('');
      setReady(false);
    }
    setFailed(false);

    void fetchQuery<CurrencyPayload>(
      'public',
      CURRENCY_CACHE_KEY,
      async signal => {
        const response = await fetch('/api/v1/public/currency', { signal });
        if (!response.ok) throw new Error('Platform currency is unavailable.');
        const body = await response.json();
        const value = body?.data?.currency;
        if (value !== null && (typeof value !== 'string' || !/^[A-Z]{3}$/.test(value))) {
          throw new Error('Invalid platform currency.');
        }
        const rawMode = body?.data?.billing_mode;
        const nextMode: BillingMode = rawMode === 'credits' ? 'credits' : 'currency';
        const rawUnit = body?.data?.unit;
        const nextUnit: PlatformUnitInfo | null =
          rawUnit && typeof rawUnit === 'object' && typeof rawUnit.name === 'string'
            ? {
                revision: String(rawUnit.revision ?? '1'),
                name: rawUnit.name,
                display_precision: typeof rawUnit.display_precision === 'number' ? rawUnit.display_precision : 2,
                atoms_per_unit: String(rawUnit.atoms_per_unit ?? '1000000000'),
              }
            : null;
        const nextCurrency = value ?? '';
        const nextError = !value && nextMode === 'currency' ? 'Configure the platform currency in Admin → Settings.' : '';
        return { currency: nextCurrency, billingMode: nextMode, unit: nextUnit, error: nextError };
      },
      {
        persist: true,
        force: revision > 0,
        freshMs: 0,
        awaitRevalidate: true,
        background: true,
        signal: controller.signal,
      },
    )
      .then(payload => {
        if (!controller.signal.aborted) {
          setCurrency(payload.currency);
          setBillingMode(payload.billingMode);
          setUnit(payload.unit);
          setError(payload.error);
        }
      })
      .catch(cause => {
        if (!controller.signal.aborted) {
          setFailed(true);
          setCurrency('');
          setError(cause instanceof Error ? cause.message : 'Platform currency is unavailable.');
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setReady(true);
      });
    return () => controller.abort();
  }, [revision]);

  return (
    <CurrencyContext.Provider
      value={{
        currency,
        billingMode,
        unit,
        error,
        ready,
        failed,
        reload: () => setRevision(value => value + 1),
      }}
    >
      {children}
    </CurrencyContext.Provider>
  );
}
