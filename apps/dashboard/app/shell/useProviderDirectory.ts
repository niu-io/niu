import { useEffect, useMemo, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { request } from '@/lib/api-client';
import { useCachedQuery } from '@/lib/query-cache';
import { canManagePlatform, type AdminSession } from './dashboard-context';
import { resolveProvider, type ProviderIdentity } from './provider-route';

const TRANSIENT_DIRECTORY_BACKOFF_MS = [1500, 4000, 8000];

export function useProviderDirectory(
  token: string,
  session: AdminSession | null,
  supplierArea: boolean,
  adminSupplierId: string,
) {
  const location = useLocation();
  const navigate = useNavigate();
  const platformManager = canManagePlatform(session);
  const enabled = Boolean(supplierArea && session && platformManager && token);

  const {
    data: fetchedProviders,
    loading: providerQueryLoading,
    error: providerQueryError,
    reload: reloadProviders,
  } = useCachedQuery<{ data: ProviderIdentity[] }>(
    token,
    enabled ? '/api/v1/admin/providers' : null,
    signal => request<{ data: ProviderIdentity[] }>(token, '/api/v1/admin/providers', 'GET', undefined, signal),
    {
      enabled,
      persist: true,
      keepPreviousData: true,
    },
  );

  useEffect(() => {
    const refresh = () => reloadProviders();
    window.addEventListener('niu:supplier-profile-updated', refresh);
    window.addEventListener('niu:provider-profile-updated', refresh);
    return () => {
      window.removeEventListener('niu:supplier-profile-updated', refresh);
      window.removeEventListener('niu:provider-profile-updated', refresh);
    };
  }, [reloadProviders]);

  const authorizedProviders = useMemo<ProviderIdentity[]>(() => {
    if (!session || !platformManager) return [];
    return fetchedProviders?.data ?? [];
  }, [session, platformManager, fetchedProviders]);

  const providerDirectoryLoading = Boolean(enabled && providerQueryLoading);
  // The directory is also loaded by ProviderNav, which renders this query's
  // error and retry. Expose the failure so a provider detail route does not
  // mistake an empty directory for a missing Provider.
  const providerDirectoryError = enabled ? providerQueryError : '';
  const adminSupplierName = resolveProvider(adminSupplierId, authorizedProviders)?.name ?? '';

  // BQ1 (434): Automatically recover transient directory read failures with bounded
  // backoff and online reconnection, cancelling cleanly on route change or unmount.
  const retryAttemptRef = useRef(0);
  useEffect(() => {
    if (!enabled || !providerDirectoryError) {
      retryAttemptRef.current = 0;
      return;
    }
    const isAuthLoss = /\b(401|403|unauthorized|forbidden)\b/i.test(providerDirectoryError);
    if (isAuthLoss) return;

    let timer: number | null = null;
    if (retryAttemptRef.current < TRANSIENT_DIRECTORY_BACKOFF_MS.length) {
      const delay = TRANSIENT_DIRECTORY_BACKOFF_MS[retryAttemptRef.current];
      retryAttemptRef.current += 1;
      timer = window.setTimeout(() => {
        reloadProviders();
      }, delay);
    }
    const onOnline = () => {
      retryAttemptRef.current = 0;
      reloadProviders();
    };
    window.addEventListener('online', onOnline);
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      window.removeEventListener('online', onOnline);
    };
  }, [enabled, providerDirectoryError, location.pathname, location.search, reloadProviders]);

  useEffect(() => {
    const parts = location.pathname.split('/');
    const index = parts[1] === 'admin' ? 3 : 2;
    if (parts[index - 1] !== 'providers' && parts[index - 1] !== 'suppliers') return;
    const provider = resolveProvider(decodeURIComponent(parts[index] ?? ''), authorizedProviders);
    if (!provider) return;
    const nextParts = [...parts];
    if (provider.slug) {
      nextParts[index] = encodeURIComponent(provider.slug);
    }
    if (nextParts[1] === 'admin' && nextParts[2] === 'providers' && nextParts.length >= 5) {
      const section = decodeURIComponent(nextParts[4] ?? '');
      // BL1 (.151): Never chop /models, /offers, or /consumption onto Keys!
      if (section === 'models' || section === 'offers') {
        const canonicalProvider = provider.slug || provider.id;
        const sp = new URLSearchParams(location.search);
        sp.delete('supplier');
        sp.set('provider', canonicalProvider);
        navigate(
          {
            pathname: '/admin/models',
            search: sp.size ? `?${sp.toString()}` : '',
            hash: location.hash,
          },
          { replace: true },
        );
        return;
      }
      if (section === 'settlements' || section === 'consumption') {
        nextParts[4] = 'usage';
      } else if (section !== 'usage') {
        nextParts.splice(4);
      }
    }
    const nextPathname = nextParts.join('/');
    if (nextPathname === location.pathname) return;
    navigate({ pathname: nextPathname, search: location.search, hash: location.hash }, { replace: true });
  }, [location.pathname, location.search, location.hash, authorizedProviders, navigate]);

  return {
    authorizedProviders,
    providerDirectoryLoading,
    providerDirectoryError,
    reloadProviderDirectory: reloadProviders,
    adminSupplierName,
  };
}
