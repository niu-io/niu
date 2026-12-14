import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { providerPathSegment } from '@/shell/provider-route';
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router';
import { useDashboardContext } from '@/shell/dashboard-context';
import { type ProviderSetup } from './provider-setup';
import ProviderMark from './components/ProviderMark';
import { identifyProvider } from '@/lib/providers';
import {
  matchesProviderOrModelQuery,
  presetFamilyHint,
  providerPreset,
  type ProviderPreset,
} from './provider-presets';
import PresetKeyDialog from './components/PresetKeyDialog';
import PauseKeyDialog from './components/PauseKeyDialog';
import ProviderDiscoveryDialog, {
  resolveProviderDiscoveryPresentation,
  type ProviderDiscoverySummary,
} from './components/ProviderDiscoveryDialog';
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
import { Textarea } from '@/components/ui/textarea';
import { Label } from '@/components/ui/label';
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
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import {
  IconCheck,
  IconChevronDown,
  IconDots as MoreHorizontal,
  IconKey,
  IconPlus as Plus,
  IconSearch,
  IconServer2,
} from '@tabler/icons-react';
import { providerLogoIsMonochrome, providerLogoPresets } from './provider-logos';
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
  writeMayHaveCommitted,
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

export default function ProviderList() {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const { token, refreshWorkspace } = useDashboardContext();
  const navigate = useNavigate();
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
  const [highlightedConnectionId, setHighlightedConnectionId] = useState<string | null>(null);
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
  const [discoveryTarget, setDiscoveryTarget] = useState<{
    provider: ProviderSummary;
    slugOrId: string;
  } | null>(null);

  // Secondary custom provider dialog + delete dialog
  const [dialog, setDialog] = useState<'add' | 'delete' | ''>('');
  const [selected, setSelected] = useState<ProviderSummary | null>(null);
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [website, setWebsite] = useState('');
  const [logo, setLogo] = useState('');
  const [busy, setBusy] = useState(false);

  const dialogTrigger = useRef<HTMLButtonElement | null>(null);
  const customAddTrigger = useRef<HTMLButtonElement | null>(null);
  const actionTriggers = useRef(new Map<string, HTMLButtonElement>());
  const rowRefs = useRef(new Map<string, HTMLLIElement>());
  const duplicateHighlightIdRef = useRef<string | null>(null);

  const scheduleFocusReturn = useCallback((duplicateId?: string | null) => {
    const targetDupId = duplicateId ?? duplicateHighlightIdRef.current;
    const trigger = dialogTrigger.current;
    const apply = () => {
      if (targetDupId) {
        const rowNode = rowRefs.current.get(targetDupId);
        if (rowNode?.isConnected) {
          rowNode.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
          rowNode.focus();
          return;
        }
      }
      if (trigger?.isConnected && !duplicateHighlightIdRef.current) {
        trigger.focus();
      }
    };
    requestAnimationFrame(() => {
      apply();
      requestAnimationFrame(apply);
    });
  }, []);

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

  // Quiet background poll ONLY while a verification job is actively running.
  const hasActiveVerification = useMemo(() => {
    if (pendingConnectJobs.some(j => j.status === 'queued' || j.status === 'running')) {
      return true;
    }
    return (providers ?? []).some(p => (p.keys ?? []).some(isKeyVerifying));
  }, [pendingConnectJobs, providers]);

  useEffect(() => {
    if (!hasActiveVerification || !token) return;
    const timer = window.setInterval(() => {
      setRevision(v => v + 1);
    }, 4500);
    return () => window.clearInterval(timer);
  }, [hasActiveVerification, token]);

  // Scroll to and focus the matching existing row on duplicate detection (screen 06).
  useEffect(() => {
    duplicateHighlightIdRef.current = highlightedConnectionId;
    if (!highlightedConnectionId || !providers?.length) return;
    const focusRow = () => {
      const node = rowRefs.current.get(highlightedConnectionId);
      if (node?.isConnected) {
        node.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
        node.focus();
      }
    };
    focusRow();
    const raf = requestAnimationFrame(focusRow);
    return () => cancelAnimationFrame(raf);
  }, [highlightedConnectionId, providers?.length]);

  function openCustomDialog(action: 'add' | 'delete', provider: ProviderSummary | null = null) {
    setError('');
    setSelected(provider);
    setName(provider?.name ?? '');
    setDescription('');
    setWebsite('');
    setLogo('');
    setDialog(action);
  }

  const deletionBlocked = Boolean(
    selected &&
      ((selected.api_keys ?? 0) > 0 ||
        (selected.models ?? 0) > 0 ||
        (selected.offers ?? 0) > 0 ||
        (selected.members ?? 0) > 0),
  );

  async function saveCustomDialog(event: FormEvent) {
    event.preventDefault();
    if (busy || (dialog === 'delete' && deletionBlocked)) return;
    setBusy(true);
    setError('');
    try {
      const result = await request<{ data?: { id?: string; slug?: string } }>(
        token,
        '/api/v1/admin/providers' + (selected ? '/' + encodeURIComponent(selected.id) : ''),
        dialog === 'delete' ? 'DELETE' : 'POST',
        dialog === 'delete'
          ? undefined
          : {
              name: name.trim(),
              ...(description.trim() && { description: description.trim() }),
              ...(website.trim() && { website_url: website.trim() }),
              ...(logo.trim() && { logo_url: logo.trim() }),
            },
      );
      invalidateForMutation(token, PROVIDERS_PATH, dialog === 'delete' ? 'DELETE' : 'POST');
      if (dialog === 'add') {
        setDialog('');
        window.dispatchEvent(new Event('niu:provider-profile-updated'));
        if (typeof result?.data?.id === 'string' && result.data.id.trim()) {
          navigate('/admin/providers/' + encodeURIComponent(result.data.slug || result.data.id));
        } else {
          setError(
            'Provider was created, but its page could not be opened. Refresh the list to find it before adding another Provider.',
          );
        }
        return;
      }
      setDialog('');
      setRevision(value => value + 1);
    } catch (reason) {
      if (dialog === 'add' && writeMayHaveCommitted(reason)) {
        setDialog('');
        setError(
          'Provider creation could not be confirmed. Refresh the list before adding another Provider; the previous request may have saved it.',
        );
      } else {
        setError(
          dialog === 'delete'
            ? 'This Provider could not be deleted. Providers with API keys or offers must retain their records.'
            : reason instanceof Error
              ? reason.message
              : 'Could not save Provider.',
        );
      }
    } finally {
      setBusy(false);
    }
  }

  function handleConnectComplete(preset: ProviderPreset, result: PresetKeyConnectResponse) {
    const feedback = resolveConnectFeedback(preset.name, result, locale);
    const dupId = feedback.highlightConnectionId ?? null;
    duplicateHighlightIdRef.current = dupId;
    if (dupId) dialogTrigger.current = null;
    setConnectTarget(null);
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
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
    setReplaceTarget(null);
    setBanner(feedback.banner ?? '');
    setActionError(feedback.error ?? '');
    setHighlightedConnectionId(dupId);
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
  const allConfigured = providers ?? [];

  const filteredConfigured = useMemo(() => {
    if (!normalizedQuery) return allConfigured;
    return allConfigured.filter(provider => {
      const matchedPreset = matchPresetForProvider(provider, providerPresets);
      return matchesProviderOrModelQuery(query, {
        id: provider.id,
        name: provider.name,
        slug: provider.slug,
        integrationType: provider.integration_type,
        preset: matchedPreset,
        knownModelNames: provider.known_model_names,
        keyHints: (provider.keys ?? []).map(k => k.credential_hint ?? ''),
      });
    });
  }, [allConfigured, normalizedQuery, providerPresets, query]);

  const uncreatedPendingConnects = useMemo(() => {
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
  }, [pendingConnectJobs, allConfigured, providerPresets, normalizedQuery, query]);

  const remainingPresets = useMemo(() => {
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
      return matchesProviderOrModelQuery(query, {
        id: item.id,
        name: item.name,
        integrationType: item.id,
        preset: item,
      });
    });
  }, [providerPresets, allConfigured, uncreatedPendingConnects, normalizedQuery, query]);

  return (
    <>
      {discoveryTarget && (
        <ProviderDiscoveryDialog
          open
          providerName={discoveryTarget.provider.name}
          providerSlugOrId={discoveryTarget.slugOrId}
          discovery={discoveryTarget.provider.discovery}
          onClose={() => {
            setDiscoveryTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={event => {
            event.preventDefault();
            scheduleFocusReturn();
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
          onCloseAutoFocus={event => {
            event.preventDefault();
            scheduleFocusReturn();
          }}
          onComplete={result => handleConnectComplete(connectTarget.preset, result)}
        />
      )}

      {replaceTarget && (
        <PresetKeyDialog
          key={`replace:${replaceTarget.connection.id}:${replaceTarget.connection.revision}`}
          mode="replace"
          providerName={replaceTarget.provider.name}
          preset={
            replaceTarget.preset &&
            isBuiltinPresetConnection(replaceTarget.connection, replaceTarget.preset.id)
              ? replaceTarget.preset
              : null
          }
          logoUrl={replaceTarget.provider.logo_url}
          connection={replaceTarget.connection}
          fallbackOrdinal={replaceTarget.fallbackOrdinal}
          token={token}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setReplaceTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={event => {
            event.preventDefault();
            scheduleFocusReturn();
          }}
          onComplete={result =>
            handleReplaceComplete(
              replaceTarget.provider.name,
              !replaceTarget.connection.enabled,
              result,
            )
          }
        />
      )}

      {pauseTarget && (
        <PauseKeyDialog
          key={`pause:${pauseTarget.connection.id}:${pauseTarget.connection.revision}`}
          token={token}
          connection={pauseTarget.connection}
          fallbackOrdinal={pauseTarget.fallbackOrdinal}
          onClose={() => {
            duplicateHighlightIdRef.current = null;
            setPauseTarget(null);
            scheduleFocusReturn(null);
          }}
          onCloseAutoFocus={event => {
            event.preventDefault();
            scheduleFocusReturn();
          }}
          onPaused={(_updated, impact) =>
            handlePaused(pauseTarget.connection, pauseTarget.fallbackOrdinal, impact)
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

        {error && !dialog && (
          <div role="alert" className="flex flex-wrap items-center gap-2 text-sm text-destructive">
            <span>{uiT(error)}</span>
            <Button variant="ghost" size="sm" onClick={() => setRevision(value => value + 1)}>
              {uiT('Retry')}
            </Button>
          </div>
        )}

        <div className="relative">
          <IconSearch
            size={16}
            aria-hidden="true"
            className="pointer-events-none absolute left-3.5 top-1/2 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            value={query}
            onChange={event => setQuery(event.target.value)}
            placeholder={uiT('Search providers or models, e.g. Gemini')}
            aria-label={uiT('Search providers or models, e.g. Gemini')}
            className="bg-card pl-10"
          />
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

            {/* Configured Providers */}
            {filteredConfigured.length > 0 && (
              <div className="space-y-4" aria-label={uiT('Configured Providers')}>
                {filteredConfigured.map(provider => {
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

                  return (
                    <section
                      key={provider.id}
                      className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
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
                            <p className="mt-0.5 text-xs text-muted-foreground break-words">
                              {presentation.subtitle}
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
                          ) : (
                            <Button
                              type="button"
                              variant="outline"
                              size="sm"
                              onClick={event => {
                                dialogTrigger.current = event.currentTarget;
                                setDiscoveryTarget({ provider, slugOrId: providerSegment });
                              }}
                            >
                              {presentation.actionLabel}
                            </Button>
                          )}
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
                                  openCustomDialog('delete', provider);
                                }}
                              >
                                {uiT('Delete Provider')}
                              </DropdownMenuItem>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </div>
                      </div>

                      {(providerKeys.length > 0 || providerPendingJobs.length > 0) && (
                        <ul
                          className="divide-y divide-border"
                          aria-label={uiF('Provider API keys for {0}', [provider.name])}
                        >
                          {providerKeys.map((conn, idx) => (
                            <ProviderKeyRow
                              key={conn.id}
                              connection={conn}
                              siblings={providerKeys}
                              providerName={provider.name}
                              providerSlug={provider.slug ?? matchedPreset?.id}
                              fallbackOrdinal={idx + 1}
                              highlighted={highlightedConnectionId === conn.id}
                              busy={resumingId === conn.id}
                              discoveryReceipt={
                                provider.discovery?.receipts?.find(r => r.vendor_id === conn.id) ??
                                null
                              }
                              onOpenDiscoveryResult={trigger => {
                                dialogTrigger.current = trigger;
                                setDiscoveryTarget({ provider, slugOrId: providerSegment });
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
                                  fallbackOrdinal: idx + 1,
                                });
                              }}
                              onPause={(target, trigger) => {
                                dialogTrigger.current = trigger;
                                setPauseTarget({
                                  provider,
                                  connection: target,
                                  fallbackOrdinal: idx + 1,
                                });
                              }}
                              onResume={target => void handleResume(target, idx + 1)}
                            />
                          ))}
                          {providerPendingJobs.map(job => {
                            const started = formatShortClock(job.started_at, locale);
                            return (
                              <li
                                key={`pending-${job.id}`}
                                className="flex items-start gap-3 px-4 py-3.5"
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

                      {matchedPreset ? (
                        <Button
                          type="button"
                          variant="ghost"
                          className="h-auto w-full justify-start rounded-none px-4 py-3 text-sm font-medium text-foreground hover:bg-muted/50"
                          onClick={event => {
                            dialogTrigger.current = event.currentTarget;
                            setConnectTarget({ preset: matchedPreset, providerId: provider.id });
                          }}
                        >
                          <Plus size={15} aria-hidden="true" />
                          <span>{uiT('Add key')}</span>
                        </Button>
                      ) : (
                        <Button
                          asChild
                          variant="ghost"
                          className="h-auto w-full justify-start rounded-none px-4 py-3 text-sm font-medium text-foreground hover:bg-muted/50"
                        >
                          <Link
                            to={detailHref}
                            onMouseEnter={warmProvider}
                            onFocus={warmProvider}
                          >
                            <Plus size={15} aria-hidden="true" />
                            <span>{uiT('Add key')}</span>
                          </Link>
                        </Button>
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
                          {familyHint && familyHint.toLowerCase() !== item.name.toLowerCase() && (
                            <p className="text-xs text-muted-foreground">{familyHint}</p>
                          )}
                        </div>
                      </div>
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={event => {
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

            {/* Empty search result */}
            {normalizedQuery &&
              filteredConfigured.length === 0 &&
              uncreatedPendingConnects.length === 0 &&
              remainingPresets.length === 0 && (
                <Empty className="min-h-32 py-6">
                  <EmptyHeader>
                    <EmptyMedia variant="icon">
                      <IconServer2 size={18} aria-hidden="true" />
                    </EmptyMedia>
                    <EmptyDescription>{uiT('No matching providers or models.')}</EmptyDescription>
                  </EmptyHeader>
                </Empty>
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
                    openCustomDialog('add');
                  }}
                >
                  <Plus size={15} aria-hidden="true" />
                  <span>{uiT('Add custom endpoint')}</span>
                </Button>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Custom Provider creation / deletion dialog (secondary path for non-preset gateways) */}
      <Dialog open={Boolean(dialog)} onOpenChange={open => { if (!open && !busy) setDialog(''); }}>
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
            <DialogTitle>
              {dialog === 'delete'
                ? uiF('Delete {0}?', [selected?.name])
                : uiT('Add custom endpoint')}
            </DialogTitle>
            <DialogDescription>
              {dialog === 'delete'
                ? deletionBlocked
                  ? uiT(
                      'This Provider has API keys or models and cannot be deleted. Audit history is retained.',
                    )
                  : uiT('Deleting the Provider retains its audit history.', '删除供应商后仍保留审计记录。')
                : uiT(
                    'Enter a name to create the Provider. Add an API key on its page.',
                    '填写名称创建供应商，再到供应商页面添加 API 密钥。',
                  )}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={event => void saveCustomDialog(event)} className="space-y-5">
            {dialog !== 'delete' && (
              <fieldset disabled={busy} className="space-y-4">
                <div className="space-y-2">
                  <Label htmlFor="supplier-name">{uiT('Provider name')}</Label>
                  <Input
                    id="supplier-name"
                    autoFocus
                    maxLength={100}
                    required
                    value={name}
                    onChange={event => setName(event.target.value)}
                    placeholder={uiT('e.g. OpenRouter')}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="provider-create-website">{uiT('Website (optional)')}</Label>
                  <Input
                    id="provider-create-website"
                    type="url"
                    maxLength={2048}
                    value={website}
                    onChange={event => setWebsite(event.target.value)}
                    placeholder="https://example.com"
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="provider-create-description">
                    {uiT('Description (optional)')}
                  </Label>
                  <Textarea
                    id="provider-create-description"
                    rows={3}
                    maxLength={2000}
                    value={description}
                    onChange={event => setDescription(event.target.value)}
                    placeholder={uiT('A short description of this Provider.')}
                  />
                </div>
                <div className="space-y-2">
                  <Label htmlFor="provider-create-logo">{uiT('Logo URL (optional)')}</Label>
                  <div className="flex min-w-0 items-center gap-3">
                    <ProviderMark url={logo} />
                    <Input
                      id="provider-create-logo"
                      type="url"
                      maxLength={2048}
                      value={logo}
                      onChange={event => setLogo(event.target.value)}
                      placeholder="https://example.com/logo.png"
                      aria-describedby="provider-create-logo-help"
                    />
                  </div>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button
                        type="button"
                        variant="outline"
                        aria-label={uiT('Choose Provider logo')}
                        disabled={busy}
                      >
                        {providerLogoPresets.find(item => item.url === logo)?.name ??
                          (logo ? uiT('Custom logo') : uiT('Default logo'))}
                        <IconChevronDown aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={logo} onValueChange={setLogo}>
                        <DropdownMenuRadioItem value="">
                          <IconServer2 aria-hidden="true" />
                          {uiT('Default logo')}
                        </DropdownMenuRadioItem>
                        {providerLogoPresets.map(item => (
                          <DropdownMenuRadioItem key={item.name} value={item.url}>
                            <img
                              src={item.src}
                              alt=""
                              className={`size-4 object-contain${providerLogoIsMonochrome(item.url) ? ' dark:invert' : ''}`}
                            />
                            {item.name}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                  <p id="provider-create-logo-help" className="text-sm text-muted-foreground">
                    {uiT(
                      'Choose a preset or enter a public image URL. Leave empty to use the default logo.',
                    )}
                  </p>
                </div>
              </fieldset>
            )}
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
                onClick={() => setDialog('')}
              >
                {uiT('Cancel')}
              </Button>
              <Button
                variant={dialog === 'delete' ? 'destructive' : 'default'}
                disabled={busy || (dialog === 'delete' ? deletionBlocked : !name.trim())}
              >
                {busy
                  ? dialog === 'delete'
                    ? uiT('Deleting…')
                    : uiT('Adding…')
                  : dialog === 'delete'
                    ? uiT('Delete Provider')
                    : uiT('Add Provider')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}
