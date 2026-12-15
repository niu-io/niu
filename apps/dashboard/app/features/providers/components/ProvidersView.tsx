import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useProviderParams } from '@/shell/provider-route';
import { useSearchParams } from 'react-router';
import {
  IconCheck,
  IconPlus,
  IconRefresh,
  IconServer2 as Router,
  IconShieldExclamation as ShieldAlert,
} from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { pooledConnectionsFor } from '@/features/provider-business/provider-model-actions';
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { invalidateForMutation } from '@/lib/query-cache';
import {
  applyFocusReturnOnClose,
  hasOpenModal,
  scheduleSafeFocusReturn,
} from '@/lib/focus-return';
import type { AdminSession } from '@/shell/dashboard-context';
import { Button } from '@/components/ui/button';
import {
  cachedGet,
  createIdempotencyKey,
  defaultApiBase,
  isBuiltinPresetConnection,
  peekCachedGet,
  providerAdapterApiLabels,
  ProviderRequestError,
  request,
  resolveBuiltinBrandSlug,
  resumeVendorKey,
  writeMayHaveCommitted,
  type PresetKeyConnectResponse,
  type ProviderConnection,
  type ProviderConnectionWrite,
  type ProviderPauseImpact,
  type ReplaceKeyResponse,
} from '../api';
import { providerPreset, type ProviderPreset } from '../provider-presets';
import ProviderEditor, { type ProviderConnectionCreate } from './ProviderEditor';
import CredentialRequestLimit from './CredentialRequestLimit';
import CredentialCooldown from './CredentialCooldown';
import ConnectionModelHealth from './ConnectionModelHealth';
import PresetKeyDialog from './PresetKeyDialog';
import PauseKeyDialog from './PauseKeyDialog';
import { ProcurementTermsDialog } from '@/features/provider-business/ProcurementTermsDialog';
import type { ProviderDiscoveryReceipt } from './ProviderDiscoveryDialog';
import ProviderKeyRow from './ProviderKeyRow';
import {
  formatKeyIdentity,
  isKeyVerifying,
  localizeCredentialErrorCode,
  resolveConnectFeedback,
  resolveReplaceFeedback,
  resolveResumeFeedback,
} from './key-display';

export default function ProvidersView({
  token,
  session,
  refreshWorkspace,
  catalogPath: _catalogPath = '/workspaces',
  providerId: explicitProviderId,
  providerSlug,
  providerName,
  providerLogoUrl,
  fixedConnectionId,
  organizationId,
  discoveryReceipts,
  nowMs,
  onOpenDiscoveryResult,
  embedded = false,
}: {
  catalogPath?: string;
  embedded?: boolean;
  fixedConnectionId?: string;
  organizationId?: string;
  discoveryReceipts?: ReadonlyArray<ProviderDiscoveryReceipt>;
  nowMs?: number;
  onOpenDiscoveryResult?: (trigger: HTMLButtonElement | null) => void;
  providerId?: string;
  providerSlug?: string;
  providerName?: string;
  providerLogoUrl?: string;
  token: string;
  session: AdminSession;
  refreshWorkspace: () => Promise<void>;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [search] = useSearchParams();
  const { providerId: routeProviderId, supplierId: routeSupplierId } = useProviderParams();
  const routeScopedId = routeProviderId ?? routeSupplierId;
  const providerId = explicitProviderId ?? routeScopedId ?? search.get('provider') ?? search.get('supplier');
  const resolvedBrand = resolveBuiltinBrandSlug(providerSlug);
  const connectionsPath =
    '/api/v1/admin/providers/connections' + (providerId ? '?supplier=' + encodeURIComponent(providerId) : '');
  const canManage = Boolean(
    session.permissions?.platform_admin ||
      (session.kind === 'installation' && session.permissions?.manage_operators !== false),
  );
  const cachedConnections =
    canManage && token
      ? peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null
      : null;
  const initialConnections =
    cachedConnections && fixedConnectionId
      ? cachedConnections.filter(connection => connection.id === fixedConnectionId)
      : cachedConnections;
  const [connections, setConnections] = useState<ProviderConnection[]>(() => initialConnections ?? []);
  const [loadingConnections, setLoadingConnections] = useState(() =>
    Boolean(canManage && token && !initialConnections),
  );
  const [presets, setPresets] = useState<ProviderPreset[]>(() => {
    const cached = token
      ? peekCachedGet<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets')
      : null;
    return (cached?.data ?? []).map(providerPreset);
  });
  const [busy, setBusy] = useState(false);
  const [resumingId, setResumingId] = useState<string | null>(null);
  const [highlightedConnectionId, setHighlightedConnectionId] = useState<string | null>(null);

  // Dialog states
  const [addingCustom, setAddingCustom] = useState(false);
  const [addingCustomSingleKey, setAddingCustomSingleKey] = useState(false);
  const [connectingPreset, setConnectingPreset] = useState<ProviderPreset | null>(null);
  const [replaceTarget, setReplaceTarget] = useState<{
    connection: ProviderConnection;
    fallbackOrdinal: number;
  } | null>(null);
  const [pauseTarget, setPauseTarget] = useState<{
    connection: ProviderConnection;
    fallbackOrdinal: number;
  } | null>(null);
  const [editEndpointTarget, setEditEndpointTarget] = useState<ProviderConnection | null>(null);
  const [editEndpointBase, setEditEndpointBase] = useState('');
  const [disconnectTarget, setDisconnectTarget] = useState<ProviderConnection | null>(null);
  const [rateLimitTarget, setRateLimitTarget] = useState<ProviderConnection | null>(null);
  const [termsKeyTarget, setTermsKeyTarget] = useState<ProviderConnection | null>(null);
  const [pricingSavedVendorIds, setPricingSavedVendorIds] = useState<Set<string>>(() => new Set());

  // Clear local optimistic verifying state once refreshed server receipts settle.
  useEffect(() => {
    if (pricingSavedVendorIds.size === 0 || !discoveryReceipts) return;
    setPricingSavedVendorIds(prev => {
      let changed = false;
      const next = new Set(prev);
      for (const vid of prev) {
        const receipt = discoveryReceipts.find(r => r.vendor_id === vid);
        if (receipt && (receipt.awaiting_pricing_models ?? 0) === 0 && (receipt.ready_models ?? 0) > 0) {
          next.delete(vid);
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [discoveryReceipts, pricingSavedVendorIds.size]);

  const credentialTrigger = useRef<HTMLButtonElement | null>(null);
  const rateLimitTriggerRef = useRef<HTMLButtonElement | null>(null);
  const rowRefs = useRef(new Map<string, HTMLLIElement>());
  const duplicateHighlightIdRef = useRef<string | null>(null);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const authController = useRef<AbortController | null>(null);
  const authGeneration = useRef(0);
  const busyRef = useRef(false);
  const currentScope = useRef({ token, canManage });
  currentScope.current = { token, canManage };

  const scheduleFocusReturn = useCallback((duplicateId?: string | null) => {
    const targetDupId = duplicateId ?? duplicateHighlightIdRef.current;
    const capturedTrigger = credentialTrigger.current;
    scheduleSafeFocusReturn(
      () => {
        if (targetDupId) {
          const rowNode = rowRefs.current.get(targetDupId);
          if (rowNode?.isConnected) return rowNode;
        }
        if (
          capturedTrigger?.isConnected &&
          credentialTrigger.current === capturedTrigger &&
          !duplicateHighlightIdRef.current
        ) {
          return capturedTrigger;
        }
        return null;
      },
      { scrollIntoView: Boolean(targetDupId) },
    );
  }, []);

  function restoreCredentialFocus(event: Event) {
    const targetDupId = duplicateHighlightIdRef.current;
    const capturedTrigger = credentialTrigger.current;
    applyFocusReturnOnClose(
      event,
      () => {
        if (targetDupId) {
          const rowNode = rowRefs.current.get(targetDupId);
          if (rowNode?.isConnected) return rowNode;
        }
        if (
          capturedTrigger?.isConnected &&
          credentialTrigger.current === capturedTrigger &&
          !duplicateHighlightIdRef.current
        ) {
          return capturedTrigger;
        }
        return null;
      },
      { scrollIntoView: Boolean(targetDupId) },
    );
  }

  const matchedPreset = useMemo(() => {
    if (resolvedBrand) {
      const bySlug = presets.find(p => p.id === resolvedBrand);
      if (bySlug) return bySlug;
    }
    for (const conn of connections) {
      const byIntegration = resolveBuiltinBrandSlug(conn.integration_type);
      if (byIntegration) {
        const found = presets.find(p => p.id === byIntegration);
        if (found) return found;
      }
    }
    return null;
  }, [presets, resolvedBrand, connections]);

  const effectiveProviderName =
    providerName ||
    matchedPreset?.name ||
    connections[0]?.provider?.name ||
    connections[0]?.supplier?.name ||
    providerSlug ||
    uiT('Providers');

  const explainError = useCallback(
    (reason: unknown) => {
      if (reason instanceof ProviderRequestError && reason.status === 401) {
        setError('This installation session is no longer valid. Rechecking permissions…');
        void refreshWorkspace();
        return;
      }
      if (reason instanceof ProviderRequestError && reason.status === 409) {
        setError('This record changed in another session. Refresh the list and try again.');
        return;
      }
      setError(reason instanceof Error ? reason.message : 'The request could not be completed.');
    },
    [refreshWorkspace],
  );

  const reloadConnections = useCallback(
    async (signal?: AbortSignal, force = false) => {
      if (!canManage || !token) return;
      const controller = authController.current;
      const requestSignal = signal ?? controller?.signal;
      const generation = authGeneration.current;
      if (!requestSignal || requestSignal.aborted) return;
      const result = await cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, {
        signal: requestSignal,
        force,
      });
      if (
        requestSignal.aborted ||
        generation !== authGeneration.current ||
        !currentScope.current.canManage ||
        currentScope.current.token !== token
      ) {
        return;
      }
      const visible = fixedConnectionId
        ? result.data.filter(connection => connection.id === fixedConnectionId)
        : result.data;
      setConnections(visible);
      if (visible.length > 0) setAddingCustom(false);
    },
    [canManage, token, connectionsPath, fixedConnectionId],
  );

  useEffect(() => {
    const generation = ++authGeneration.current;
    authController.current?.abort();
    if (!canManage || !token) {
      setLoadingConnections(false);
      setConnections([]);
      setAddingCustom(false);
      setConnectingPreset(null);
      setEditEndpointTarget(null);
      busyRef.current = false;
      setBusy(false);
      return;
    }
    const controller = new AbortController();
    authController.current = controller;
    const cachedAll = peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null;
    const cached =
      cachedAll && fixedConnectionId
        ? cachedAll.filter(connection => connection.id === fixedConnectionId)
        : cachedAll;
    if (cached) {
      setConnections(cached);
      setLoadingConnections(false);
    } else {
      setLoadingConnections(true);
    }
    setError('');
    void cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, {
      signal: controller.signal,
    })
      .then(result => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        const visible = fixedConnectionId
          ? result.data.filter(connection => connection.id === fixedConnectionId)
          : result.data;
        setConnections(visible);
      })
      .catch(reason => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        explainError(reason);
      })
      .finally(() => {
        if (!controller.signal.aborted && generation === authGeneration.current) {
          setLoadingConnections(false);
        }
      });
    return () => {
      controller.abort();
      if (authController.current === controller) authController.current = null;
      authGeneration.current += 1;
      busyRef.current = false;
      setBusy(false);
    };
  }, [canManage, token, explainError, connectionsPath, fixedConnectionId]);

  useEffect(() => {
    if (!canManage || !token) return;
    const controller = new AbortController();
    void cachedGet<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets', {
      signal: controller.signal,
    })
      .then(res => {
        if (!controller.signal.aborted) {
          setPresets((res.data ?? []).map(providerPreset));
        }
      })
      .catch(() => { /* Preset prefetch is optional ergonomics; falls back cleanly if unavailable. */ });
    return () => controller.abort();
  }, [canManage, token]);

  // Quiet background poll ONLY while a key is actively verifying or checking purchase pricing.
  const hasVerifying = useMemo(() => connections.some(isKeyVerifying), [connections]);
  const hasCheckingPricing = useMemo(
    () =>
      connections.some(connection => {
        if (!connection.enabled || connection.last_used_at || connection.cooling_down) return false;
        if (pricingSavedVendorIds.has(connection.id)) return false;
        const receipt = discoveryReceipts?.find(r => r.vendor_id === connection.id);
        if ((receipt?.awaiting_pricing_models ?? 0) > 0) return false;
        if ((receipt?.ready_models ?? 0) > 0) return false;
        return Boolean(
          connection.active_job?.operation === 'connect' &&
            connection.active_job?.status === 'succeeded' &&
            (connection.active_job?.ready_count ?? 0) === 0,
        );
      }),
    [connections, discoveryReceipts, pricingSavedVendorIds],
  );
  useEffect(() => {
    if ((!hasVerifying && !hasCheckingPricing) || !token || !canManage) return;
    const timer = window.setInterval(() => {
      void reloadConnections(undefined, true).catch(() => { /* Background verification poll retries on next cycle. */ });
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
    }, 3500);
    return () => window.clearInterval(timer);
  }, [hasVerifying, hasCheckingPricing, token, canManage, reloadConnections]);

  // Scroll to and focus the matching row on duplicate detection.
  useEffect(() => {
    duplicateHighlightIdRef.current = highlightedConnectionId;
    if (!highlightedConnectionId || connections.length === 0) return;
    if (hasOpenModal()) return;
    return scheduleSafeFocusReturn(
      () => rowRefs.current.get(highlightedConnectionId) ?? null,
      { scrollIntoView: true },
    );
  }, [highlightedConnectionId, connections.length]);

  const notifyProviderUpdated = useCallback(() => {
    invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
    invalidateForMutation(token, '/api/v1/admin/providers/connections', 'POST');
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    window.dispatchEvent(new Event('niu:provider-connections-updated'));
  }, [token]);

  const mutate = useCallback(
    async (action: (signal: AbortSignal, generation: number) => Promise<void>) => {
      const controller = authController.current;
      if (!canManage || !controller || controller.signal.aborted) return;
      if (busyRef.current) throw new Error('Another change is already in progress.');
      busyRef.current = true;
      setBusy(true);
      setError('');
      setNotice('');
      const generation = authGeneration.current;
      try {
        await action(controller.signal, generation);
      } catch (reason) {
        if (!controller.signal.aborted && generation === authGeneration.current) explainError(reason);
        throw reason;
      } finally {
        if (!controller.signal.aborted && generation === authGeneration.current) {
          busyRef.current = false;
          setBusy(false);
        }
      }
    },
    [canManage, explainError],
  );

  function openAddKey(trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setNotice('');
    if (matchedPreset) {
      setConnectingPreset(matchedPreset);
    } else if (providerId && connections.length > 0 && connections[0]?.api_base) {
      // Z1 .84 / .85 (227–230): Known saved custom endpoint — single-field API key dialog!
      setAddingCustomSingleKey(true);
    } else {
      setAddingCustom(true);
    }
  }

  function handleConnectComplete(preset: ProviderPreset, result: PresetKeyConnectResponse) {
    const feedback = resolveConnectFeedback(preset.name, result, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) credentialTrigger.current = null;
    setConnectingPreset(null);
    setNotice(feedback.banner ?? '');
    setError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    notifyProviderUpdated();
    void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handleCustomAddComplete(result: PresetKeyConnectResponse) {
    const feedback = resolveConnectFeedback(effectiveProviderName, result, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) credentialTrigger.current = null;
    setAddingCustomSingleKey(false);
    setNotice(feedback.banner ?? '');
    setError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    notifyProviderUpdated();
    void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handleReplaceComplete(wasPaused: boolean, result: ReplaceKeyResponse) {
    const feedback = resolveReplaceFeedback(effectiveProviderName, result, wasPaused, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) credentialTrigger.current = null;
    setReplaceTarget(null);
    setNotice(feedback.banner ?? '');
    setError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    notifyProviderUpdated();
    void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handlePaused(
    connection: ProviderConnection,
    fallbackOrdinal: number,
    _impact: ProviderPauseImpact,
  ) {
    duplicateHighlightIdRef.current = null;
    setPauseTarget(null);
    setError('');
    setHighlightedConnectionId(null);
    const label = formatKeyIdentity(connection, locale, fallbackOrdinal);
    setNotice(uiF('Paused {0}.', [label]));
    notifyProviderUpdated();
    void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(null);
  }

  async function handleResume(connection: ProviderConnection, fallbackOrdinal: number) {
    if (resumingId) return;
    setResumingId(connection.id);
    setError('');
    setNotice('');
    setHighlightedConnectionId(null);
    const label = formatKeyIdentity(connection, locale, fallbackOrdinal);
    try {
      const result = await resumeVendorKey(token, connection.id, connection.revision, {
        idempotencyKey: createIdempotencyKey('key-resume'),
      });
      const feedback = resolveResumeFeedback(label, result, locale);
      setNotice(feedback.banner ?? '');
      setError(feedback.error ?? '');
      notifyProviderUpdated();
      void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    } catch (reason) {
      if (reason instanceof ProviderRequestError && reason.status === 422) {
        const localized = localizeCredentialErrorCode(reason.errorType, locale, {
          operation: 'resume',
          paused: true,
        });
        setError(localized ?? uiT(reason.message));
        void reloadConnections(undefined, true).catch(() => { /* List refresh surfaces errors on manual reload. */ });
      } else {
        setError(
          reason instanceof Error ? uiT(reason.message) : uiT('The request could not be completed.'),
        );
      }
    } finally {
      setResumingId(null);
    }
  }

  async function createCustomConnection(input: ProviderConnectionCreate) {
    await mutate(async (signal, generation) => {
      let result: { data: ProviderConnection };
      try {
        result = await request<{ data: ProviderConnection }>(
          token,
          '/api/v1/admin/providers/connections',
          'POST',
          input,
          signal,
        );
        if (!result?.data?.id || typeof result.data.id !== 'string') {
          throw new Error('Invalid creation response.');
        }
      } catch (reason) {
        if (signal.aborted || generation !== authGeneration.current) throw reason;
        if (!writeMayHaveCommitted(reason)) throw reason;
        setAddingCustom(false);
        throw new Error(
          'API key creation could not be confirmed. Refresh the Provider list before creating another key; the previous request may have saved it.',
        );
      }
      if (
        signal.aborted ||
        generation !== authGeneration.current ||
        !currentScope.current.canManage ||
        currentScope.current.token !== token
      ) {
        return;
      }
      setAddingCustom(false);
      notifyProviderUpdated();
      try {
        await reloadConnections(signal, true);
      } catch {
        throw new Error(
          'API key saved, but the Provider list could not be refreshed. Refresh the list to view it.',
        );
      }
      if (signal.aborted || generation !== authGeneration.current) return;
      setNotice(uiT('API key saved and enabled.'));
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    });
  }

  async function submitEditEndpoint(event: FormEvent) {
    event.preventDefault();
    if (!editEndpointTarget || !editEndpointBase.trim()) return;
    const payload: ProviderConnectionWrite = {
      name: editEndpointTarget.name,
      api_base: editEndpointBase.trim(),
      enabled: editEndpointTarget.enabled,
      expected_revision: editEndpointTarget.revision,
    };
    await mutate(async (signal, generation) => {
      const result = await request<{ data: ProviderConnection }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(editEndpointTarget.id)}`,
        'PUT',
        payload,
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current || currentScope.current.token !== token) {
        return;
      }
      setConnections(previous =>
        previous.map(connection =>
          connection.id === result.data.id
            ? { ...result.data, provider: connection.provider ?? connection.supplier, supplier: connection.supplier }
            : connection,
        ),
      );
      setEditEndpointTarget(null);
      setEditEndpointBase('');
      notifyProviderUpdated();
      setNotice(uiT('Endpoint updated.'));
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    }).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function retireConnection() {
    if (!disconnectTarget) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await request(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(disconnectTarget.id)}/retire`,
        'POST',
        {},
      );
      setDisconnectTarget(null);
      notifyProviderUpdated();
      await reloadConnections(undefined, true);
      setNotice(uiT('API key disconnected and credential erased.'));
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    } catch (reason) {
      explainError(reason);
    } finally {
      setBusy(false);
    }
  }

  async function refreshConnections() {
    setError('');
    const generation = authGeneration.current;
    const signal = authController.current?.signal;
    setLoadingConnections(true);
    try {
      await reloadConnections(undefined, true);
    } catch (reason) {
      if (!signal?.aborted && generation === authGeneration.current) explainError(reason);
    } finally {
      if (!signal?.aborted && generation === authGeneration.current) setLoadingConnections(false);
    }
  }

  if (!canManage) {
    return (
      <>
        <PageHeader title={uiT('Providers')} />
        <section className="panel vendor-access-denied" role="status">
          <span className="vendor-access-mark">
            <ShieldAlert size={18} />
          </span>
          <div>
            <h2>{uiT('Platform administrator access required')}</h2>
            <p>
              {uiT(
                'Your account does not have permission to manage Providers. Contact a platform administrator if you need access.',
              )}
            </p>
          </div>
        </section>
      </>
    );
  }

  const disconnectRemaining = disconnectTarget
    ? pooledConnectionsFor(disconnectTarget, connections).filter(
        candidate => candidate.id !== disconnectTarget.id && candidate.enabled && candidate.has_credential,
      ).length
    : 0;
  const editEndpointUnchanged = Boolean(
    editEndpointTarget && editEndpointBase.trim() === editEndpointTarget.api_base,
  );

  return (
    <section className="empty-region min-w-0 space-y-4">
      {embedded ? (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-[15px] font-semibold">{uiT('API keys')}</h2>
          {!fixedConnectionId && canManage && connections.length > 0 && (
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              aria-label={uiT('Refresh API keys')}
              title={uiT('Refresh API keys')}
              disabled={busy || loadingConnections}
              onClick={() => void refreshConnections()}
            >
              <IconRefresh
                size={15}
                className={loadingConnections ? 'animate-spin' : undefined}
                aria-hidden="true"
              />
            </Button>
          )}
        </div>
      ) : (
        <PageHeader
          title={uiT('API keys')}
          action={
            !fixedConnectionId &&
            canManage && (
              <div className="flex items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busy || loadingConnections}
                  onClick={() => void refreshConnections()}
                >
                  <IconRefresh size={15} aria-hidden="true" />
                  <span>{uiT('Refresh')}</span>
                </Button>
                <Button
                  type="button"
                  size="sm"
                  onClick={event => openAddKey(event.currentTarget)}
                >
                  <IconPlus size={15} aria-hidden="true" />
                  <span>{providerId ? uiT('Add key') : uiT('Add provider')}</span>
                </Button>
              </div>
            )
          }
        />
      )}

      {notice && (
        <div role="status" className="flex items-center gap-2 text-sm text-foreground">
          <span
            className="flex size-5 shrink-0 items-center justify-center rounded-full border border-emerald-600/40 text-emerald-700 dark:border-emerald-400/40 dark:text-emerald-400"
            aria-hidden="true"
          >
            <IconCheck size={13} />
          </span>
          <span className="min-w-0 break-words">{uiT(notice)}</span>
        </div>
      )}

      {error && !addingCustom && !editEndpointTarget && !connectingPreset && !replaceTarget && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{uiT(error)}</span>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy || loadingConnections}
              onClick={() => void refreshConnections()}
            >
              {uiT('Refresh API keys')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loadingConnections ? (
        <section className="rounded-xl border border-border bg-card p-5">
          <FormSectionSkeleton fields={3} label={uiT('Loading API keys…')} />
        </section>
      ) : connections.length === 0 ? (
        fixedConnectionId ? (
          <Alert variant="destructive">
            <AlertDescription>
              {uiT(
                'This connection is unavailable. Return to incidents and refresh before taking action.',
              )}
            </AlertDescription>
          </Alert>
        ) : (
          <Empty className="min-h-40">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <Router size={18} aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>{uiT('API key not configured')}</EmptyTitle>
              <EmptyDescription>
                {uiT('Paste an API key to verify and connect this Provider.')}
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button type="button" onClick={event => openAddKey(event.currentTarget)}>
                {uiT('Add key')}
              </Button>
            </EmptyContent>
          </Empty>
        )
      ) : (
        <div className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
          <ul
            className="divide-y divide-border"
            aria-label={uiT('Provider API keys')}
          >
            {connections.map((connection, idx) => {
              const isPresetConn = isBuiltinPresetConnection(
                connection,
                matchedPreset?.id ?? resolvedBrand ?? providerSlug,
              );
              const receipt =
                discoveryReceipts?.find(r => r.vendor_id === connection.id) ?? null;
              const isWaitingOfficialRef = Boolean(
                connection.enabled &&
                  (receipt?.awaiting_official_reference_models ?? 0) > 0 &&
                  (receipt?.awaiting_pricing_models ?? 0) === 0,
              );
              const isAwaiting = Boolean(
                connection.enabled &&
                  !isWaitingOfficialRef &&
                  !pricingSavedVendorIds.has(connection.id) &&
                  (receipt?.awaiting_pricing_models ?? 0) > 0,
              );
              const isChecking = Boolean(
                connection.enabled &&
                  !connection.last_used_at &&
                  !connection.cooling_down &&
                  !pricingSavedVendorIds.has(connection.id) &&
                  !isAwaiting &&
                  !isWaitingOfficialRef &&
                  (receipt?.ready_models ?? 0) === 0 &&
                  (!receipt || receipt.status === 'succeeded_nonempty' || receipt.status === 'unknown') &&
                  connection.active_job?.operation === 'connect' &&
                  connection.active_job?.status === 'succeeded' &&
                  (connection.active_job?.ready_count ?? 0) === 0,
              );
              return (
                <ProviderKeyRow
                  key={connection.id}
                  token={token}
                  providerId={providerId ?? undefined}
                  connection={connection}
                  siblings={connections}
                  providerName={effectiveProviderName}
                  providerSlug={matchedPreset?.id ?? resolvedBrand ?? providerSlug}
                  fallbackOrdinal={idx + 1}
                  highlighted={highlightedConnectionId === connection.id}
                  busy={busy || resumingId === connection.id}
                  pricingSavedVerifying={pricingSavedVendorIds.has(connection.id)}
                  awaitingPricing={isAwaiting}
                  awaitingOfficialReference={isWaitingOfficialRef}
                  checkingPricing={isChecking}
                  discoveryReceipt={receipt}
                  nowMs={nowMs}
                  onOpenDiscoveryResult={onOpenDiscoveryResult}
                  onAddPurchasePrice={
                    providerId
                      ? (target, trigger) => {
                          credentialTrigger.current = trigger;
                          setError('');
                          setTermsKeyTarget(target);
                        }
                      : undefined
                  }
                  rowRef={node => {
                    if (node) rowRefs.current.set(connection.id, node);
                    else rowRefs.current.delete(connection.id);
                  }}
                  onReplace={(target, trigger) => {
                    credentialTrigger.current = trigger;
                    setError('');
                    setReplaceTarget({ connection: target, fallbackOrdinal: idx + 1 });
                  }}
                  onPause={(target, trigger) => {
                    credentialTrigger.current = trigger;
                    setError('');
                    setPauseTarget({ connection: target, fallbackOrdinal: idx + 1 });
                  }}
                  onResume={target => void handleResume(target, idx + 1)}
                  onLimitsAndHealth={(target, trigger) => {
                    rateLimitTriggerRef.current = trigger;
                    setRateLimitTarget(target);
                  }}
                  onEditEndpoint={
                    !isPresetConn
                      ? (target, trigger) => {
                          credentialTrigger.current = trigger;
                          setError('');
                          setEditEndpointTarget(target);
                          setEditEndpointBase(target.api_base);
                        }
                      : undefined
                  }
                  onDisconnect={
                    !isPresetConn
                      ? (target, trigger) => {
                          credentialTrigger.current = trigger;
                          setError('');
                          setDisconnectTarget(target);
                        }
                      : undefined
                  }
                />
              );
            })}
          </ul>
          {!fixedConnectionId && canManage && (
            <Button
              type="button"
              variant="ghost"
              className="h-auto w-full justify-start rounded-none px-4 py-3 text-sm font-medium text-foreground hover:bg-muted/50"
              onClick={event => openAddKey(event.currentTarget)}
            >
              <IconPlus size={15} aria-hidden="true" />
              <span>{uiT('Add key')}</span>
            </Button>
          )}
        </div>
      )}

      {/* Built-in Preset Connect Dialog (key-only) */}
      {connectingPreset && (
        <PresetKeyDialog
          key={`detail-connect:${connectingPreset.id}:${providerId ?? 'new'}`}
          mode="connect"
          preset={connectingPreset}
          providerId={providerId ?? undefined}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setConnectingPreset(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={restoreCredentialFocus}
          onComplete={result => handleConnectComplete(connectingPreset, result)}
        />
      )}

      {/* Known Custom Endpoint Add Key Dialog (key-only, Z1 .84/.85 227–230) */}
      {addingCustomSingleKey && providerId && connections[0]?.api_base && (
        <PresetKeyDialog
          key={`detail-add-custom:${providerId}:${connections[0].api_base}`}
          mode="add-custom"
          providerId={providerId}
          providerName={effectiveProviderName}
          apiBase={connections[0].api_base}
          logoUrl={providerLogoUrl}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setAddingCustomSingleKey(false);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={restoreCredentialFocus}
          onComplete={handleCustomAddComplete}
        />
      )}

      {/* Per-key locked Purchase Terms Dialog (Z1 231 / AC1 246 / AB1) */}
      {termsKeyTarget && providerId && (
        <ProcurementTermsDialog
          open
          token={token}
          providerId={providerId}
          providerName={effectiveProviderName}
          targetVendorId={termsKeyTarget.id}
          targetKeyOrdinal={termsKeyTarget.key_ordinal ?? null}
          targetKeyHint={termsKeyTarget.credential_hint ?? null}
          targetKeyCreatedAt={termsKeyTarget.created_at ?? null}
          targetCredentialVersion={termsKeyTarget.credential_effective_revision ?? null}
          onClose={() => {
            setTermsKeyTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={restoreCredentialFocus}
          onSaved={outcome => {
            if (outcome.savedAsDraft) {
              setNotice(
                uiT(
                  'Draft saved. Your current agreement remains unchanged.',
                  '草稿已保存，现行约定保持不变。',
                ),
              );
              return;
            }
            // AG1 261: Immediately clear "Purchase price needed" and button on this key row
            // on the same commit frame without waiting for reload!
            const savedVendorId = outcome.targetVendorId ?? termsKeyTarget.id;
            setPricingSavedVendorIds(prev => {
              const next = new Set(prev);
              next.add(savedVendorId);
              return next;
            });
            setNotice(
              outcome.authorizedWaiver
                ? uiT(
                    'Agreement and authorization saved. Covered models are being verified automatically in the background.',
                    '采购价与授权已保存，覆盖模型正在后台自动核验并发布。',
                  )
                : uiT(
                    'Purchase price saved, waiting for model verification.',
                    '采购价已保存，等待模型验证。',
                  ),
            );
            notifyProviderUpdated();
            void reloadConnections(undefined, true).catch(() => { /* ignore */ });
          }}
        />
      )}

      {/* Safe Replace Key Dialog (verifies before swapping, never leaks official links to custom endpoints) */}
      {replaceTarget && (
        <PresetKeyDialog
          key={`detail-replace:${replaceTarget.connection.id}:${replaceTarget.connection.revision}`}
          mode="replace"
          providerName={effectiveProviderName}
          preset={
            matchedPreset && isBuiltinPresetConnection(replaceTarget.connection, matchedPreset.id)
              ? matchedPreset
              : null
          }
          logoUrl={providerLogoUrl}
          connection={replaceTarget.connection}
          siblings={connections}
          fallbackOrdinal={replaceTarget.fallbackOrdinal}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setReplaceTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={restoreCredentialFocus}
          onComplete={result =>
            handleReplaceComplete(!replaceTarget.connection.enabled, result)
          }
        />
      )}

      {/* Live Pause Impact Dialog */}
      {pauseTarget && (
        <PauseKeyDialog
          key={`detail-pause:${pauseTarget.connection.id}:${pauseTarget.connection.revision}`}
          token={token}
          connection={pauseTarget.connection}
          siblings={connections}
          providerName={effectiveProviderName}
          fallbackOrdinal={pauseTarget.fallbackOrdinal}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setPauseTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={restoreCredentialFocus}
          onPaused={(_updated, impact) =>
            handlePaused(pauseTarget.connection, pauseTarget.fallbackOrdinal, impact)
          }
        />
      )}

      {/* Rate limit, cooldown & model health modal */}
      <Dialog open={Boolean(rateLimitTarget)} onOpenChange={open => { if (!open) setRateLimitTarget(null); }}>
        <DialogContent
          className="sm:max-w-xl"
          onCloseAutoFocus={event => {
            if (rateLimitTriggerRef.current?.isConnected) {
              event.preventDefault();
              rateLimitTriggerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Rate limit, cooldown & model health')}</DialogTitle>
            <DialogDescription>
              {rateLimitTarget
                ? formatKeyIdentity(
                    rateLimitTarget,
                    locale,
                    rateLimitTarget.key_ordinal ?? 1,
                  )
                : ''}
            </DialogDescription>
          </DialogHeader>
          {rateLimitTarget && (
            <div className="space-y-3">
              <CredentialRequestLimit
                withinDialog
                key={`${token}:${rateLimitTarget.id}`}
                token={token}
                vendorId={rateLimitTarget.id}
              />
              <CredentialCooldown
                key={`${token}:${rateLimitTarget.id}:cooldown`}
                token={token}
                vendorId={rateLimitTarget.id}
                onChanged={() => void reloadConnections(undefined, true)}
              />
              <ConnectionModelHealth
                key={`${token}:${rateLimitTarget.id}:health`}
                token={token}
                vendorId={rateLimitTarget.id}
                onChanged={() => {
                  void reloadConnections(undefined, true);
                  void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
                }}
              />
            </div>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setRateLimitTarget(null)}>
              {uiT('Close')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Edit endpoint modal (ONLY for custom non-preset endpoints) */}
      <Dialog
        open={Boolean(editEndpointTarget)}
        onOpenChange={open => {
          if (!open && !busy) {
            setEditEndpointTarget(null);
            setEditEndpointBase('');
            setError('');
          }
        }}
      >
        <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
          {editEndpointTarget && (
            <>
              <DialogHeader>
                <DialogTitle>{uiT('Edit endpoint')}</DialogTitle>
                <DialogDescription>
                  {editEndpointTarget.name} · {uiT(providerAdapterApiLabels[editEndpointTarget.adapter])}
                </DialogDescription>
              </DialogHeader>
              <form onSubmit={event => void submitEditEndpoint(event)} className="space-y-4">
                <div className="space-y-2">
                  <Label htmlFor="edit-endpoint-base">{uiT('API base URL')}</Label>
                  <Input
                    id="edit-endpoint-base"
                    type="url"
                    inputMode="url"
                    autoFocus
                    maxLength={2048}
                    autoComplete="url"
                    required
                    value={editEndpointBase}
                    onChange={event => setEditEndpointBase(event.target.value)}
                    placeholder={defaultApiBase(editEndpointTarget.adapter)}
                    disabled={busy}
                  />
                  <p className="text-xs text-muted-foreground">
                    {uiT(
                      'Changing the API base URL invalidates active commercial offers and requires re-authorization.',
                    )}
                  </p>
                </div>
                {error && (
                  <p className="text-sm text-destructive" role="alert">
                    {uiT(error)}
                  </p>
                )}
                <DialogFooter>
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={() => {
                      setEditEndpointTarget(null);
                      setEditEndpointBase('');
                      setError('');
                    }}
                  >
                    {uiT('Cancel')}
                  </Button>
                  <Button
                    type="submit"
                    disabled={busy || !editEndpointBase.trim() || editEndpointUnchanged}
                  >
                    {busy ? uiT('Saving…') : uiT('Save changes')}
                  </Button>
                </DialogFooter>
              </form>
            </>
          )}
        </DialogContent>
      </Dialog>

      {/* Add key for custom non-preset endpoints */}
      <Dialog open={addingCustom} onOpenChange={open => { if (!open && !busy) setAddingCustom(false); }}>
        <DialogContent
          className={providerId ? 'sm:max-w-md' : 'sm:max-w-2xl'}
          onCloseAutoFocus={restoreCredentialFocus}
        >
          <DialogHeader>
            <DialogTitle>{providerId ? uiT('Add Provider API key') : uiT('Add provider')}</DialogTitle>
            <DialogDescription>
              {uiT('Enter endpoint and credential details for this custom provider.')}
            </DialogDescription>
          </DialogHeader>
          {error && (
            <p className="text-sm text-destructive" role="alert">
              {uiT(error)}
            </p>
          )}
          {addingCustom ? (
            <ProviderEditor
              key="new-vendor"
              token={token}
              initialProviderId={providerId ?? undefined}
              providerSlug={providerSlug}
              connection={null}
              existingConnections={connections}
              operatingMode={session.operating_mode}
              organizationId={organizationId}
              disabled={busy}
              onCreate={createCustomConnection}
              onSave={async () => {}}
            />
          ) : null}
        </DialogContent>
      </Dialog>

      {/* Disconnect & erase confirmation modal (custom non-preset endpoints) */}
      <Dialog
        open={Boolean(disconnectTarget)}
        onOpenChange={open => {
          if (!open && !busy) setDisconnectTarget(null);
        }}
      >
        <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
          <DialogHeader>
            <DialogTitle>{uiT('Disconnect this Provider connection?')}</DialogTitle>
            <DialogDescription>
              {disconnectRemaining > 0
                ? uiF(
                    "Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically. This key's stored credential will be erased while requests, billing, incidents, and audit history are retained.",
                    [disconnectRemaining],
                  )
                : uiT(
                    'New requests stop immediately, all model bindings are disabled and the stored credential is erased. In-flight requests may finish. Requests, billing, incidents and audit history are retained.',
                  )}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => setDisconnectTarget(null)}
            >
              {uiT('Cancel')}
            </Button>
            <Button
              type="button"
              variant="destructive"
              disabled={busy}
              onClick={() => void retireConnection()}
            >
              {busy ? uiT('Disconnecting…') : uiT('Disconnect')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
