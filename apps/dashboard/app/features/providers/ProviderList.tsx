import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { providerPathSegment } from '@/shell/provider-route';
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation } from 'react-router';
import { useDashboardContext } from '@/shell/dashboard-context';
import { type ProviderSetup } from './provider-setup';
import ProviderMark from './components/ProviderMark';
import { identifyProvider } from '@/lib/providers';
import {
  compactSearchText,
  extractKeySuffix,
  looksLikePastedSecret,
  matchesProviderOrModelQuery,
  matchProviderKeyQuery,
  parseKeyOrdinalQuery,
  presetFamilyHint,
  providerPreset,
  type ProviderPreset,
} from './provider-presets';
import PresetKeyDialog from './components/PresetKeyDialog';
import PauseKeyDialog from './components/PauseKeyDialog';
import CustomEndpointDialog from './components/CustomEndpointDialog';
import LatestBillingEventDialog, {
  type SettledBillingEventSummary,
} from './components/LatestBillingEventDialog';
import {
  ProcurementTermsDialog,
  StandaloneSellingAuthorizationDialog,
} from '@/features/provider-business/ProcurementTermsDialog';
import ProviderDiscoveryDialog, {
  resolveProviderDiscoveryPresentation,
  type ProviderDiscoverySummary,
} from './components/ProviderDiscoveryDialog';
import { useScheduledDueRefresh } from './useScheduledDueRefresh';
import {
  applyFocusReturnOnClose,
  cancelPendingFocusReturn,
  hasOpenModal,
  scheduleSafeFocusReturn,
} from '@/lib/focus-return';
import ProviderKeyRow from './components/ProviderKeyRow';
import {
  formatKeyIdentity,
  formatShortClock,
  isKeyVerifying,
  localizeCredentialErrorCode,
  resolveConnectFeedback,
  resolveReplaceFeedback,
  resolveResumeFeedback,
} from './components/key-display';
import PageHeader from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import {
  IconCheck,
  IconChevronDown,
  IconDots as MoreHorizontal,
  IconKey,
  IconPlus as Plus,
  IconSearch,
  IconX,
} from '@tabler/icons-react';
import { TableSkeleton } from '@/components/PageSkeletons';
import { fetchQuery, invalidateForMutation, peekQuery } from '@/lib/query-cache';
import { prefetchRouteIntent } from '@/shell/prefetch';
import {
  createIdempotencyKey,
  isBuiltinPresetConnection,
  prefetchGet,
  ProviderRequestError,
  request,
  resolveBuiltinBrandSlug,
  resumeVendorKey,
  type CustomEndpointConnectResponse,
  type PresetKeyConnectResponse,
  type ProviderConnection,
  type ProviderCredentialJobSummary,
  type ProviderPauseImpact,
  type ReplaceKeyResponse,
} from './api';

type ProviderSummary = ProviderSetup & {
  id: string;
  slug?: string;
  name: string;
  logo_url?: string;
  integration_type?: string;
  ready_models?: number;
  recovering_models?: number;
  discovery?: ProviderDiscoverySummary | null;
  latest_settled_billing_event?: SettledBillingEventSummary | null;
  procurement_terms?: {
    has_active_terms?: boolean;
    awaiting_pricing_models?: number;
    authorized_workspace_name?: string | null;
  } | null;
  known_model_names?: string[];
  keys?: ProviderConnection[];
  api_keys?: number;
  models?: number;
  members?: number;
};

type ProvidersPayload = {
  data: ProviderSummary[];
  pending_connect_jobs?: ProviderCredentialJobSummary[];
};

const PROVIDERS_PATH = '/api/v1/admin/providers';

function matchPresetForProvider(
  provider: ProviderSummary,
  presets: ReadonlyArray<ProviderPreset>,
): ProviderPreset | null {
  const byIntegration = resolveBuiltinBrandSlug(provider.integration_type);
  if (byIntegration) {
    const found = presets.find(p => p.id === byIntegration);
    if (found) return found;
  }
  const bySlug = resolveBuiltinBrandSlug(provider.slug);
  if (bySlug) {
    const found = presets.find(p => p.id === bySlug);
    if (found) return found;
  }
  const byBrand = identifyProvider(provider.name)?.id;
  if (byBrand) {
    const found = presets.find(p => p.id === byBrand);
    if (found) return found;
  }
  return (
    presets.find(item => item.name.toLowerCase() === provider.name.toLowerCase()) ?? null
  );
}

function canonicalEndpointKey(raw: string): string | null {
  try {
    const parsed = new URL(raw.trim());
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    const scheme = parsed.protocol.slice(0, -1).toLowerCase();
    const host = parsed.hostname.toLowerCase();
    const port =
      parsed.port &&
      !((scheme === 'http' && parsed.port === '80') || (scheme === 'https' && parsed.port === '443'))
        ? `:${parsed.port}`
        : '';
    const path = parsed.pathname.replace(/\/+$/, '');
    return `${scheme}://${host}${port}${path}`;
  } catch {
    return null;
  }
}

function keyNeedsImmediateAttention(
  conn: ProviderConnection,
  receipt: { status?: string | null } | null | undefined,
  awaitingPricing: boolean,
  pricingSavedVerifying: boolean,
  highlightedId: string | null,
): boolean {
  if (highlightedId && conn.id === highlightedId) return true;
  if (!conn.enabled) return true;
  if (isKeyVerifying(conn)) return true;
  if (conn.cooling_down || conn.revalidation_checking || conn.requires_recovery_evidence) return true;
  if ((conn.active_incident_count ?? 0) > 0) return true;
  if (conn.verification_status === 'failed' || conn.verification_status === 'transient_error') {
    return true;
  }
  if (conn.last_verification_error_code || conn.pending_error_code || conn.pending_operation) {
    return true;
  }
  if (awaitingPricing || pricingSavedVerifying) return true;
  if (
    receipt?.status === 'credential_rejected' ||
    receipt?.status === 'timeout' ||
    receipt?.status === 'rate_limited' ||
    receipt?.status === 'region_restricted'
  ) {
    return true;
  }
  return false;
}

export default function ProviderList() {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const location = useLocation();
  const { token, refreshWorkspace } = useDashboardContext();
  const scope = token || 'public';
  const initialPayload = token ? peekQuery<ProvidersPayload>(scope, PROVIDERS_PATH) ?? null : null;
  const [providers, setProviders] = useState<ProviderSummary[] | null>(initialPayload?.data ?? null);
  const [pendingConnectJobs, setPendingConnectJobs] = useState<ProviderCredentialJobSummary[]>(
    initialPayload?.pending_connect_jobs ?? [],
  );
  const [loading, setLoading] = useState(() => Boolean(token && !initialPayload));
  const [error, setError] = useState('');
  const [banner, setBanner] = useState('');
  const [actionError, setActionError] = useState('');
  const [query, setQuery] = useState('');
  const [secretInputRejected, setSecretInputRejected] = useState(false);
  const [expandedProviderIds, setExpandedProviderIds] = useState<Set<string>>(() => new Set());
  const [highlightedConnectionId, setHighlightedConnectionId] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  const expandProvider = useCallback((providerId: string | null | undefined) => {
    if (!providerId) return;
    setExpandedProviderIds(prev => {
      if (prev.has(providerId)) return prev;
      const next = new Set(prev);
      next.add(providerId);
      return next;
    });
  }, []);

  const toggleProviderExpanded = useCallback((providerId: string) => {
    setExpandedProviderIds(prev => {
      const next = new Set(prev);
      if (next.has(providerId)) next.delete(providerId);
      else next.add(providerId);
      return next;
    });
  }, []);
  const [revision, setRevision] = useState(0);
  const lastRevision = useRef(0);
  const [providerPresets, setProviderPresets] = useState<ProviderPreset[]>([]);
  const [presetError, setPresetError] = useState('');
  const [presetsLoading, setPresetsLoading] = useState(true);

  // Dialog states
  const [connectTarget, setConnectTarget] = useState<{
    preset: ProviderPreset;
    providerId?: string;
  } | null>(null);
  const [addCustomTarget, setAddCustomTarget] = useState<{
    providerId: string;
    providerName: string;
    apiBase: string;
    logoUrl?: string;
  } | null>(null);
  const [replaceTarget, setReplaceTarget] = useState<{
    provider: ProviderSummary;
    preset: ProviderPreset | null;
    connection: ProviderConnection;
    fallbackOrdinal: number;
  } | null>(null);
  const [pauseTarget, setPauseTarget] = useState<{
    provider: ProviderSummary;
    connection: ProviderConnection;
    fallbackOrdinal: number;
  } | null>(null);
  const [resumingId, setResumingId] = useState<string | null>(null);
  const [discoveryTargetId, setDiscoveryTargetId] = useState<string | null>(null);
  const [termsTarget, setTermsTarget] = useState<{
    id: string;
    name: string;
    targetVendorId?: string;
    targetKeyOrdinal?: number | null;
    targetKeyHint?: string | null;
    targetKeyCreatedAt?: string | null;
    targetCredentialVersion?: number | null;
  } | null>(null);
  const [proposalTarget, setProposalTarget] = useState<{ id: string; name: string } | null>(null);
  const [pricingSavedVendorIds, setPricingSavedVendorIds] = useState<Set<string>>(() => new Set());
  const [pricingSavedProviderIds, setPricingSavedProviderIds] = useState<Set<string>>(() => new Set());

  // Clear local optimistic verifying state once refreshed provider receipts settle.
  useEffect(() => {
    if ((pricingSavedVendorIds.size === 0 && pricingSavedProviderIds.size === 0) || !providers) {
      return;
    }
    if (pricingSavedVendorIds.size > 0) {
      setPricingSavedVendorIds(prev => {
        let changed = false;
        const next = new Set(prev);
        for (const vid of prev) {
          const receipt = providers
            .flatMap(p => p.discovery?.receipts ?? [])
            .find(r => r.vendor_id === vid);
          if (receipt && (receipt.awaiting_pricing_models ?? 0) === 0 && (receipt.ready_models ?? 0) > 0) {
            next.delete(vid);
            changed = true;
          }
        }
        return changed ? next : prev;
      });
    }
    if (pricingSavedProviderIds.size > 0) {
      setPricingSavedProviderIds(prev => {
        let changed = false;
        const next = new Set(prev);
        for (const pid of prev) {
          const p = providers.find(item => item.id === pid);
          if (p && (p.discovery?.awaiting_pricing_models ?? 0) === 0 && (p.discovery?.ready_models ?? 0) > 0) {
            next.delete(pid);
            changed = true;
          }
        }
        return changed ? next : prev;
      });
    }
  }, [providers, pricingSavedProviderIds.size, pricingSavedVendorIds.size]);

  const [billingEventTarget, setBillingEventTarget] = useState<{
    providerName: string;
    event: SettledBillingEventSummary;
  } | null>(null);

  // Single-step custom endpoint dialog (N1 146–147 / .60) + delete dialog
  const [customEndpointOpen, setCustomEndpointOpen] = useState(false);
  const [customEndpointInitialUrl, setCustomEndpointInitialUrl] = useState('');
  const [deleteTarget, setDeleteTarget] = useState<ProviderSummary | null>(null);
  const [busy, setBusy] = useState(false);

  const dialogTrigger = useRef<HTMLButtonElement | null>(null);
  const customAddTrigger = useRef<HTMLButtonElement | null>(null);
  const actionTriggers = useRef(new Map<string, HTMLButtonElement>());
  const rowRefs = useRef(new Map<string, HTMLLIElement>());
  const duplicateHighlightIdRef = useRef<string | null>(null);

  const resolveFocusReturnTarget = useCallback((duplicateId?: string | null) => {
    const targetDupId = duplicateId ?? duplicateHighlightIdRef.current;
    if (targetDupId) {
      const rowNode = rowRefs.current.get(targetDupId);
      if (rowNode?.isConnected) {
        return { element: rowNode as HTMLElement, isDuplicateRow: true };
      }
    }
    const trigger = dialogTrigger.current;
    if (trigger?.isConnected && !duplicateHighlightIdRef.current) {
      return { element: trigger as HTMLElement, isDuplicateRow: false };
    }
    return { element: null, isDuplicateRow: false };
  }, []);

  const scheduleFocusReturn = useCallback(
    (duplicateId?: string | null) => {
      const targetDupId = duplicateId ?? duplicateHighlightIdRef.current;
      const capturedTrigger = dialogTrigger.current;
      scheduleSafeFocusReturn(
        () => {
          if (targetDupId) {
            const rowNode = rowRefs.current.get(targetDupId);
            if (rowNode?.isConnected) return rowNode;
          }
          if (
            capturedTrigger?.isConnected &&
            dialogTrigger.current === capturedTrigger &&
            !duplicateHighlightIdRef.current
          ) {
            return capturedTrigger;
          }
          return null;
        },
        { scrollIntoView: Boolean(targetDupId) },
      );
    },
    [],
  );

  const handleDialogCloseAutoFocus = useCallback(
    (event: Event) => {
      const capturedTrigger = dialogTrigger.current;
      const targetDupId = duplicateHighlightIdRef.current;
      applyFocusReturnOnClose(
        event,
        () => {
          if (targetDupId) {
            const rowNode = rowRefs.current.get(targetDupId);
            if (rowNode?.isConnected) return rowNode;
          }
          const resolved = resolveFocusReturnTarget(targetDupId);
          if (resolved.element) return resolved.element;
          return capturedTrigger?.isConnected && dialogTrigger.current === capturedTrigger
            ? capturedTrigger
            : null;
        },
        { scrollIntoView: Boolean(targetDupId) },
      );
    },
    [resolveFocusReturnTarget],
  );

  const refreshAll = useCallback(() => {
    invalidateForMutation(token, PROVIDERS_PATH, 'POST');
    setRevision(value => value + 1);
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    window.dispatchEvent(new Event('niu:provider-connections-updated'));
  }, [token]);

  useEffect(() => {
    const controller = new AbortController();
    const force = lastRevision.current !== revision;
    lastRevision.current = revision;
    const cached = token ? peekQuery<ProvidersPayload>(scope, PROVIDERS_PATH) ?? null : null;
    if (cached && !force) {
      setProviders(cached.data);
      setPendingConnectJobs(cached.pending_connect_jobs ?? []);
      setLoading(false);
    } else if (!cached) {
      setLoading(true);
    }
    setError('');
    void fetchQuery<ProvidersPayload>(
      scope,
      PROVIDERS_PATH,
      signal => request<ProvidersPayload>(token, PROVIDERS_PATH, 'GET', undefined, signal),
      { signal: controller.signal, force, awaitRevalidate: true },
    )
      .then(result => {
        if (!controller.signal.aborted) {
          setProviders(result.data ?? []);
          setPendingConnectJobs(result.pending_connect_jobs ?? []);
        }
      })
      .catch(reason => {
        if (!controller.signal.aborted) {
          setError(reason instanceof Error ? reason.message : 'Could not load Providers.');
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [scope, token, revision]);

  useEffect(() => {
    const controller = new AbortController();
    setPresetsLoading(true);
    setPresetError('');
    void request<{ data: ProviderServiceDescriptor[] }>(
      token,
      '/api/v1/admin/providers/presets',
      'GET',
      undefined,
      controller.signal,
    )
      .then(result => {
        if (!controller.signal.aborted) {
          setProviderPresets((result.data ?? []).map(providerPreset));
        }
      })
      .catch(reason => {
        if (!controller.signal.aborted) {
          setPresetError(
            reason instanceof Error ? reason.message : 'Could not load Provider presets.',
          );
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setPresetsLoading(false);
      });
    return () => controller.abort();
  }, [token, revision]);

  // Shared due-time & visibility-change coalesced refresh (O1 .63 / Q1 .65).
  const hasActiveVerification = useMemo(() => {
    if (pendingConnectJobs.some(j => j.status === 'queued' || j.status === 'running')) {
      return true;
    }
    return (providers ?? []).some(
      p =>
        (p.keys ?? []).some(isKeyVerifying) ||
        (p.discovery?.preparing_models ?? 0) > 0 ||
        p.discovery?.status === 'preparing',
    );
  }, [pendingConnectJobs, providers]);

  const scheduledDueTimestamps = useMemo(() => {
    const out: string[] = [];
    for (const p of providers ?? []) {
      const disc = p.discovery;
      if (!disc) continue;
      for (const r of disc.receipts ?? []) {
        if (r.enabled && r.next_check_at) out.push(r.next_check_at);
      }
      if (disc.next_upcoming_check_at) out.push(disc.next_upcoming_check_at);
      for (const m of disc.discovered_models_detail ?? []) {
        if (m.pricing_next_check_at) out.push(m.pricing_next_check_at);
      }
      for (const k of p.keys ?? []) {
        if (k.enabled && k.revalidation_next_check_at) {
          out.push(k.revalidation_next_check_at);
        }
      }
    }
    return out;
  }, [providers]);

  const hasRevalidationChecking = useMemo(
    () => (providers ?? []).some(p => (p.keys ?? []).some(k => k.enabled && k.revalidation_checking)),
    [providers],
  );

  const { nowMs, refreshIfStale } = useScheduledDueRefresh({
    dueTimestamps: scheduledDueTimestamps,
    hasActiveWork: hasActiveVerification || hasRevalidationChecking,
    enabled: Boolean(token),
    onRefresh: useCallback(() => {
      invalidateForMutation(token, PROVIDERS_PATH, 'POST');
      setRevision(v => v + 1);
    }, [token]),
  });

  // Auto-expand and focus the owner provider + matching row on duplicate highlight or deep link (BE1 384–385).
  useEffect(() => {
    if (!providers?.length) return;
    const params = new URLSearchParams(location.search);
    const deepLinkKey =
      params.get('key')?.trim() ||
      params.get('vendor')?.trim() ||
      (location.hash.startsWith('#key-') ? decodeURIComponent(location.hash.slice(5)) : '') ||
      (location.hash.startsWith('#vendor-') ? decodeURIComponent(location.hash.slice(8)) : '');
    if (deepLinkKey) {
      const owner = providers.find(p => (p.keys ?? []).some(k => k.id === deepLinkKey));
      if (owner) {
        expandProvider(owner.id);
        setHighlightedConnectionId(prev => prev ?? deepLinkKey);
      }
    }
  }, [location.hash, location.search, providers, expandProvider]);

  // Scroll to and focus the matching existing row on duplicate detection (screen 06).
  useEffect(() => {
    duplicateHighlightIdRef.current = highlightedConnectionId;
    if (!highlightedConnectionId || !providers?.length) return;
    const owner = providers.find(p => (p.keys ?? []).some(k => k.id === highlightedConnectionId));
    if (owner) expandProvider(owner.id);
    if (hasOpenModal()) return;
    return scheduleSafeFocusReturn(
      () => rowRefs.current.get(highlightedConnectionId) ?? null,
      { scrollIntoView: true },
    );
  }, [highlightedConnectionId, providers, expandProvider]);

  function openCustomEndpointDialog(initialUrl = '') {
    cancelPendingFocusReturn();
    setError('');
    setCustomEndpointInitialUrl(initialUrl);
    setCustomEndpointOpen(true);
  }

  function openDeleteDialog(provider: ProviderSummary) {
    cancelPendingFocusReturn();
    setError('');
    setDeleteTarget(provider);
  }

  const deletionBlocked = Boolean(
    deleteTarget &&
      ((deleteTarget.api_keys ?? 0) > 0 ||
        (deleteTarget.models ?? 0) > 0 ||
        (deleteTarget.offers ?? 0) > 0 ||
        (deleteTarget.members ?? 0) > 0),
  );

  async function confirmDeleteProvider(event: FormEvent) {
    event.preventDefault();
    if (busy || !deleteTarget || deletionBlocked) return;
    setBusy(true);
    setError('');
    try {
      await request<{ data?: { id?: string } }>(
        token,
        '/api/v1/admin/providers/' + encodeURIComponent(deleteTarget.id),
        'DELETE',
      );
      invalidateForMutation(token, PROVIDERS_PATH, 'DELETE');
      setDeleteTarget(null);
      setRevision(value => value + 1);
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
    } catch {
      setError(
        'This Provider could not be deleted. Providers with API keys or offers must retain their records.',
      );
    } finally {
      setBusy(false);
    }
  }

  function handleCustomEndpointComplete(result: CustomEndpointConnectResponse) {
    const providerLabel = result.provider?.name ?? uiT('Custom endpoint', '自定义接口');
    const feedback = resolveConnectFeedback(
      providerLabel,
      {
        outcome: result.outcome === 'connected' ? 'created' : result.outcome,
        duplicate: result.duplicate,
        data: result.data,
        job: result.job,
      },
      locale,
    );
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) dialogTrigger.current = null;
    setCustomEndpointOpen(false);
    setCustomEndpointInitialUrl('');
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    expandProvider(result.provider?.id ?? result.data?.provider?.id);
    refreshAll();
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handleConnectComplete(preset: ProviderPreset, result: PresetKeyConnectResponse) {
    const feedback = resolveConnectFeedback(preset.name, result, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) dialogTrigger.current = null;
    const ownerProviderId = connectTarget?.providerId ?? result.data?.provider?.id;
    setConnectTarget(null);
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    expandProvider(ownerProviderId);
    refreshAll();
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handleAddCustomComplete(providerName: string, result: PresetKeyConnectResponse) {
    const feedback = resolveConnectFeedback(providerName, result, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) dialogTrigger.current = null;
    const ownerProviderId = addCustomTarget?.providerId ?? result.data?.provider?.id;
    setAddCustomTarget(null);
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    expandProvider(ownerProviderId);
    refreshAll();
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(dupId);
  }

  function handleReplaceComplete(
    providerName: string,
    wasPaused: boolean,
    result: ReplaceKeyResponse,
  ) {
    const feedback = resolveReplaceFeedback(providerName, result, wasPaused, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) dialogTrigger.current = null;
    const ownerProviderId = replaceTarget?.provider.id;
    setReplaceTarget(null);
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
    expandProvider(ownerProviderId);
    refreshAll();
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
    setActionError('');
    setHighlightedConnectionId(null);
    const label = formatKeyIdentity(connection, locale, fallbackOrdinal);
    setBanner(uiF('Paused {0}.', [label]));
    refreshAll();
    void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    scheduleFocusReturn(null);
  }

  async function handleResume(connection: ProviderConnection, fallbackOrdinal: number) {
    if (resumingId) return;
    setResumingId(connection.id);
    setActionError('');
    setHighlightedConnectionId(null);
    const label = formatKeyIdentity(connection, locale, fallbackOrdinal);
    try {
      const result = await resumeVendorKey(token, connection.id, connection.revision, {
        idempotencyKey: createIdempotencyKey('key-resume'),
      });
      const feedback = resolveResumeFeedback(label, result, locale);
      setBanner(feedback.banner ?? '');
      setActionError(feedback.error ?? '');
      refreshAll();
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own error state. */ });
    } catch (reason) {
      if (reason instanceof ProviderRequestError && reason.status === 422) {
        const localized = localizeCredentialErrorCode(reason.errorType, locale, {
          operation: 'resume',
          paused: true,
        });
        setActionError(localized ?? uiT(reason.message));
        refreshAll();
      } else {
        setActionError(
          reason instanceof Error ? uiT(reason.message) : uiT('The request could not be completed.'),
        );
      }
    } finally {
      setResumingId(null);
    }
  }

  const normalizedQuery = query.trim().toLowerCase();
  const isSecretQuery = useMemo(() => looksLikePastedSecret(query), [query]);
  const queryCanonicalUrl = useMemo(
    () => (isSecretQuery ? null : canonicalEndpointKey(query)),
    [query, isSecretQuery],
  );
  const allConfigured = providers ?? [];

  // Exact saved-model matching map (.43 / N1 148): prioritizes saved providers serving
  // the exact searched model ID and suppresses unrelated unconnected family presets.
  const exactMatchedModelByProvider = useMemo(() => {
    const map = new Map<string, string>();
    if (!normalizedQuery || isSecretQuery) return map;
    for (const provider of allConfigured) {
      const names = provider.known_model_names ?? [];
      const exact = names.find(nm => {
        const lower = nm.trim().toLowerCase();
        const seg = lower.includes('/') ? lower.slice(lower.lastIndexOf('/') + 1) : lower;
        return lower === normalizedQuery || seg === normalizedQuery;
      });
      if (exact) map.set(provider.id, exact);
    }
    return map;
  }, [allConfigured, normalizedQuery, isSecretQuery]);

  const hasExactSavedModelMatch = exactMatchedModelByProvider.size > 0;

  // BE1 .140/.141 (386–390): Evaluate key-targeted queries (bilingual key ordinal `密钥 2` / `Key 2`
  // or masked suffix `7K2P` / `•••• 7K2P`) separately so ONLY matching key rows appear without
  // competing actions for unrelated keys or unrelated presets.
  const { configuredMatches, hasAnyKeyTargetedMatch, totalMatchedKeyRows } = useMemo(() => {
    if (!normalizedQuery) {
      return {
        configuredMatches: allConfigured.map(provider => ({
          provider,
          matchedKeys: null as ProviderConnection[] | null,
          isKeyMatch: false,
        })),
        hasAnyKeyTargetedMatch: false,
        totalMatchedKeyRows: 0,
      };
    }
    if (isSecretQuery) {
      return {
        configuredMatches: [],
        hasAnyKeyTargetedMatch: false,
        totalMatchedKeyRows: 0,
      };
    }

    const explicitOrdinalQuery = parseKeyOrdinalQuery(query) !== null;
    const perProvider = allConfigured.map(provider => {
      const matchedPreset = matchPresetForProvider(provider, providerPresets);
      const searchCandidate = {
        id: provider.id,
        name: provider.name,
        slug: provider.slug,
        integrationType: provider.integration_type,
        preset: matchedPreset,
        knownModelNames: provider.known_model_names,
        keyHints: (provider.keys ?? []).map(k => k.credential_hint ?? ''),
      };
      const keyMatch = matchProviderKeyQuery(query, provider.keys ?? [], searchCandidate);
      const urlMatched = Boolean(
        queryCanonicalUrl &&
          (provider.keys ?? [])
            .map(k => canonicalEndpointKey(k.api_base ?? ''))
            .filter(Boolean)
            .includes(queryCanonicalUrl),
      );
      const generalMatched =
        urlMatched ||
        matchesProviderOrModelQuery(query, {
          ...searchCandidate,
          keyHints: [],
        });
      return { provider, keyMatch, generalMatched };
    });

    const anyKeyMatch =
      explicitOrdinalQuery ||
      perProvider.some(entry => entry.keyMatch.isKeyTargeted && entry.keyMatch.matchedKeys.length > 0);

    if (anyKeyMatch) {
      const keyOnly = perProvider
        .filter(entry => entry.keyMatch.matchedKeys.length > 0)
        .map(entry => ({
          provider: entry.provider,
          matchedKeys: entry.keyMatch.matchedKeys as ProviderConnection[] | null,
          isKeyMatch: true,
        }));
      const totalKeys = keyOnly.reduce((acc, entry) => acc + (entry.matchedKeys?.length ?? 0), 0);
      return {
        configuredMatches: keyOnly,
        hasAnyKeyTargetedMatch: true,
        totalMatchedKeyRows: totalKeys,
      };
    }

    let matched = perProvider
      .filter(entry => entry.generalMatched)
      .map(entry => ({
        provider: entry.provider,
        matchedKeys: null as ProviderConnection[] | null,
        isKeyMatch: false,
      }));
    if (hasExactSavedModelMatch) {
      matched = [...matched].sort(
        (a, b) =>
          Number(exactMatchedModelByProvider.has(b.provider.id)) -
          Number(exactMatchedModelByProvider.has(a.provider.id)),
      );
    }
    return {
      configuredMatches: matched,
      hasAnyKeyTargetedMatch: false,
      totalMatchedKeyRows: 0,
    };
  }, [
    allConfigured,
    exactMatchedModelByProvider,
    hasExactSavedModelMatch,
    isSecretQuery,
    normalizedQuery,
    providerPresets,
    query,
    queryCanonicalUrl,
  ]);

  const uncreatedPendingConnects = useMemo(() => {
    if (isSecretQuery || hasAnyKeyTargetedMatch) return [];
    return pendingConnectJobs.filter(job => {
      if (job.provider_id && allConfigured.some(p => p.id === job.provider_id)) return false;
      if (
        job.preset_id &&
        allConfigured.some(p => matchPresetForProvider(p, providerPresets)?.id === job.preset_id)
      ) {
        return false;
      }
      if (!normalizedQuery) return true;
      const preset = providerPresets.find(p => p.id === job.preset_id);
      return matchesProviderOrModelQuery(query, {
        id: job.preset_id ?? job.id,
        name: preset?.name ?? job.preset_id ?? '',
        integrationType: job.preset_id ?? undefined,
        preset: preset ?? null,
        keyHints: job.candidate_hint ? [job.candidate_hint] : [],
      });
    });
  }, [
    pendingConnectJobs,
    allConfigured,
    providerPresets,
    normalizedQuery,
    query,
    isSecretQuery,
    hasAnyKeyTargetedMatch,
  ]);

  const remainingPresets = useMemo(() => {
    // Suppress unrelated unconfigured presets on exact saved-model matches, key-targeted queries,
    // or pasted-secret inputs (BE1 388–391 / N1 148).
    if (hasExactSavedModelMatch || hasAnyKeyTargetedMatch || isSecretQuery) return [];
    return providerPresets.filter(item => {
      const alreadyConfigured = allConfigured.some(p => {
        const matched = matchPresetForProvider(p, providerPresets);
        if (matched?.id === item.id) return true;
        return (
          p.name.toLowerCase() === item.name.toLowerCase() ||
          identifyProvider(p.name)?.id === item.id
        );
      });
      if (alreadyConfigured) return false;
      if (uncreatedPendingConnects.some(job => job.preset_id === item.id)) return false;
      if (!normalizedQuery) return true;
      if (queryCanonicalUrl) {
        const presetUrl = canonicalEndpointKey(item.apiBase ?? '');
        return presetUrl !== null && presetUrl === queryCanonicalUrl;
      }
      return matchesProviderOrModelQuery(query, {
        id: item.id,
        name: item.name,
        integrationType: item.id,
        preset: item,
      });
    });
  }, [
    allConfigured,
    hasExactSavedModelMatch,
    hasAnyKeyTargetedMatch,
    isSecretQuery,
    normalizedQuery,
    providerPresets,
    query,
    queryCanonicalUrl,
    uncreatedPendingConnects,
  ]);

  const showUnknownUrlCustomCard =
    Boolean(queryCanonicalUrl) &&
    !isSecretQuery &&
    configuredMatches.length === 0 &&
    uncreatedPendingConnects.length === 0 &&
    remainingPresets.length === 0;

  // Always resolve the latest durable connection by id so background refreshes update revision
  // cleanly without shifting the replace/pause target to another key (BE1 388–390).
  const activeReplaceConnection = useMemo(() => {
    if (!replaceTarget) return null;
    for (const p of allConfigured) {
      const fresh = (p.keys ?? []).find(k => k.id === replaceTarget.connection.id);
      if (fresh) return fresh;
    }
    return replaceTarget.connection;
  }, [allConfigured, replaceTarget]);

  const activeReplaceSiblings = useMemo(() => {
    if (!replaceTarget) return [];
    const liveProvider = allConfigured.find(p => p.id === replaceTarget.provider.id);
    return liveProvider?.keys ?? replaceTarget.provider.keys ?? [];
  }, [allConfigured, replaceTarget]);

  const activePauseConnection = useMemo(() => {
    if (!pauseTarget) return null;
    for (const p of allConfigured) {
      const fresh = (p.keys ?? []).find(k => k.id === pauseTarget.connection.id);
      if (fresh) return fresh;
    }
    return pauseTarget.connection;
  }, [allConfigured, pauseTarget]);

  const activePauseSiblings = useMemo(() => {
    if (!pauseTarget) return [];
    const liveProvider = allConfigured.find(p => p.id === pauseTarget.provider.id);
    return liveProvider?.keys ?? pauseTarget.provider.keys ?? [];
  }, [allConfigured, pauseTarget]);

  const activeDiscoveryProvider = discoveryTargetId
    ? allConfigured.find(p => p.id === discoveryTargetId) ?? null
    : null;

  return (
    <>
      {activeDiscoveryProvider && (
        <ProviderDiscoveryDialog
          open
          providerName={activeDiscoveryProvider.name}
          providerSlugOrId={providerPathSegment(activeDiscoveryProvider)}
          discovery={activeDiscoveryProvider.discovery}
          nowMs={nowMs}
          onClose={() => {
            setDiscoveryTargetId(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
        />
      )}

      <CustomEndpointDialog
        open={customEndpointOpen}
        token={token}
        initialApiBase={customEndpointInitialUrl}
        onClose={() => {
          setCustomEndpointOpen(false);
          setCustomEndpointInitialUrl('');
          scheduleFocusReturn(null);
        }}
        onCloseAutoFocus={handleDialogCloseAutoFocus}
        onComplete={handleCustomEndpointComplete}
      />

      <LatestBillingEventDialog
        open={Boolean(billingEventTarget)}
        providerName={billingEventTarget?.providerName ?? ''}
        event={billingEventTarget?.event ?? null}
        onClose={() => {
          setBillingEventTarget(null);
          scheduleFocusReturn(null);
        }}
        onCloseAutoFocus={handleDialogCloseAutoFocus}
      />

      {termsTarget && (
        <ProcurementTermsDialog
          open
          token={token}
          providerId={termsTarget.id}
          providerName={termsTarget.name}
          targetVendorId={termsTarget.targetVendorId ?? null}
          targetKeyOrdinal={termsTarget.targetKeyOrdinal ?? null}
          targetKeyHint={termsTarget.targetKeyHint ?? null}
          targetKeyCreatedAt={termsTarget.targetKeyCreatedAt ?? null}
          targetCredentialVersion={termsTarget.targetCredentialVersion ?? null}
          onClose={() => {
            setTermsTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onSaved={outcome => {
            if (outcome.savedAsDraft) {
              setBanner(
                uiT(
                  'Draft saved. Your current agreement remains unchanged.',
                  '草稿已保存，现行约定保持不变。',
                ),
              );
              return;
            }
            // AG1 261: Immediately clear "Purchase price needed" on the saved key/provider
            // on the same commit frame without waiting for reload.
            const savedVendorId = outcome.targetVendorId ?? termsTarget.targetVendorId ?? null;
            if (savedVendorId) {
              setPricingSavedVendorIds(prev => {
                const next = new Set(prev);
                next.add(savedVendorId);
                return next;
              });
            }
            setPricingSavedProviderIds(prev => {
              const next = new Set(prev);
              next.add(termsTarget.id);
              return next;
            });
            setBanner(
              outcome.authorizedWaiver
                ? uiT(
                    'Purchase price and authorization saved. Verifying models in the background.',
                    '采购价与授权已保存，正在后台自动验证模型。',
                  )
                : uiT(
                    'Purchase price saved, waiting for model verification.',
                    '采购价已保存，等待模型验证。',
                  ),
            );
            refreshAll();
          }}
        />
      )}

      {proposalTarget && (
        <StandaloneSellingAuthorizationDialog
          open
          token={token}
          providerId={proposalTarget.id}
          providerName={proposalTarget.name}
          onClose={() => {
            setProposalTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onAuthorized={() => {
            setBanner(
              uiT(
                'Authorization saved. Verifying models in the background.',
                '授权已保存，正在后台自动验证模型。',
              ),
            );
            refreshAll();
          }}
        />
      )}

      {connectTarget && (
        <PresetKeyDialog
          key={`connect:${connectTarget.preset.id}:${connectTarget.providerId ?? 'new'}`}
          mode="connect"
          preset={connectTarget.preset}
          providerId={connectTarget.providerId}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setConnectTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onComplete={result => handleConnectComplete(connectTarget.preset, result)}
        />
      )}

      {addCustomTarget && (
        <PresetKeyDialog
          key={`add-custom:${addCustomTarget.providerId}:${addCustomTarget.apiBase}`}
          mode="add-custom"
          providerId={addCustomTarget.providerId}
          providerName={addCustomTarget.providerName}
          apiBase={addCustomTarget.apiBase}
          logoUrl={addCustomTarget.logoUrl}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setAddCustomTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onComplete={result => handleAddCustomComplete(addCustomTarget.providerName, result)}
        />
      )}

      {replaceTarget && activeReplaceConnection && (
        <PresetKeyDialog
          key={`replace:${activeReplaceConnection.id}:${activeReplaceConnection.revision}`}
          mode="replace"
          providerName={replaceTarget.provider.name}
          preset={
            replaceTarget.preset &&
            isBuiltinPresetConnection(activeReplaceConnection, replaceTarget.preset.id)
              ? replaceTarget.preset
              : null
          }
          logoUrl={replaceTarget.provider.logo_url}
          connection={activeReplaceConnection}
          siblings={activeReplaceSiblings}
          fallbackOrdinal={replaceTarget.fallbackOrdinal}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setReplaceTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onComplete={result =>
            handleReplaceComplete(
              replaceTarget.provider.name,
              !activeReplaceConnection.enabled,
              result,
            )
          }
        />
      )}

      {pauseTarget && activePauseConnection && (
        <PauseKeyDialog
          key={`pause:${activePauseConnection.id}:${activePauseConnection.revision}`}
          token={token}
          connection={activePauseConnection}
          siblings={activePauseSiblings}
          providerName={pauseTarget.provider.name}
          fallbackOrdinal={pauseTarget.fallbackOrdinal}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setPauseTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={handleDialogCloseAutoFocus}
          onPaused={(_updated, impact) =>
            handlePaused(activePauseConnection, pauseTarget.fallbackOrdinal, impact)
          }
        />
      )}

      <PageHeader title={uiT('Providers')} />

      <div className="empty-region space-y-5 pb-6 pt-0">
        {banner && (
          <div
            role="status"
            className="flex items-center gap-2 text-sm text-foreground"
          >
            <span
              className="flex size-5 shrink-0 items-center justify-center rounded-full border border-emerald-600/40 text-emerald-700 dark:border-emerald-400/40 dark:text-emerald-400"
              aria-hidden="true"
            >
              <IconCheck size={13} />
            </span>
            <span className="min-w-0 break-words">{banner}</span>
          </div>
        )}

        {actionError && (
          <p role="alert" className="text-sm text-destructive">
            {actionError}
          </p>
        )}

        {error && !deleteTarget && (
          <div role="alert" className="flex flex-wrap items-center gap-2 text-sm text-destructive">
            <span>{uiT(error)}</span>
            <Button variant="ghost" size="sm" onClick={() => setRevision(value => value + 1)}>
              {uiT('Retry')}
            </Button>
          </div>
        )}

        <div className="space-y-1.5">
          <div className="relative">
            <IconSearch
              size={16}
              aria-hidden="true"
              className="pointer-events-none absolute left-3.5 top-1/2 -translate-y-1/2 text-muted-foreground"
            />
            <Input
              ref={searchInputRef}
              type="search"
              data-has-clear-button="true"
              autoComplete="off"
              value={query}
              onPaste={event => {
                const pasted = event.clipboardData?.getData('text') ?? '';
                if (looksLikePastedSecret(pasted)) {
                  // BE1 388–391: Never echo, store, or transmit a pasted API key secret.
                  event.preventDefault();
                  setQuery('');
                  setSecretInputRejected(true);
                }
              }}
              onChange={event => {
                const next = event.target.value;
                if (looksLikePastedSecret(next)) {
                  setQuery('');
                  setSecretInputRejected(true);
                  return;
                }
                if (secretInputRejected) setSecretInputRejected(false);
                setQuery(next);
              }}
              placeholder={uiT('Search providers, models, or key suffix', '搜索供应商、模型或密钥尾号')}
              aria-label={uiT('Search providers, models, or key suffix', '搜索供应商、模型或密钥尾号')}
              className={query ? 'bg-card pl-10 pr-9' : 'bg-card pl-10'}
            />
            {query && (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                data-search-clear="true"
                className="absolute right-2 top-1/2 -translate-y-1/2 text-muted-foreground"
                aria-label={uiT('Clear search')}
                onClick={() => {
                  setQuery('');
                  setSecretInputRejected(false);
                  requestAnimationFrame(() => searchInputRef.current?.focus());
                }}
              >
                <IconX size={14} aria-hidden="true" />
              </Button>
            )}
          </div>
          {secretInputRejected && (
            <p role="status" className="text-xs text-muted-foreground">
              {uiT(
                'Full API keys are not searched here. Search by provider name, model, or the last four characters of a key.',
                '此处不支持粘贴完整密钥搜索。请输入供应商名称、模型或密钥尾号。',
              )}
            </p>
          )}
        </div>

        {loading && !providers ? (
          <TableSkeleton columns={2} rows={5} label={uiT('Loading Providers…')} />
        ) : (
          <div className="space-y-4">
            {/* Uncreated first-time pending connects (surviving crash/reload before vendor creation) */}
            {uncreatedPendingConnects.map(job => {
              const matchedPreset = providerPresets.find(p => p.id === job.preset_id);
              const started = formatShortClock(job.started_at, locale);
              return (
                <section
                  key={`pending-connect-${job.id}`}
                  aria-label={matchedPreset?.name ?? job.preset_id ?? uiT('Pending verification')}
                  className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
                    <div className="flex min-w-0 items-center gap-3">
                      <ProviderMark preset={matchedPreset} />
                      <div className="min-w-0">
                        <p className="font-medium text-foreground break-words">
                          {matchedPreset?.name ?? job.preset_id}
                        </p>
                        <p className="text-xs text-muted-foreground">{uiT('Checking models')}</p>
                      </div>
                    </div>
                  </div>
                  <div className="flex items-start gap-3 px-4 py-3.5">
                    <span
                      className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground"
                      aria-hidden="true"
                    >
                      <IconKey size={16} />
                    </span>
                    <div className="min-w-0">
                      <p className="text-sm font-medium text-foreground">
                        {job.candidate_hint
                          ? uiF('Key {0} · {1}', [1, job.candidate_hint])
                          : uiF('Key {0} · Saved · suffix unavailable', [1])}
                      </p>
                      <p className="text-xs text-muted-foreground">
                        {started
                          ? `${uiT('Verifying')} · ${uiF('started {0}', [started])}`
                          : uiT('Verifying')}
                      </p>
                    </div>
                  </div>
                </section>
              );
            })}

            {/* Configured Providers (BE1 .140/.141: compact rows + single disclosure for healthy keys + exact key-match rows) */}
            {configuredMatches.length > 0 && (
              <div
                className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
                aria-label={uiT('Configured Providers')}
              >
                {configuredMatches.map(({ provider, matchedKeys, isKeyMatch }) => {
                  const matchedPreset = matchPresetForProvider(provider, providerPresets);
                  const providerKeys = provider.keys ?? [];
                  const providerPendingJobs = pendingConnectJobs.filter(
                    j =>
                      j.provider_id === provider.id ||
                      (matchedPreset && j.preset_id === matchedPreset.id),
                  );
                  const providerSegment = providerPathSegment(provider);
                  const presentation = resolveProviderDiscoveryPresentation({
                    providerSlugOrId: providerSegment,
                    discovery: provider.discovery,
                    authorizedWorkspaceName:
                      provider.procurement_terms?.authorized_workspace_name ?? null,
                    readyModelsFallback: provider.ready_models ?? provider.ready_offers,
                    recoveringModelsFallback: provider.recovering_models,
                    configuredKeysFallback: provider.configured_api_keys,
                    keys: providerKeys,
                    pendingJobs: providerPendingJobs,
                    t: uiT,
                    format: uiF,
                  });
                  const detailHref =
                    '/admin/providers/' + encodeURIComponent(providerSegment);
                  const warmProvider = () => {
                    prefetchRouteIntent('providers');
                    if (token) {
                      prefetchGet(token, `/api/v1/admin/providers/${encodeURIComponent(provider.id)}`);
                    }
                  };

                  const isKeyPricingSaved = (conn: ProviderConnection) =>
                    pricingSavedVendorIds.has(conn.id) ||
                    (providerKeys.length === 1 && pricingSavedProviderIds.has(provider.id));
                  const isKeyAwaitingPricing = (conn: ProviderConnection) => {
                    if (isKeyPricingSaved(conn)) return false;
                    const receipt = provider.discovery?.receipts?.find(r => r.vendor_id === conn.id);
                    if (!conn.enabled) return false;
                    if (typeof receipt?.awaiting_pricing_models === 'number') {
                      return receipt.awaiting_pricing_models > 0;
                    }
                    return (
                      providerKeys.length === 1 &&
                      (provider.discovery?.awaiting_pricing_models ?? 0) > 0
                    );
                  };
                  const isKeyCheckingPricing = (conn: ProviderConnection) => {
                    if (!conn.enabled || conn.last_used_at || conn.cooling_down) return false;
                    if (isKeyPricingSaved(conn) || isKeyAwaitingPricing(conn)) return false;
                    const receipt = provider.discovery?.receipts?.find(r => r.vendor_id === conn.id);
                    if (typeof receipt?.ready_models === 'number' && receipt.ready_models > 0) return false;
                    if (receipt && receipt.status !== 'succeeded_nonempty' && receipt.status !== 'unknown') {
                      return false;
                    }
                    return Boolean(
                      conn.active_job?.operation === 'connect' &&
                        conn.active_job?.status === 'succeeded' &&
                        (conn.active_job?.ready_count ?? 0) === 0,
                    );
                  };

                  const attentionKeys: ProviderConnection[] = [];
                  const healthyKeys: ProviderConnection[] = [];
                  if (!isKeyMatch) {
                    for (const conn of providerKeys) {
                      const receipt = provider.discovery?.receipts?.find(r => r.vendor_id === conn.id);
                      if (
                        keyNeedsImmediateAttention(
                          conn,
                          receipt,
                          isKeyAwaitingPricing(conn),
                          isKeyPricingSaved(conn),
                          highlightedConnectionId,
                        )
                      ) {
                        attentionKeys.push(conn);
                      } else {
                        healthyKeys.push(conn);
                      }
                    }
                  }

                  const isHealthyExpanded = expandedProviderIds.has(provider.id);
                  const healthyKeysPanelId = `provider-healthy-keys-${provider.id}`;
                  const suffixJoiner = locale === 'zh-CN' ? '、' : ', ';
                  const renderHealthySummaryText = () => {
                    const visibleSlice = healthyKeys.slice(0, 3);
                    const suffixLabels = visibleSlice.map(
                      k => extractKeySuffix(k.credential_hint) || uiT('suffix unavailable', '尾号未记录'),
                    );
                    const extra = healthyKeys.length - visibleSlice.length;
                    const suffixText =
                      extra > 0
                        ? `${suffixLabels.join(suffixJoiner)} ${uiF('+{0} more', [extra])}`
                        : suffixLabels.join(suffixJoiner);
                    if (attentionKeys.length > 0 || providerPendingJobs.length > 0) {
                      return healthyKeys.length === 1
                        ? uiF('1 more healthy key · {0}', [suffixText])
                        : uiF('{0} more healthy keys · {1}', [healthyKeys.length, suffixText]);
                    }
                    return healthyKeys.length === 1
                      ? uiF('1 key · {0}', [suffixText])
                      : uiF('{0} keys · {1}', [healthyKeys.length, suffixText]);
                  };

                  const renderAddKeyControl = (compact: boolean) => {
                    const cls = compact
                      ? 'h-8 shrink-0 px-2 text-xs font-medium text-foreground'
                      : 'h-auto w-full justify-start rounded-none px-4 py-2.5 text-sm font-medium text-foreground hover:bg-muted/50';
                    if (matchedPreset) {
                      return (
                        <Button
                          type="button"
                          variant="ghost"
                          size={compact ? 'sm' : 'default'}
                          className={cls}
                          onClick={event => {
                            dialogTrigger.current = event.currentTarget;
                            setConnectTarget({ preset: matchedPreset, providerId: provider.id });
                          }}
                        >
                          {!compact && <Plus size={15} aria-hidden="true" />}
                          <span>{uiT('Add key')}</span>
                        </Button>
                      );
                    }
                    if (providerKeys[0]?.api_base) {
                      return (
                        <Button
                          type="button"
                          variant="ghost"
                          size={compact ? 'sm' : 'default'}
                          className={cls}
                          onClick={event => {
                            dialogTrigger.current = event.currentTarget;
                            setAddCustomTarget({
                              providerId: provider.id,
                              providerName: provider.name,
                              apiBase: providerKeys[0].api_base,
                              logoUrl: provider.logo_url,
                            });
                          }}
                        >
                          {!compact && <Plus size={15} aria-hidden="true" />}
                          <span>{uiT('Add key')}</span>
                        </Button>
                      );
                    }
                    return (
                      <Button asChild variant="ghost" size={compact ? 'sm' : 'default'} className={cls}>
                        <Link
                          to={detailHref}
                          onMouseEnter={warmProvider}
                          onFocus={warmProvider}
                        >
                          {!compact && <Plus size={15} aria-hidden="true" />}
                          <span>{uiT('Add key')}</span>
                        </Link>
                      </Button>
                    );
                  };

                  const renderKeyRow = (conn: ProviderConnection, forceShowAdded = false) => {
                    const originalIndex = providerKeys.findIndex(k => k.id === conn.id);
                    const fallbackOrd = originalIndex >= 0 ? originalIndex + 1 : 1;
                    const keyReceipt =
                      provider.discovery?.receipts?.find(r => r.vendor_id === conn.id) ?? null;
                    const waitingOfficialRef = Boolean(
                      conn.enabled &&
                        (keyReceipt?.awaiting_official_reference_models ?? 0) > 0 &&
                        (keyReceipt?.awaiting_pricing_models ?? 0) === 0,
                    );
                    return (
                      <ProviderKeyRow
                        key={conn.id}
                        token={token}
                        providerId={provider.id}
                        connection={conn}
                        siblings={providerKeys}
                        providerName={provider.name}
                        providerSlug={provider.slug ?? matchedPreset?.id}
                        fallbackOrdinal={fallbackOrd}
                        highlighted={highlightedConnectionId === conn.id}
                        showAddedTimestamp={forceShowAdded}
                        busy={resumingId === conn.id}
                        discoveryReceipt={keyReceipt}
                        nowMs={nowMs}
                        onOpenDiscoveryResult={trigger => {
                          dialogTrigger.current = trigger;
                          setDiscoveryTargetId(provider.id);
                          refreshIfStale();
                        }}
                        pricingSavedVerifying={isKeyPricingSaved(conn)}
                        awaitingPricing={!waitingOfficialRef && isKeyAwaitingPricing(conn)}
                        awaitingOfficialReference={waitingOfficialRef}
                        checkingPricing={!waitingOfficialRef && isKeyCheckingPricing(conn)}
                        onAddPurchasePrice={(target, trigger) => {
                          dialogTrigger.current = trigger;
                          setTermsTarget({
                            id: provider.id,
                            name: provider.name,
                            targetVendorId: target.id,
                            targetKeyOrdinal: target.key_ordinal ?? null,
                            targetKeyHint: target.credential_hint ?? null,
                            targetKeyCreatedAt: target.created_at ?? null,
                            targetCredentialVersion: target.credential_effective_revision ?? null,
                          });
                        }}
                        rowRef={node => {
                          if (node) rowRefs.current.set(conn.id, node);
                          else rowRefs.current.delete(conn.id);
                        }}
                        onReplace={(target, trigger) => {
                          dialogTrigger.current = trigger;
                          setReplaceTarget({
                            provider,
                            preset: matchedPreset,
                            connection: target,
                            fallbackOrdinal: fallbackOrd,
                          });
                        }}
                        onPause={(target, trigger) => {
                          dialogTrigger.current = trigger;
                          setPauseTarget({
                            provider,
                            connection: target,
                            fallbackOrdinal: fallbackOrd,
                          });
                        }}
                        onResume={target => void handleResume(target, fallbackOrd)}
                      />
                    );
                  };

                  return (
                    <section key={provider.id} className="divide-y divide-border/70">
                      <div className="flex flex-wrap items-center justify-between gap-2.5 px-4 py-3">
                        <div className="flex min-w-0 flex-1 items-center gap-3">
                          <ProviderMark url={provider.logo_url} preset={matchedPreset ?? undefined} />
                          <div className="min-w-0">
                            <Link
                              to={detailHref}
                              onMouseEnter={warmProvider}
                              onFocus={warmProvider}
                              className="block truncate font-semibold text-foreground hover:underline"
                            >
                              {provider.name}
                            </Link>
                            {exactMatchedModelByProvider.get(provider.id) && (
                              <p className="mt-0.5 truncate font-mono text-xs text-foreground/80">
                                {exactMatchedModelByProvider.get(provider.id)}
                              </p>
                            )}
                            <p className="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-xs text-muted-foreground break-words">
                              <span>{presentation.subtitle}</span>
                              {(provider.discovery?.ready_models ?? provider.ready_models ?? 0) > 0 &&
                                provider.latest_settled_billing_event && (
                                  <>
                                    <span aria-hidden="true">·</span>
                                    <Button
                                      type="button"
                                      variant="link"
                                      size="sm"
                                      className="h-auto p-0 text-xs font-medium text-foreground underline underline-offset-2 hover:text-primary"
                                      onClick={event => {
                                        dialogTrigger.current = event.currentTarget;
                                        setBillingEventTarget({
                                          providerName: provider.name,
                                          event: provider.latest_settled_billing_event!,
                                        });
                                      }}
                                    >
                                      {provider.latest_settled_billing_event.waived
                                        ? uiT('Latest call · Waived', '最近调用 · 免扣款')
                                        : uiT('Auto-billed', '已自动计费')}
                                    </Button>
                                  </>
                                )}
                            </p>
                          </div>
                        </div>

                        <div className="flex shrink-0 items-center gap-1.5">
                          {presentation.actionKind === 'models' ? (
                            <Button asChild variant="outline" size="sm">
                              <Link to={presentation.modelsHref}>
                                {presentation.actionLabel}
                              </Link>
                            </Button>
                          ) : presentation.actionKind === 'add_terms' &&
                            !pricingSavedProviderIds.has(provider.id) ? (() => {
                              // AC1 .90 (246): When per-key rows below already own the exact key-level
                              // "Add purchase price" action, NEVER duplicate the button on the provider
                              // group header or force selecting a key when only one key lacks terms.
                              const rowAwaitingKeys = providerKeys.filter(isKeyAwaitingPricing);
                              if (rowAwaitingKeys.length > 0) {
                                return null;
                              }
                              const singleEnabled = providerKeys.filter(c => c.enabled);
                              const lockedKey = singleEnabled.length === 1 ? singleEnabled[0] : null;
                              return (
                                <Button
                                  type="button"
                                  variant="outline"
                                  size="sm"
                                  onClick={event => {
                                    dialogTrigger.current = event.currentTarget;
                                    setTermsTarget({
                                      id: provider.id,
                                      name: provider.name,
                                      ...(lockedKey
                                        ? {
                                            targetVendorId: lockedKey.id,
                                            targetKeyOrdinal: lockedKey.key_ordinal ?? null,
                                            targetKeyHint: lockedKey.credential_hint ?? null,
                                            targetKeyCreatedAt: lockedKey.created_at ?? null,
                                            targetCredentialVersion: lockedKey.credential_effective_revision ?? null,
                                          }
                                        : {}),
                                    });
                                  }}
                                >
                                  {presentation.actionLabel}
                                </Button>
                              );
                            })() : presentation.actionKind === 'review_proposal' ? (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              onClick={event => {
                                dialogTrigger.current = event.currentTarget;
                                setProposalTarget({ id: provider.id, name: provider.name });
                              }}
                            >
                              {presentation.actionLabel}
                            </Button>
                          ) : (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              onClick={event => {
                                dialogTrigger.current = event.currentTarget;
                                setDiscoveryTargetId(provider.id);
                                refreshIfStale();
                              }}
                            >
                              {presentation.actionLabel}
                            </Button>
                          )}
                          {!isKeyMatch && (
                            <DropdownMenu>
                              <DropdownMenuTrigger asChild>
                                <Button
                                  variant="ghost"
                                  size="icon-sm"
                                  ref={node => {
                                    if (node) actionTriggers.current.set(provider.id, node);
                                    else actionTriggers.current.delete(provider.id);
                                  }}
                                  onClick={event => {
                                    dialogTrigger.current = event.currentTarget;
                                  }}
                                  aria-label={uiF('Actions for {0}', [provider.name])}
                                >
                                  <MoreHorizontal size={16} aria-hidden="true" />
                                </Button>
                              </DropdownMenuTrigger>
                              <DropdownMenuContent align="end">
                                <DropdownMenuItem asChild>
                                  <Link
                                    to={detailHref}
                                    onMouseEnter={warmProvider}
                                    onFocus={warmProvider}
                                  >
                                    {uiT('Keys')}
                                  </Link>
                                </DropdownMenuItem>
                                <DropdownMenuItem asChild>
                                  <Link
                                    to={`${detailHref}/usage`}
                                    onMouseEnter={warmProvider}
                                    onFocus={warmProvider}
                                  >
                                    {uiT('Usage & settlement')}
                                  </Link>
                                </DropdownMenuItem>
                                <DropdownMenuItem
                                  variant="destructive"
                                  onSelect={() => {
                                    dialogTrigger.current =
                                      actionTriggers.current.get(provider.id) ?? null;
                                    openDeleteDialog(provider);
                                  }}
                                >
                                  {uiT('Delete Provider')}
                                </DropdownMenuItem>
                              </DropdownMenuContent>
                            </DropdownMenu>
                          )}
                        </div>
                      </div>

                      {isKeyMatch && matchedKeys ? (
                        <ul
                          className="divide-y divide-border"
                          aria-label={uiF('Provider API keys for {0}', [provider.name])}
                        >
                          {matchedKeys.map(conn => renderKeyRow(conn, totalMatchedKeyRows > 1))}
                        </ul>
                      ) : (
                        <>
                          {/* Live interruptions, pending checks, paused, awaiting pricing, or highlighted rows stay visible AHEAD of collapsed healthy keys (BE1 384–385) */}
                          {(attentionKeys.length > 0 || providerPendingJobs.length > 0) && (
                            <ul
                              className="divide-y divide-border"
                              aria-label={uiF('Provider API keys for {0}', [provider.name])}
                            >
                              {attentionKeys.map(conn => renderKeyRow(conn))}
                              {providerPendingJobs.map(job => {
                                const started = formatShortClock(job.started_at, locale);
                                return (
                                  <li
                                    key={`pending-${job.id}`}
                                    className="flex items-start gap-3 px-4 py-3"
                                  >
                                    <span
                                      className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground"
                                      aria-hidden="true"
                                    >
                                      <IconKey size={16} />
                                    </span>
                                    <div className="min-w-0">
                                      <p className="text-sm font-medium text-foreground">
                                        {job.candidate_hint
                                          ? uiF('Key {0} · {1}', [
                                              providerKeys.length + 1,
                                              job.candidate_hint,
                                            ])
                                          : uiF('Key {0} · Saved · suffix unavailable', [
                                              providerKeys.length + 1,
                                            ])}
                                      </p>
                                      <p className="text-xs text-muted-foreground">
                                        {started
                                          ? `${uiT('Verifying')} · ${uiF('started {0}', [started])}`
                                          : uiT('Verifying')}
                                      </p>
                                    </div>
                                  </li>
                                );
                              })}
                            </ul>
                          )}

                          {/* Compact single disclosure row for healthy keys + one-click Add key (BE1 384–385) */}
                          {healthyKeys.length > 0 ? (
                            <div>
                              <div className="flex items-center justify-between gap-2 px-3 py-1.5">
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="sm"
                                  aria-expanded={isHealthyExpanded}
                                  aria-controls={healthyKeysPanelId}
                                  className="h-auto min-w-0 flex-1 justify-start gap-2 px-1.5 py-1.5 text-left text-xs font-medium text-muted-foreground hover:text-foreground whitespace-normal"
                                  onClick={() => toggleProviderExpanded(provider.id)}
                                >
                                  <IconKey size={14} className="shrink-0" aria-hidden="true" />
                                  <span className="break-words">{renderHealthySummaryText()}</span>
                                  <IconChevronDown
                                    size={14}
                                    aria-hidden="true"
                                    className={`shrink-0 transition-transform ${
                                      isHealthyExpanded ? 'rotate-180' : ''
                                    }`}
                                  />
                                </Button>
                                {renderAddKeyControl(true)}
                              </div>
                              {isHealthyExpanded && (
                                <ul
                                  id={healthyKeysPanelId}
                                  className="divide-y divide-border border-t border-border/70"
                                  aria-label={uiF('Keys for {0}', [provider.name])}
                                >
                                  {healthyKeys.map(conn => renderKeyRow(conn))}
                                </ul>
                              )}
                            </div>
                          ) : (
                            renderAddKeyControl(false)
                          )}
                        </>
                      )}
                    </section>
                  );
                })}
              </div>
            )}

            {/* Remaining Unconfigured Presets */}
            {presetError && (
              <div role="alert" className="flex flex-wrap items-center gap-2 text-sm text-destructive">
                <span>{uiT(presetError)}</span>
                <Button variant="ghost" size="sm" onClick={() => setRevision(value => value + 1)}>
                  {uiT('Retry')}
                </Button>
              </div>
            )}

            {presetsLoading && !providerPresets.length ? (
              <TableSkeleton columns={2} rows={4} label={uiT('Loading Providers…')} />
            ) : remainingPresets.length > 0 ? (
              <ul
                aria-label={uiT('Available Providers')}
                className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
              >
                {remainingPresets.map(item => {
                  const familyHint = presetFamilyHint(item.id);
                  return (
                    <li
                      key={item.id}
                      className="flex min-w-0 items-center justify-between gap-4 px-4 py-3.5"
                    >
                      <div className="flex min-w-0 items-center gap-3">
                        <ProviderMark preset={item} />
                        <div className="min-w-0">
                          <p className="font-medium text-foreground break-words">{item.name}</p>
                          {familyHint &&
                            compactSearchText(familyHint) !== compactSearchText(item.name) && (
                              <p className="text-xs text-muted-foreground">{familyHint}</p>
                            )}
                        </div>
                      </div>
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={event => {
                          cancelPendingFocusReturn();
                          dialogTrigger.current = event.currentTarget;
                          setConnectTarget({ preset: item });
                        }}
                        aria-label={uiF('Set up {0}', [item.name])}
                      >
                        {uiT('Set up')}
                      </Button>
                    </li>
                  );
                })}
              </ul>
            ) : null}

            {/* Unknown endpoint URL card (N1 146) */}
            {showUnknownUrlCustomCard && (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
                <div className="min-w-0 space-y-0.5">
                  <p className="text-sm font-medium text-foreground">
                    {uiT('This endpoint is not connected yet', '还没连接这个地址')}
                  </p>
                  <p className="truncate font-mono text-xs text-muted-foreground">
                    {query.trim()}
                  </p>
                </div>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={event => {
                    dialogTrigger.current = event.currentTarget;
                    openCustomEndpointDialog(query.trim());
                  }}
                >
                  {uiT('Add custom endpoint', '添加自定义接口')}
                </Button>
              </div>
            )}

            {/* Empty search result (BE1 391: clear Show all + secondary custom endpoint without copying arbitrary text or secrets) */}
            {normalizedQuery &&
              !showUnknownUrlCustomCard &&
              configuredMatches.length === 0 &&
              uncreatedPendingConnects.length === 0 &&
              remainingPresets.length === 0 && (
                <div className="space-y-3 py-2 text-left" role="status">
                  <p className="text-sm font-semibold text-foreground">
                    {uiT('No matching providers', '没有匹配的供应商')}
                  </p>
                  <div className="flex flex-col items-start gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => {
                        setQuery('');
                        requestAnimationFrame(() => searchInputRef.current?.focus());
                      }}
                    >
                      {uiT('Show all', '显示全部')}
                    </Button>
                    <Button
                      ref={customAddTrigger}
                      type="button"
                      variant="ghost"
                      size="sm"
                      className="px-1 text-muted-foreground hover:text-foreground"
                      onClick={event => {
                        dialogTrigger.current = event.currentTarget;
                        openCustomEndpointDialog('');
                      }}
                    >
                      <Plus size={15} aria-hidden="true" />
                      <span>{uiT('Add custom endpoint', '添加自定义接口')}</span>
                    </Button>
                  </div>
                </div>
              )}

            {/* Secondary custom endpoint entry AFTER presets */}
            {!normalizedQuery && (
              <div className="pt-1">
                <Button
                  ref={customAddTrigger}
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="text-muted-foreground hover:text-foreground"
                  onClick={event => {
                    dialogTrigger.current = event.currentTarget;
                    openCustomEndpointDialog('');
                  }}
                >
                  <Plus size={15} aria-hidden="true" />
                  <span>{uiT('Add custom endpoint', '添加自定义接口')}</span>
                </Button>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Delete Provider confirmation dialog */}
      <Dialog open={Boolean(deleteTarget)} onOpenChange={open => { if (!open && !busy) setDeleteTarget(null); }}>
        <DialogContent
          className="niu-modal max-h-[calc(100dvh-2rem)] overflow-y-auto"
          onCloseAutoFocus={event => {
            const target = dialogTrigger.current?.isConnected
              ? dialogTrigger.current
              : customAddTrigger.current;
            if (target?.isConnected) {
              event.preventDefault();
              target.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiF('Delete {0}?', [deleteTarget?.name])}</DialogTitle>
            <DialogDescription>
              {deletionBlocked
                ? uiT(
                    'This Provider has API keys or models and cannot be deleted. Audit history is retained.',
                  )
                : uiT('Deleting the Provider retains its audit history.', '删除供应商后仍保留审计记录。')}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={event => void confirmDeleteProvider(event)} className="space-y-5">
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={() => setDeleteTarget(null)}
              >
                {uiT('Cancel')}
              </Button>
              <Button variant="destructive" disabled={busy || deletionBlocked}>
                {busy ? uiT('Deleting…') : uiT('Delete Provider')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}
