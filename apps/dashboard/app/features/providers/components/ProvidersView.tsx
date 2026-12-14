import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useProviderParams } from '@/shell/provider-route';
import { Link, useSearchParams } from 'react-router';
import { IconDots, IconKey, IconPencil as Pencil, IconServer2 as Router, IconPlus, IconPower, IconRefresh, IconShieldExclamation as ShieldAlert } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Badge } from '@/components/ui/badge';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { pooledConnectionsFor } from '@/features/provider-business/provider-model-actions';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { invalidateForMutation } from '@/lib/query-cache';
import type { AdminSession } from '@/shell/dashboard-context';
import { Button } from '@/components/ui/button';
import { cachedGet, defaultApiBase, peekCachedGet, ProviderRequestError, writeMayHaveCommitted, request, resolveBuiltinBrandSlug, connectionProtocolLabel, type ProviderConnection, type ProviderConnectionWrite } from '../api';
import ProviderEditor, { type ProviderConnectionCreate } from './ProviderEditor';
import CredentialRequestLimit from './CredentialRequestLimit';
import CredentialCooldown from './CredentialCooldown';
import ConnectionModelHealth from './ConnectionModelHealth';

export default function ProvidersView({ token, session, refreshWorkspace, catalogPath: _catalogPath = '/workspaces', providerId: explicitProviderId, providerSlug, fixedConnectionId, organizationId, embedded = false }: {
  catalogPath?: string;
  embedded?: boolean;
  fixedConnectionId?: string;
  organizationId?: string;
  providerId?: string;
  providerSlug?: string;
  token: string;
  session: AdminSession;
  refreshWorkspace: () => Promise<void>;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [search] = useSearchParams();
  const { providerId: routeProviderId, supplierId: routeSupplierId } = useProviderParams();
  const routeScopedId = routeProviderId ?? routeSupplierId;
  const providerId = explicitProviderId ?? routeScopedId ?? search.get('provider') ?? search.get('supplier');
  const resolvedBrand = resolveBuiltinBrandSlug(providerSlug);
  const connectionsPath = '/api/v1/admin/providers/connections' + (providerId ? '?supplier=' + encodeURIComponent(providerId) : '');
  const canManage = Boolean(session.permissions?.platform_admin || (session.kind === 'installation' && session.permissions?.manage_operators !== false));
  const cachedConnections = canManage && token ? peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null : null;
  const initialConnections = cachedConnections && fixedConnectionId ? cachedConnections.filter(connection => connection.id === fixedConnectionId) : cachedConnections;
  const [connections, setConnections] = useState<ProviderConnection[]>(() => initialConnections ?? []);
  const [activeConnectionId, setActiveConnectionId] = useState(() => initialConnections?.[0]?.id ?? '');
  const [loadingConnections, setLoadingConnections] = useState(() => Boolean(canManage && token && !initialConnections));
  const [busy, setBusy] = useState(false);
  const [addingConnection, setAddingConnection] = useState(false);
  const [editMode, setEditMode] = useState<'key' | 'endpoint' | null>(null);
  const [editKeyName, setEditKeyName] = useState('');
  const [editKeySecret, setEditKeySecret] = useState('');
  const [editEndpointBase, setEditEndpointBase] = useState('');
  const [reconnectingConnection, setReconnectingConnection] = useState<ProviderConnection | null>(null);
  const [reconnectApiKey, setReconnectApiKey] = useState('');
  const [disableTarget, setDisableTarget] = useState<ProviderConnection | null>(null);
  const [disconnectTarget, setDisconnectTarget] = useState<ProviderConnection | null>(null);
  const [rateLimitTarget, setRateLimitTarget] = useState<ProviderConnection | null>(null);
  const credentialTrigger = useRef<HTMLButtonElement | null>(null);
  function restoreCredentialFocus(event: Event) {
    if (credentialTrigger.current?.isConnected) {
      event.preventDefault();
      credentialTrigger.current.focus();
    }
  }
  const rateLimitTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const authController = useRef<AbortController | null>(null);
  const authGeneration = useRef(0);
  const busyRef = useRef(false);
  const currentScope = useRef({ activeConnectionId, token, canManage });
  currentScope.current = { activeConnectionId, token, canManage };

  const activeConnection = connections.find(connection => connection.id === activeConnectionId) ?? connections[0] ?? null;
  const editingConnection = editMode !== null;

  function openEditKeyDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setActiveConnectionId(connection.id);
    setEditKeyName(connection.name);
    setEditKeySecret('');
    setEditMode('key');
  }

  function openEditEndpointDialog(connection: ProviderConnection, trigger: HTMLButtonElement | null) {
    credentialTrigger.current = trigger;
    setError('');
    setActiveConnectionId(connection.id);
    setEditEndpointBase(connection.api_base);
    setEditMode('endpoint');
  }

  function closeEditDialog() {
    if (busy) return;
    setEditMode(null);
    setEditKeyName('');
    setEditKeySecret('');
    setEditEndpointBase('');
    setError('');
  }

  const explainError = useCallback((reason: unknown) => {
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
  }, [refreshWorkspace]);

  const reloadConnections = useCallback(async (signal?: AbortSignal, force = false) => {
    if (!canManage || !token) return;
    const controller = authController.current;
    const requestSignal = signal ?? controller?.signal;
    const generation = authGeneration.current;
    if (!requestSignal || requestSignal.aborted) return;
    const result = await cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, { signal: requestSignal, force });
    if (requestSignal.aborted || generation !== authGeneration.current || !currentScope.current.canManage || currentScope.current.token !== token) return;
    const visible = fixedConnectionId ? result.data.filter(connection => connection.id === fixedConnectionId) : result.data;
    setConnections(visible);
    setActiveConnectionId(current => visible.some(connection => connection.id === current) ? current : visible[0]?.id ?? '');
    if (visible.length > 0) setAddingConnection(false);
  }, [canManage, token, connectionsPath, fixedConnectionId]);

  useEffect(() => {
    const generation = ++authGeneration.current;
    authController.current?.abort();
    if (!canManage || !token) {
      setLoadingConnections(false);
      setConnections([]);
      setActiveConnectionId('');
      setAddingConnection(false);
      setEditMode(null);
      setEditKeyName('');
      setEditKeySecret('');
      setEditEndpointBase('');
      busyRef.current = false;
      setBusy(false);
      return;
    }
    const controller = new AbortController();
    authController.current = controller;
    const cachedAll = peekCachedGet<{ data: ProviderConnection[] }>(token, connectionsPath)?.data ?? null;
    const cached = cachedAll && fixedConnectionId ? cachedAll.filter(connection => connection.id === fixedConnectionId) : cachedAll;
    if (cached) {
      setConnections(cached);
      setActiveConnectionId(current => cached.some(connection => connection.id === current) ? current : cached[0]?.id ?? '');
      setLoadingConnections(false);
    } else {
      setLoadingConnections(true);
    }
    setError('');
    void cachedGet<{ data: ProviderConnection[] }>(token, connectionsPath, { signal: controller.signal })
      .then(result => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        const visible = fixedConnectionId ? result.data.filter(connection => connection.id === fixedConnectionId) : result.data;
        setConnections(visible);
        setActiveConnectionId(current => visible.some(connection => connection.id === current) ? current : visible[0]?.id ?? '');
      })
      .catch(reason => {
        if (controller.signal.aborted || generation !== authGeneration.current) return;
        explainError(reason);
      })
      .finally(() => {
        if (!controller.signal.aborted && generation === authGeneration.current) setLoadingConnections(false);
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
    if (!canManage || !token || !providerId || !resolvedBrand || loadingConnections || connections.length > 0) return;
    if (peekCachedGet(token, '/api/v1/admin/providers/presets')) return;
    const controller = new AbortController();
    void cachedGet(token, '/api/v1/admin/providers/presets', { signal: controller.signal }).catch(() => {
      // Preset prefetch is optional ergonomics; ProviderEditor falls back cleanly if unavailable.
    });
    return () => controller.abort();
  }, [canManage, token, providerId, resolvedBrand, loadingConnections, connections.length]);

  const mutate = useCallback(async (action: (signal: AbortSignal, generation: number) => Promise<void>) => {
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
  }, [canManage, explainError]);

  async function createConnection(input: ProviderConnectionCreate) {
    await mutate(async (signal, generation) => {
      let result: { data: ProviderConnection };
      try {
        result = await request<{ data: ProviderConnection }>(token, '/api/v1/admin/providers/connections', 'POST', input, signal);
        if (!result?.data?.id || typeof result.data.id !== 'string') throw new Error('Invalid creation response.');
      } catch (reason) {
        if (signal.aborted || generation !== authGeneration.current) throw reason;
        if (!writeMayHaveCommitted(reason)) throw reason;
        setAddingConnection(false);
        setEditMode(null);
        throw new Error('API key creation could not be confirmed. Refresh the Provider list before creating another key; the previous request may have saved it.');
      }
      if (signal.aborted || generation !== authGeneration.current || !currentScope.current.canManage || currentScope.current.token !== token) return;
      setAddingConnection(false);
      setEditMode(null);
      setActiveConnectionId(result.data.id);
      invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      try {
        await reloadConnections(signal, true);
      } catch {
        throw new Error('API key saved, but the Provider list could not be refreshed. Refresh the list to view it.');
      }
      if (signal.aborted || generation !== authGeneration.current) return;
      if (embedded) {
        try {
          const imported = await request<{ data: { imported: number; discovered: number } }>(token, `/api/v1/admin/providers/connections/${encodeURIComponent(result.data.id)}/import`, 'POST', {}, signal);
          if (signal.aborted || generation !== authGeneration.current) return;
          window.dispatchEvent(new Event('niu:provider-connections-updated'));
          setNotice(`${uiT('API key saved.', '密钥已保存。')} ${uiF('Discovered {0} models · added {1}', [imported.data.discovered, imported.data.imported])}`);
        } catch {
          if (signal.aborted || generation !== authGeneration.current) return;
          setError(uiT('Key saved. Model import was not confirmed. Retry from Models.', '密钥已保存，无法确认导入结果。请在模型区重新导入。'));
        }
      }
      if (!embedded) setNotice('API key saved and enabled.');
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
    });
  }

  async function updateConnection(connectionId: string, input: ProviderConnectionWrite, successMessage: string) {
    await mutate(async (signal, generation) => {
      const result = await request<{ data: ProviderConnection; reauthorized_offers?: number }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}`,
        'PUT',
        input,
        signal,
      );
      if (signal.aborted || generation !== authGeneration.current || currentScope.current.token !== token) return;
      setConnections(previous => previous.map(connection => connection.id === result.data.id ? { ...result.data, provider: connection.provider ?? connection.supplier, supplier: connection.supplier } : connection));
      setEditMode(null);
      setEditKeyName('');
      setEditKeySecret('');
      setEditEndpointBase('');
      setDisableTarget(null);
      setReconnectingConnection(null);
      setReconnectApiKey('');
      invalidateForMutation(token, '/api/v1/admin/providers', 'PUT');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      const preserved = typeof result.reauthorized_offers === 'number' ? result.reauthorized_offers : 0;
      setNotice(
        input.api_key && preserved > 0
          ? uiF('API key rotated · {0} active commercial offer(s) preserved online.', [preserved])
          : successMessage,
      );
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
    });
  }

  async function submitEditKey(event: FormEvent) {
    event.preventDefault();
    if (!activeConnection || !editKeyName.trim()) return;
    await updateConnection(
      activeConnection.id,
      {
        name: editKeyName.trim(),
        api_base: activeConnection.api_base,
        enabled: activeConnection.enabled,
        ...(editKeySecret.trim() ? { api_key: editKeySecret.trim() } : {}),
        expected_revision: activeConnection.revision,
      },
      'API key saved.',
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function submitEditEndpoint(event: FormEvent) {
    event.preventDefault();
    if (!activeConnection || !editEndpointBase.trim()) return;
    await updateConnection(
      activeConnection.id,
      {
        name: activeConnection.name,
        api_base: editEndpointBase.trim(),
        enabled: activeConnection.enabled,
        expected_revision: activeConnection.revision,
      },
      uiT('Endpoint updated.', '接口地址已更新。'),
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function enableDirect(connection: ProviderConnection) {
    await updateConnection(
      connection.id,
      {
        name: connection.name,
        api_base: connection.api_base,
        enabled: true,
        expected_revision: connection.revision,
      },
      'API key enabled.',
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function confirmDisable(connection: ProviderConnection) {
    await updateConnection(
      connection.id,
      {
        name: connection.name,
        api_base: connection.api_base,
        enabled: false,
        expected_revision: connection.revision,
      },
      'API key disabled.',
    ).catch(() => { /* mutate handler records and displays the error. */ });
  }

  async function submitReconnect(event: FormEvent) {
    event.preventDefault();
    if (!reconnectingConnection || !reconnectApiKey.trim()) return;
    await updateConnection(
      reconnectingConnection.id,
      {
        name: reconnectingConnection.name,
        api_base: reconnectingConnection.api_base,
        enabled: true,
        api_key: reconnectApiKey.trim(),
        expected_revision: reconnectingConnection.revision,
      },
      'API key saved and enabled.',
    ).catch(() => { /* mutate handler records and displays the error. */ });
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
      invalidateForMutation(token, '/api/v1/admin/providers/connections', 'POST');
      invalidateForMutation(token, '/api/v1/admin/providers', 'POST');
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
      await reloadConnections(undefined, true);
      setNotice('API key disconnected and credential erased.');
      void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
    } catch (reason) {
      explainError(reason);
      setError(reason instanceof Error && !(reason instanceof TypeError) ? reason.message : 'Could not disconnect this Provider. Nothing was changed. Retry.');
    } finally {
      setBusy(false);
    }
  }

  async function refreshConnections() {
    setError('');
    const generation = authGeneration.current;
    const signal = authController.current?.signal;
    setLoadingConnections(true);
    try { await reloadConnections(undefined, true); } catch (reason) {
      if (!signal?.aborted && generation === authGeneration.current) explainError(reason);
    } finally {
      if (!signal?.aborted && generation === authGeneration.current) setLoadingConnections(false);
    }
  }

  if (!canManage) {
    return <>
      <PageHeader title={uiT("Providers")} />
      <section className="panel vendor-access-denied" role="status">
        <span className="vendor-access-mark"><ShieldAlert size={18} /></span>
        <div><h2>{uiT("Platform administrator access required")}</h2><p>{uiT("Your account does not have permission to manage Providers. Contact a platform administrator if you need access.")}</p></div>
      </section>
    </>;
  }

  const modelsHref = providerId ? `/admin/providers/${encodeURIComponent(providerSlug ?? providerId)}` : '';
  const remainingActiveSiblings = (target: ProviderConnection | null) =>
    target
      ? pooledConnectionsFor(target, connections).filter(
          candidate => candidate.id !== target.id && candidate.enabled && candidate.has_credential,
        ).length
      : 0;
  const disableRemaining = remainingActiveSiblings(disableTarget);
  const disconnectRemaining = remainingActiveSiblings(disconnectTarget);
  const editKeyUnchanged = Boolean(
    activeConnection && editKeyName.trim() === activeConnection.name && !editKeySecret.trim(),
  );
  const editEndpointUnchanged = Boolean(
    activeConnection && editEndpointBase.trim() === activeConnection.api_base,
  );

  return <section className="empty-region min-w-0 space-y-4">
    {embedded ? (
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h2 className="text-[15px] font-semibold">{uiT("API keys", "API 密钥")}</h2>
        </div>
        {!fixedConnectionId && canManage && connections.length > 0 && (
          <div className="flex items-center gap-2">
            <Button type="button" size="icon-sm" variant="ghost" aria-label={uiT("Refresh API keys", "刷新 API 密钥")} title={uiT("Refresh API keys", "刷新 API 密钥")} disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>
              <IconRefresh size={15} className={loadingConnections ? 'animate-spin' : undefined} aria-hidden="true" />
            </Button>
            <Button type="button" size="sm" variant={connections.some(c => c.enabled && c.has_credential) ? 'outline' : 'default'} onClick={event => { credentialTrigger.current = event.currentTarget; setError(''); setAddingConnection(true); }}>
              <IconPlus size={15} aria-hidden="true" />
              <span>{providerId ? uiT("Add API key") : uiT("Add provider")}</span>
            </Button>
          </div>
        )}
      </div>
    ) : (
      <>
        <h2 className="sr-only">{uiT("API keys", "API 密钥")}</h2>
        <PageHeader
          title={uiT("API keys", "API 密钥")}
          action={!fixedConnectionId && canManage && (
            <div className="flex items-center gap-2">
              <Button type="button" size="sm" variant="outline" disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>
                <IconRefresh size={15} aria-hidden="true" />
                <span>{uiT("Refresh")}</span>
              </Button>
              <Button type="button" size="sm" onClick={event => { credentialTrigger.current = event.currentTarget; setError(''); setAddingConnection(true); }}>
                <IconPlus size={15} aria-hidden="true" />
                <span>{providerId ? uiT("Add API key") : uiT("Add provider")}</span>
              </Button>
            </div>
          )}
        />
        <p className="text-sm text-muted-foreground">
          {uiT(
            "Step 1: connect or enable upstream API keys for this Provider. Multiple enabled keys with the same API format and base URL automatically share models, load-balance traffic, and fail over on cooldown, rate limits, or disable.",
            "第一步：连接或启用此供应商的上游 API 密钥。相同 API 格式与接口地址的多个已启用密钥会自动共享模型列表、轮询负载均衡，并在冷却、限流或停用时自动故障切换。",
          )}
        </p>
      </>
    )}
    {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}
    {error && !addingConnection && !editingConnection && !reconnectingConnection && (
      <Alert variant="destructive">
        <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
          <span>{uiT(error)}</span>
          <Button type="button" size="sm" variant="outline" disabled={busy || loadingConnections} onClick={() => void refreshConnections()}>{uiT("Refresh API keys", "刷新密钥")}</Button>
        </AlertDescription>
      </Alert>
    )}

    {loadingConnections ? (
      <section className="rounded-[var(--radius-panel)] bg-card p-5"><FormSectionSkeleton fields={3} label={uiT("Loading API keys…")} /></section>
    ) : connections.length === 0 ? (
      fixedConnectionId ? (
        <Alert variant="destructive"><AlertDescription>{uiT("This connection is unavailable. Return to incidents and refresh before taking action.")}</AlertDescription></Alert>
      ) : (
        <Empty className="min-h-48">
          <EmptyHeader>
            <EmptyMedia variant="icon"><Router size={18} aria-hidden="true" /></EmptyMedia>
            <EmptyTitle>{uiT("API key not configured", "API 密钥未配置")}</EmptyTitle>
            <EmptyDescription>{uiT("Saving the key starts model discovery.", "保存密钥后会尝试获取模型列表。")}</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button type="button" onClick={event => { credentialTrigger.current = event.currentTarget; setAddingConnection(true); }}>{uiT("Configure API key", "配置 API 密钥")}</Button>
          </EmptyContent>
        </Empty>
      )
    ) : (
      <ul className="space-y-3" aria-label={uiT("Provider API keys", "供应商 API 密钥")}>
        {connections.map(connection => {
          const needsKey = !connection.has_credential;
          const legacyAdapter = Boolean(needsKey && resolvedBrand && resolvedBrand !== 'openrouter' && connection.adapter === 'openrouter');
          const isReady = connection.enabled && connection.has_credential;
          const activePoolCount = pooledConnectionsFor(connection, connections).filter(
            candidate => candidate.enabled && candidate.has_credential,
          ).length;
          return (
            <li key={connection.id} className="rounded-[var(--radius-panel)] bg-card p-5 space-y-4">
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div className="flex min-w-0 items-center gap-3">
                  <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
                    <IconKey size={18} />
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="font-semibold break-words">{connection.name}</h2>
                      <Badge variant={isReady ? 'secondary' : 'outline'}>
                        {needsKey ? uiT("API key not configured", "API 密钥未配置") : connection.enabled ? uiT("Enabled") : uiT("Disabled")}
                      </Badge>
                      {isReady && connection.cooling_down && (
                        <Badge variant="destructive">
                          {uiT("Cooling down", "冷却中")}
                        </Badge>
                      )}
                      {isReady && activePoolCount > 1 && (
                        <Badge variant="outline">
                          {uiF("Pooled · {0} active keys", [activePoolCount])}
                        </Badge>
                      )}
                    </div>
                    <p className="mt-0.5 text-xs text-muted-foreground">
                      {uiT(connectionProtocolLabel(connection.api_base, connection.adapter))} · <span className="font-mono break-all">{connection.api_base}</span>
                    </p>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {needsKey ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={event => {
                        credentialTrigger.current = event.currentTarget;
                        setError('');
                        if (legacyAdapter) { setAddingConnection(true); return; }
                        setReconnectApiKey('');
                        setReconnectingConnection(connection);
                      }}
                    >
                      <IconKey size={15} aria-hidden="true" />
                      <span>{legacyAdapter ? uiT("Set up Provider connection", "使用供应商预设配置") : uiT("Enter API key & enable", "配置 API 密钥并启用")}</span>
                    </Button>
                  ) : !connection.enabled ? (
                    <Button
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={() => void enableDirect(connection)}
                    >
                      <IconPower size={15} aria-hidden="true" />
                      <span>{uiT("Enable API key")}</span>
                    </Button>
                  ) : !embedded && modelsHref ? (
                    <Button asChild size="sm">
                      <Link to={modelsHref}>{uiT("Select models", "选择可用模型")}</Link>
                    </Button>
                  ) : null}
                  {!legacyAdapter && <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={event => {
                      if (needsKey) openEditEndpointDialog(connection, event.currentTarget);
                      else openEditKeyDialog(connection, event.currentTarget);
                    }}
                  >
                    <Pencil size={14} aria-hidden="true" />
                    <span>{needsKey ? uiT("Edit endpoint", "修改接口地址") : uiT("Edit key")}</span>
                  </Button>}
                  {(!needsKey || connection.enabled) && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button type="button" variant="ghost" size="icon-sm" disabled={busy}
                          aria-label={uiF("Actions for {0}", [connection.name])}
                          onClick={event => { rateLimitTriggerRef.current = event.currentTarget; }}
                          onFocus={event => { rateLimitTriggerRef.current = event.currentTarget; }}>
                          <IconDots aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {!needsKey && <DropdownMenuItem onSelect={() => setRateLimitTarget(connection)}>
                          {uiT("Limits & health", "限流与健康")}
                        </DropdownMenuItem>}
                        {!needsKey && <DropdownMenuItem onSelect={() => openEditEndpointDialog(connection, rateLimitTriggerRef.current)}>
                          {uiT("Edit endpoint", "修改接口地址")}
                        </DropdownMenuItem>}
                        {isReady && <DropdownMenuItem onSelect={() => { setError(''); setDisableTarget(connection); }}>
                          {uiT("Disable", "停用")}
                        </DropdownMenuItem>}
                        {connection.enabled && <DropdownMenuItem variant="destructive" onSelect={() => { setError(''); setDisconnectTarget(connection); }}>
                          {uiT("Disconnect")}
                        </DropdownMenuItem>}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </div>
              </div>

              {needsKey && (
                <p className="text-sm text-muted-foreground" role="status">
                  {legacyAdapter ? uiT("This saved connection uses another Provider’s API format. Use the Provider preset to configure a new key.", "这条历史连接使用其他供应商的 API 格式。请通过当前供应商预设配置新密钥。") : uiT("API key not configured for this connection. Enter an API key to enable it.", "此连接尚未配置 API 密钥，请填写 API 密钥以启用。")}
                </p>
              )}
            </li>
          );
        })}
      </ul>
    )}

    {/* Rate limit & cooldown modal */}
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
          <DialogTitle>{uiT("Rate limit, cooldown & model health", "限流、冷却与模型健康")}</DialogTitle>
          <DialogDescription>
            {rateLimitTarget?.name} · <span className="font-mono">{rateLimitTarget?.api_base}</span>
          </DialogDescription>
        </DialogHeader>
        {rateLimitTarget && (
          <div className="space-y-3">
            <CredentialRequestLimit withinDialog key={`${token}:${rateLimitTarget.id}`} token={token} vendorId={rateLimitTarget.id} />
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
                void refreshWorkspace().catch(() => { /* Workspace refresh tracks its own catalog/session error state. */ });
              }}
            />
          </div>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => setRateLimitTarget(null)}>{uiT("Close")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Quick reconnect modal for disconnected keys */}
    <Dialog open={Boolean(reconnectingConnection)} onOpenChange={open => { if (!open && !busy) { setReconnectingConnection(null); setReconnectApiKey(''); } }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{uiT("Enter API key & enable", "填写 API 密钥并启用")}</DialogTitle>
          <DialogDescription>
            {providerSlug ?? reconnectingConnection?.name} · {uiT("Credential destination", "密钥发送至")} <span className="font-mono break-all">{reconnectingConnection?.api_base}</span>
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={event => void submitReconnect(event)} className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="reconnect-api-key">{uiT("Provider API key")}</Label>
            <Input
              id="reconnect-api-key"
              type="password"
              autoComplete="new-password"
              required
              autoFocus
              disabled={busy}
              value={reconnectApiKey}
              onChange={event => setReconnectApiKey(event.target.value)}
              placeholder={uiT("Paste a provider key")}
            />
          </div>
          {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={() => { setReconnectingConnection(null); setReconnectApiKey(''); }}>{uiT("Cancel")}</Button>
            <Button type="submit" disabled={busy || !reconnectApiKey.trim()}>{busy ? uiT("Saving…") : uiT("Save & enable", "保存并启用")}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>

    {/* Dedicated Edit key modal (strictly key name + optional key replacement) */}
    <Dialog open={editMode === 'key' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Edit key")}</DialogTitle>
              <DialogDescription>
                {uiT(connectionProtocolLabel(activeConnection.api_base, activeConnection.adapter))} · <span className="font-mono break-all">{activeConnection.api_base}</span>
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={event => void submitEditKey(event)} className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor="edit-key-name">{uiT("API key name")}</Label>
                <Input
                  id="edit-key-name"
                  value={editKeyName}
                  onChange={event => setEditKeyName(event.target.value)}
                  maxLength={100}
                  autoComplete="off"
                  required
                  disabled={busy}
                />
              </div>
              <div className="space-y-2">
                <Label htmlFor="edit-key-secret">{uiT("Replace provider API key (optional)")}</Label>
                <Input
                  id="edit-key-secret"
                  type="password"
                  autoFocus
                  autoComplete="new-password"
                  spellCheck={false}
                  value={editKeySecret}
                  onChange={event => setEditKeySecret(event.target.value)}
                  placeholder={uiT("Leave blank to keep the current credential")}
                  disabled={busy}
                />
                {editKeySecret.trim().length > 0 && (
                  <p className="text-xs text-muted-foreground">
                    {uiT(
                      "Rotating the API key on the same endpoint keeps active commercial offers online atomically and clears stale per-model health flags.",
                      "在接口地址不变的情况下轮换 API 密钥，会自动保持生效中的商业报价持续在线，并清空旧的单模型健康拦截标记。",
                    )}
                  </p>
                )}
              </div>
              {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !editKeyName.trim() || editKeyUnchanged}>
                  {busy ? uiT("Saving…") : uiT("Save changes")}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>

    {/* Dedicated Edit endpoint modal (separated from key editing) */}
    <Dialog open={editMode === 'endpoint' && Boolean(activeConnection)} onOpenChange={open => { if (!open) closeEditDialog(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={restoreCredentialFocus}>
        {activeConnection && (
          <>
            <DialogHeader>
              <DialogTitle>{uiT("Edit endpoint", "修改接口地址")}</DialogTitle>
              <DialogDescription>
                {activeConnection.name} · {uiT(connectionProtocolLabel(activeConnection.api_base, activeConnection.adapter))}
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={event => void submitEditEndpoint(event)} className="space-y-4">
              <div className="space-y-2">
                <Label htmlFor="edit-endpoint-base">{uiT("API base URL")}</Label>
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
                  placeholder={activeConnection.adapter === 'ark' ? 'https://fastrouter.wecitytech.com/doubao/api/v3' : defaultApiBase(activeConnection.adapter)}
                  disabled={busy}
                />
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    "Changing the API base URL invalidates active commercial offers and requires re-authorization.",
                    "修改接口地址将使当前生效的商业报价失效，保存后需重新授权。",
                  )}
                </p>
              </div>
              {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeEditDialog}>{uiT("Cancel")}</Button>
                <Button type="submit" disabled={busy || !editEndpointBase.trim() || editEndpointUnchanged}>
                  {busy ? uiT("Saving…") : uiT("Save changes")}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>

    {/* Add API key / provider modal */}
    <Dialog open={addingConnection} onOpenChange={open => { if (!open && !busy) setAddingConnection(false); }}>
      <DialogContent className={providerId ? "sm:max-w-md" : "sm:max-w-2xl"} onCloseAutoFocus={restoreCredentialFocus}>
        <DialogHeader>
          <DialogTitle>{providerId ? uiT("Add Provider API key") : uiT("Add provider")}</DialogTitle>
          <DialogDescription>{uiT("Saving starts model discovery.", "保存后会尝试获取模型列表。")}</DialogDescription>
        </DialogHeader>
        {error && <p className="text-sm text-destructive" role="alert">{uiT(error)}</p>}
        {addingConnection ? (
          <ProviderEditor
            key="new-vendor"
            token={token}
            initialProviderId={providerId}
            providerSlug={providerSlug}
            connection={null}
            existingConnections={connections}
            operatingMode={session.operating_mode}
            organizationId={organizationId}
            disabled={busy}
            onCreate={createConnection}
            onSave={async () => { /* Create mode does not call onSave. */ }}
          />
        ) : null}
      </DialogContent>
    </Dialog>

    {/* Disable confirmation modal */}
    <Dialog open={Boolean(disableTarget)} onOpenChange={open => { if (!open && !busy) setDisableTarget(null); }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{uiT("Disable this API key?")}</DialogTitle>
          <DialogDescription>
            {disableRemaining > 0
              ? uiF("Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically. The stored API key is kept and can be re-enabled anytime.", [disableRemaining])
              : uiT("This is the last enabled key for this endpoint. Models using it will stop receiving new requests until another key is enabled. The stored API key is kept and can be re-enabled anytime.", "这是此接口地址的最后一个已启用密钥。停用后相关模型将暂停接收新请求，密钥会保留并可随时重新启用。")}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisableTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => disableTarget && void confirmDisable(disableTarget)}>{busy ? uiT("Saving…") : uiT("Disable", "停用")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Disconnect & erase confirmation modal */}
    <Dialog open={Boolean(disconnectTarget)} onOpenChange={open => { if (!open && !busy) setDisconnectTarget(null); }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{uiT("Disconnect this Provider connection?")}</DialogTitle>
          <DialogDescription>
            {disconnectRemaining > 0
              ? uiF("Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically. This key's stored credential will be erased while requests, billing, incidents, and audit history are retained.", [disconnectRemaining])
              : uiT("New requests stop immediately, all model bindings are disabled and the stored credential is erased. In-flight requests may finish. Requests, billing, incidents and audit history are retained.")}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={() => setDisconnectTarget(null)}>{uiT("Cancel")}</Button>
          <Button type="button" variant="destructive" disabled={busy} onClick={() => void retireConnection()}>{busy ? uiT("Disconnecting…") : uiT("Disconnect")}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>;
}
