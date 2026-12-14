import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { IconChevronDown as ChevronDown, IconPlus as Plus } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { DialogClose, DialogFooter } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { cachedGet, defaultApiBase, peekCachedGet, connectionProtocolLabel, providerAdapterApiLabels, request, resolveBuiltinBrandSlug, type ProviderAdapter, type ProviderConnection, type ProviderConnectionWrite } from '../api';
import { normalizeApiBase } from '@/features/provider-business/provider-model-actions';

export type ProviderConnectionCreate = { name: string; adapter: ProviderAdapter; api_base: string; api_key: string; enabled: true; create_supplier?: true; supplier_id?: string; access_scope?: 'internal' | 'personal'; personal_organization_id?: string };
export type VendorCreate = ProviderConnectionCreate;

export default function ProviderEditor({ token, initialProviderId, initialSupplierId, providerSlug, connection, vendor, existingConnections = [], operatingMode, organizationId, disabled, onCreate, onSave }: {
  token: string;
  initialProviderId?: string | null;
  initialSupplierId?: string | null;
  providerSlug?: string | null;
  connection?: ProviderConnection | null;
  vendor?: ProviderConnection | null;
  existingConnections?: ProviderConnection[];
  operatingMode?: string;
  organizationId?: string;
  disabled: boolean;
  onCreate: (input: ProviderConnectionCreate) => Promise<void>;
  onSave: (input: ProviderConnectionWrite) => Promise<void>;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const activeConnection = connection ?? vendor ?? null;
  const defaultProviderId = initialProviderId ?? initialSupplierId ?? '';
  const isScopedToProvider = Boolean(defaultProviderId);
  const isCanonicalUuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(defaultProviderId);
  const cachedProviders = token ? peekCachedGet<{ data: Array<{ id: string; slug?: string; name: string }> }>(token, '/api/v1/admin/providers')?.data ?? null : null;
  const [providers, setProviders] = useState<Array<{ id: string; slug?: string; name: string }>>(() => cachedProviders ?? []);
  const [providerId, setProviderId] = useState(defaultProviderId);
  const [providerError, setProviderError] = useState('');
  const [providerLoading, setProviderLoading] = useState(!activeConnection && !isScopedToProvider);
  const [providerRetry, setProviderRetry] = useState(0);
  useEffect(() => {
    if (activeConnection || (isScopedToProvider && isCanonicalUuid && cachedProviders)) return;
    if (isScopedToProvider && isCanonicalUuid && providerSlug) return;
    const controller = new AbortController();
    if (!isScopedToProvider) setProviderLoading(true);
    setProviderError('');
    void request<{ data: Array<{ id: string; slug?: string; name: string }> }>(token, '/api/v1/admin/providers', 'GET', undefined, controller.signal)
      .then(result => { if (!controller.signal.aborted) setProviders(result.data); })
      .catch(() => { if (!controller.signal.aborted && !isScopedToProvider) setProviderError('Provider list could not be loaded.'); })
      .finally(() => { if (!controller.signal.aborted) setProviderLoading(false); });
    return () => controller.abort();
  }, [token, activeConnection?.id, isScopedToProvider, isCanonicalUuid, providerSlug, providerRetry]);
  const selectedProvider = providers.find(provider => provider.id === providerId || provider.slug === providerId);
  const targetSupplierId = selectedProvider?.id ?? providerId;
  const ownershipUnavailable = !activeConnection && !isScopedToProvider && Boolean(providerId) && (providerLoading || Boolean(providerError) || !selectedProvider);

  const scopedConnections = providerId
    ? existingConnections.filter(candidate => {
        const ownerId = candidate.provider?.id ?? candidate.supplier?.id;
        return !ownerId || ownerId === providerId || ownerId === targetSupplierId;
      })
    : [];
  const rawSlug = (
    providerSlug ||
    selectedProvider?.slug ||
    (resolveBuiltinBrandSlug(defaultProviderId) ?? '')
  )
    .trim()
    .toLowerCase();
  const resolvedBrand = resolveBuiltinBrandSlug(rawSlug);
  const resolvedSlug = resolvedBrand ?? rawSlug;
  const compatibleConnections = scopedConnections.filter(candidate =>
    !resolvedBrand || resolvedBrand === 'openrouter' || candidate.adapter !== 'openrouter');
  const inheritedConnection = compatibleConnections.find(candidate => candidate.enabled && candidate.has_credential)
    ?? compatibleConnections[0] ?? null;
  const cachedPresets =
    isScopedToProvider && !activeConnection && token
      ? peekCachedGet<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets')?.data ?? null
      : null;
  const initialPreset = resolvedSlug
    ? cachedPresets?.find(item => item.id.toLowerCase() === resolvedSlug) ?? null
    : null;
  const defaultScopedAdapter: ProviderAdapter =
    inheritedConnection?.adapter ??
    initialPreset?.protocol ??
    (resolvedSlug === 'openrouter' ? 'openrouter' : 'openai');
  const defaultScopedApiBase =
    inheritedConnection?.api_base ??
    initialPreset?.api_base ??
    (isScopedToProvider
      ? resolvedSlug === 'openrouter'
        ? defaultApiBase('openrouter')
        : ''
      : defaultApiBase(defaultScopedAdapter));

  const defaultKeyName = resolvedBrand === 'typesafe' && isScopedToProvider
    ? `TypeSafe ${scopedConnections.length + 1}` : '';
  const userEditedEndpointRef = useRef(false);
  const [name, setName] = useState(activeConnection?.name ?? defaultKeyName);
  const [adapter, setAdapter] = useState<ProviderAdapter>(activeConnection?.adapter ?? defaultScopedAdapter);
  const [apiBase, setApiBase] = useState(activeConnection?.api_base ?? defaultScopedApiBase);
  const keyOnly = isScopedToProvider && resolvedBrand === 'typesafe' && connectionProtocolLabel(apiBase, adapter) === 'System One';
  const [apiKey, setApiKey] = useState('');
  const [collapseEndpoint] = useState(() =>
    !activeConnection &&
    isScopedToProvider &&
    Boolean(defaultScopedApiBase.trim()) &&
    (Boolean(inheritedConnection) || Boolean(initialPreset)),
  );

  useEffect(() => {
    userEditedEndpointRef.current = false;
    setName(activeConnection?.name ?? defaultKeyName);
    setAdapter(activeConnection?.adapter ?? defaultScopedAdapter);
    setApiBase(activeConnection?.api_base ?? defaultScopedApiBase);
    setApiKey('');
  }, [activeConnection?.id, activeConnection?.revision]);

  const inheritedAdapter = inheritedConnection?.adapter;
  const inheritedApiBase = inheritedConnection?.api_base;
  const hasInheritedConnection = Boolean(inheritedConnection);
  const hasInitialPreset = Boolean(initialPreset);

  useEffect(() => {
    if (activeConnection || userEditedEndpointRef.current || !inheritedAdapter || inheritedApiBase === undefined) return;
    setAdapter(inheritedAdapter);
    setApiBase(inheritedApiBase);
  }, [activeConnection, inheritedAdapter, inheritedApiBase]);

  useEffect(() => {
    if (activeConnection || !isScopedToProvider || hasInheritedConnection || !resolvedSlug || hasInitialPreset || !token) return;
    const controller = new AbortController();
    void cachedGet<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets', { signal: controller.signal })
      .then(result => {
        if (controller.signal.aborted || userEditedEndpointRef.current) return;
        const matched = result.data?.find(item => item.id.toLowerCase() === resolvedSlug);
        if (matched) {
          setAdapter(matched.protocol);
          setApiBase(matched.api_base);
        }
      })
      .catch(() => {
        // Preset lookup is an ergonomic prefill only; custom entry remains editable.
      });
    return () => controller.abort();
  }, [activeConnection, isScopedToProvider, hasInheritedConnection, resolvedSlug, hasInitialPreset, token]);

  function changeAdapter(next: ProviderAdapter) {
    userEditedEndpointRef.current = true;
    setApiBase(current => {
      if (!current || current === defaultApiBase(adapter)) {
        return isScopedToProvider && next !== 'openrouter' ? '' : defaultApiBase(next);
      }
      return current;
    });
    setAdapter(next);
  }

  async function save() {
    if (disabled || ownershipUnavailable || !name.trim() || !apiBase.trim()) return;
    if (!activeConnection) {
      if (!apiKey.trim()) return;
      await onCreate({
        name: name.trim(),
        adapter,
        api_base: apiBase.trim(),
        api_key: apiKey.trim(),
        enabled: true,
        ...(targetSupplierId ? { supplier_id: targetSupplierId } : { create_supplier: true }),
        ...(operatingMode === 'internal' && organizationId ? { access_scope: 'internal', personal_organization_id: organizationId } : {}),
      });
      setName('');
      setApiKey('');
      return;
    }
    await onSave({
      name: name.trim(),
      api_base: activeConnection.api_base,
      enabled: activeConnection.enabled,
      ...(apiKey.trim() ? { api_key: apiKey.trim() } : {}),
      expected_revision: activeConnection.revision,
    });
    setApiKey('');
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void save().catch(() => { /* Parent onSave mutate handler records and displays the error. */ });
  }

  const allowOpenRouterAdapter =
    !isScopedToProvider ||
    resolvedSlug === 'openrouter' ||
    activeConnection?.adapter === 'openrouter' ||
    inheritedConnection?.adapter === 'openrouter';

  const matchingActivePoolCount = !activeConnection && targetSupplierId
    ? existingConnections.filter(
        candidate =>
          candidate.enabled &&
          candidate.has_credential &&
          candidate.adapter === adapter &&
          normalizeApiBase(candidate.api_base) === normalizeApiBase(apiBase) &&
          (candidate.provider?.id ?? candidate.supplier?.id ?? targetSupplierId) === targetSupplierId,
      ).length
    : 0;

  const endpointFields = (
    <>
      <div className="space-y-2">
        <Label htmlFor="vendor-adapter">{uiT("API format")}</Label>
        <DropdownMenu>
          <DropdownMenuTrigger asChild><Button id="vendor-adapter" type="button" variant="outline" className="w-full justify-between font-normal" disabled={disabled}>{uiT(providerAdapterApiLabels[adapter])}<ChevronDown size={16} aria-hidden="true" /></Button></DropdownMenuTrigger>
          <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]"><DropdownMenuRadioGroup value={adapter} onValueChange={value => changeAdapter(value as ProviderAdapter)}>
            {allowOpenRouterAdapter && <DropdownMenuRadioItem value="openrouter">{uiT("OpenRouter API")}</DropdownMenuRadioItem>}
            <DropdownMenuRadioItem value="openai">{uiT("OpenAI-compatible API")}</DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="anthropic">{uiT("Anthropic Messages API")}</DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="gemini">{uiT("Google Gemini API")}</DropdownMenuRadioItem>
            <DropdownMenuRadioItem value="ark">{uiT("Ark-compatible API")}</DropdownMenuRadioItem>
          </DropdownMenuRadioGroup></DropdownMenuContent>
        </DropdownMenu>
      </div>
      <div className="space-y-2">
        <Label htmlFor="vendor-api-base">{uiT("API base URL")}</Label>
        <Input id="vendor-api-base" type="url" inputMode="url" value={apiBase} onChange={event => { userEditedEndpointRef.current = true; setApiBase(event.target.value); }} maxLength={2048} autoComplete="url" placeholder={adapter === 'ark' ? 'https://fastrouter.wecitytech.com/doubao/api/v3' : defaultApiBase(adapter)} required disabled={disabled} />
      </div>
    </>
  );

  const compactLayout = Boolean(activeConnection) || collapseEndpoint;

  return <form className="space-y-4" onSubmit={submit}>
      <div className={compactLayout ? 'space-y-4' : 'grid gap-4 sm:grid-cols-2'}>
        {!activeConnection && !isScopedToProvider && <div className="space-y-2">
          <Label htmlFor="vendor-provider">{uiT("Provider")}</Label>
          <DropdownMenu>
            <DropdownMenuTrigger asChild><Button id="vendor-provider" type="button" variant="outline" className="w-full justify-between font-normal" disabled={disabled || providerLoading || Boolean(providerError)}>{providerLoading ? uiT("Loading providers…") : providerId ? selectedProvider?.name ?? uiT("Provider unavailable") : uiT("New provider")}<ChevronDown size={16} /></Button></DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]"><DropdownMenuRadioGroup value={providerId} onValueChange={setProviderId}>
              <DropdownMenuRadioItem value="">{uiT("New provider")}</DropdownMenuRadioItem>
              {providers.map(provider => <DropdownMenuRadioItem key={provider.id} value={provider.id}>{provider.name}</DropdownMenuRadioItem>)}
            </DropdownMenuRadioGroup></DropdownMenuContent>
          </DropdownMenu>
          {providerError && <div role="alert">{uiT(providerError)}<Button type="button" variant="ghost" size="sm" onClick={() => setProviderRetry(value => value + 1)}>{uiT("Retry")}</Button></div>}
        </div>}
        {!keyOnly && <div className="space-y-2">
          <Label htmlFor="vendor-name">{providerId || activeConnection ? uiT("API key name") : uiT("Provider name")}</Label>
          <Input id="vendor-name" autoFocus value={name} onChange={event => setName(event.target.value)} maxLength={100} autoComplete="off" placeholder={uiT("e.g. Primary inference")} required disabled={disabled} />
        </div>}
        {!keyOnly && !compactLayout && endpointFields}
        <div className="space-y-2">
          <Label htmlFor="vendor-api-key">{activeConnection ? uiT("Replace provider API key (optional)") : uiT("Provider API key")}</Label>
          <Input id="vendor-api-key" type="password" value={apiKey} onChange={event => setApiKey(event.target.value)} autoComplete="new-password" spellCheck={false} placeholder={activeConnection ? uiT("Leave blank to keep the current credential") : uiT("Paste a provider key")} required={!activeConnection} disabled={disabled} />
          {activeConnection && apiKey.trim().length > 0 && (
            <p className="text-xs text-muted-foreground">
              {uiT(
                "Rotating the API key on the same endpoint keeps active commercial offers online atomically and clears stale per-model health flags.",
                "在接口地址不变的情况下轮换 API 密钥，会自动保持生效中的商业报价持续在线，并清空旧的单模型健康拦截标记。",
              )}
            </p>
          )}
        </div>
      </div>

      {!keyOnly && !activeConnection && collapseEndpoint && (
        <div className="space-y-2">
          <p className="text-xs text-muted-foreground">
            {uiT(connectionProtocolLabel(apiBase, adapter))} · <span className="font-mono break-all">{apiBase}</span>
          </p>
          <details className="space-y-3">
            <summary className="cursor-pointer text-sm text-muted-foreground">
              {uiT("Endpoint settings", "接口设置")}
            </summary>
            <div className="mt-3 space-y-4">
              {endpointFields}
            </div>
          </details>
        </div>
      )}

      {matchingActivePoolCount > 0 && <p className="text-sm text-muted-foreground">
        {uiF("Joins this endpoint’s key pool ({0} active).", [matchingActivePoolCount])}
      </p>}

      <DialogFooter>
        <DialogClose asChild><Button type="button" variant="outline" disabled={disabled}>{uiT("Cancel")}</Button></DialogClose>
        <Button type="submit" disabled={disabled || ownershipUnavailable || !name.trim() || !apiBase.trim() || (!activeConnection && !apiKey.trim())}>
          {!activeConnection ? <Plus /> : null}{disabled ? uiT("Saving…") : !activeConnection ? providerId ? uiT("Add API key") : uiT("Create provider") : uiT("Save changes")}
        </Button>
      </DialogFooter>
    </form>;
}
