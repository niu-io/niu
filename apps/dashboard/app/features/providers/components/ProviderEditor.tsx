import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { IconChevronDown as ChevronDown } from "@tabler/icons-react";
import { IconPlus as Plus } from "@tabler/icons-react";
import { IconServer2 as Router } from "@tabler/icons-react";
import { Button } from '@/components/ui/button';
import { DialogClose, DialogFooter } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Checkbox } from '@/components/ui/checkbox';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { cachedGet, defaultApiBase, isBuiltinBrandIntegration, peekCachedGet, providerAdapterApiLabels, request, type ProviderAdapter, type ProviderConnection, type ProviderConnectionWrite } from '../api';
import { normalizeApiBase, pooledConnectionsFor } from '@/features/provider-business/provider-model-actions';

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
    (isBuiltinBrandIntegration(defaultProviderId) ? defaultProviderId : '')
  )
    .trim()
    .toLowerCase();
  const resolvedSlug = rawSlug === 'google-ai-studio' ? 'google' : rawSlug;
  const google = isScopedToProvider && resolvedSlug === 'google';
  const compatibleConnections = scopedConnections.filter(candidate =>
    !isBuiltinBrandIntegration(resolvedSlug) || resolvedSlug === 'openrouter' || candidate.adapter !== 'openrouter');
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
    google ? 'gemini' : inheritedConnection?.adapter ??
    initialPreset?.protocol ??
    (resolvedSlug === 'openrouter' ? 'openrouter' : 'openai');
  const defaultScopedApiBase =
    google ? defaultApiBase('gemini') : inheritedConnection?.api_base ??
    initialPreset?.api_base ??
    (isScopedToProvider
      ? resolvedSlug === 'openrouter'
        ? defaultApiBase('openrouter')
        : ''
      : defaultApiBase(defaultScopedAdapter));

  const userEditedEndpointRef = useRef(false);
  const [name, setName] = useState(activeConnection?.name ?? '');
  const [adapter, setAdapter] = useState<ProviderAdapter>(activeConnection?.adapter ?? defaultScopedAdapter);
  const [apiBase, setApiBase] = useState(activeConnection?.api_base ?? defaultScopedApiBase);
  const [apiKey, setApiKey] = useState('');
  const [enabled, setEnabled] = useState(activeConnection?.enabled ?? true);
  const [confirmDisable, setConfirmDisable] = useState(false);

  useEffect(() => {
    userEditedEndpointRef.current = false;
    setName(activeConnection?.name ?? '');
    setAdapter(activeConnection?.adapter ?? defaultScopedAdapter);
    setApiBase(activeConnection?.api_base ?? defaultScopedApiBase);
    setApiKey('');
    setEnabled(activeConnection?.enabled ?? true);
    setConfirmDisable(false);
  }, [activeConnection?.id, activeConnection?.revision]);

  const inheritedAdapter = inheritedConnection?.adapter;
  const inheritedApiBase = inheritedConnection?.api_base;
  const hasInheritedConnection = Boolean(inheritedConnection);
  const hasInitialPreset = Boolean(initialPreset);

  useEffect(() => {
    if (google || activeConnection || userEditedEndpointRef.current || !inheritedAdapter || inheritedApiBase === undefined) return;
    setAdapter(inheritedAdapter);
    setApiBase(inheritedApiBase);
  }, [google, activeConnection, inheritedAdapter, inheritedApiBase]);

  useEffect(() => {
    if (google || activeConnection || !isScopedToProvider || hasInheritedConnection || !resolvedSlug || hasInitialPreset || !token) return;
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
  }, [google, activeConnection, isScopedToProvider, hasInheritedConnection, resolvedSlug, hasInitialPreset, token]);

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

  const simpleKey = google && adapter === 'gemini' && normalizeApiBase(apiBase) === normalizeApiBase(defaultApiBase('gemini'));
  const keyName = name.trim() || (simpleKey && !activeConnection ? `Google AI Studio ${scopedConnections.length + 1}` : '');

  async function save(nextEnabled = enabled) {
    if (disabled || ownershipUnavailable || !keyName || !apiBase.trim()) return;
    if (!activeConnection) {
      if (!apiKey.trim()) return;
      await onCreate({
        name: keyName,
        adapter,
        api_base: apiBase.trim(),
        api_key: apiKey,
        enabled: true,
        ...(targetSupplierId ? { supplier_id: targetSupplierId } : { create_supplier: true }),
        ...(operatingMode === 'internal' && organizationId ? { access_scope: 'internal', personal_organization_id: organizationId } : {}),
      });
      setName('');
      setApiKey('');
      return;
    }
    await onSave({
      name: keyName,
      api_base: apiBase.trim(),
      enabled: nextEnabled,
      ...(apiKey ? { api_key: apiKey } : {}),
      expected_revision: activeConnection.revision,
    });
    setApiKey('');
    setConfirmDisable(false);
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (activeConnection?.enabled && !enabled) {
      setConfirmDisable(true);
      return;
    }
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
  const remainingActiveSiblings = activeConnection
    ? pooledConnectionsFor(activeConnection, existingConnections).filter(
        candidate => candidate.id !== activeConnection.id && candidate.enabled && candidate.has_credential,
      ).length
    : 0;

  const title = activeConnection ? activeConnection.name : uiT("Configure API access");
  return <section className={'panel vendor-editor' + (activeConnection && activeConnection.enabled ? ' is-enabled' : '')} aria-labelledby={simpleKey ? undefined : "vendor-editor-title"}>
    {!simpleKey && <div className="vendor-editor-heading">
      <span className="vendor-editor-mark"><Router size={18} /></span>
      <div className="vendor-editor-title-copy">
        <p className="eyebrow">{activeConnection ? uiT("API KEY") : uiT("NEW API KEY")}</p>
        <h2 id="vendor-editor-title">{title}</h2>
        <p>{activeConnection ? activeConnection.has_credential ? uiT("Credential stored") : uiT("No credential stored") : uiT("Save the upstream key, then choose the models it supplies.")}</p>
      </div>
      {activeConnection && <span className={'vendor-status-badge' + (activeConnection.enabled ? ' is-enabled' : '')}>{activeConnection.enabled ? uiT("Enabled") : uiT("Disabled")}</span>}
    </div>}

    <form className="vendor-editor-form" onSubmit={submit}>
      <div className={simpleKey ? "space-y-3" : "vendor-editor-fields"}>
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
        {!simpleKey && <>
        <div className="space-y-2">
          <Label htmlFor="vendor-name">{providerId || activeConnection ? uiT("API key name") : uiT("Provider name")}</Label>
          <Input id="vendor-name" value={name} onChange={event => setName(event.target.value)} maxLength={100} autoComplete="off" placeholder={uiT("e.g. Primary inference")} required disabled={disabled} />
        </div>
        <div className="space-y-2">
          <Label htmlFor="vendor-adapter">{uiT("API format")}</Label>
          <DropdownMenu>
            <DropdownMenuTrigger asChild><Button id="vendor-adapter" type="button" variant="outline" className="w-full justify-between font-normal" disabled={disabled || Boolean(activeConnection)}>{uiT(providerAdapterApiLabels[adapter])}<ChevronDown size={16} aria-hidden="true" /></Button></DropdownMenuTrigger>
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
        </>}
        <div className="space-y-2">
          <Label htmlFor="vendor-api-key">{activeConnection ? simpleKey ? uiT("New API key", "新密钥") : uiT("Replace provider API key (optional)") : uiT("Provider API key")}</Label>
          <Input id="vendor-api-key" autoFocus={simpleKey} type="password" value={apiKey} onChange={event => setApiKey(event.target.value)} autoComplete="new-password" spellCheck={false} placeholder={activeConnection && !simpleKey ? uiT("Leave blank to keep the current credential") : uiT("Paste a provider key")} required={!activeConnection || simpleKey} disabled={disabled} />
          {activeConnection && apiKey.trim().length > 0 && (
            <p className="text-xs text-muted-foreground">
              {normalizeApiBase(apiBase) === normalizeApiBase(activeConnection.api_base)
                ? uiT(
                    "Saving replaces the stored key for this connection.",
                    "保存后将替换此连接的原密钥。",
                  )
                : uiT(
                    "Changing the API base URL invalidates active commercial offers and requires re-authorization.",
                    "修改接口地址将使当前生效的商业报价失效，保存后需重新授权。",
                  )}
            </p>
          )}
        </div>
      </div>

      {matchingActivePoolCount > 0 && <p className="text-sm text-muted-foreground">
        {uiF("Joins this endpoint’s key pool ({0} active).", [matchingActivePoolCount])}
      </p>}

      {activeConnection && !simpleKey && <label className="vendor-enabled-toggle">
        <Checkbox checked={enabled} disabled={disabled} onCheckedChange={value => { setEnabled(value === true); setConfirmDisable(false); }} />
        <span><strong>{uiT("Enabled for inference")}</strong><small>{uiT("Disabled keys stay available for audit and can be enabled again.")}</small></span>
      </label>}

      {confirmDisable && <div className="vendor-confirm-disable" role="alertdialog" aria-labelledby="vendor-disable-title">
        <div>
          <strong id="vendor-disable-title">{uiT("Disable this API key?")}</strong>
          <p>
            {remainingActiveSiblings > 0
              ? uiF("Other enabled API keys on this endpoint ({0} remaining) will continue serving traffic automatically.", [remainingActiveSiblings])
              : uiT("Models mapped to this key will stop receiving new requests.")}
          </p>
        </div>
        <div className="vendor-confirm-actions">
          <Button type="button" variant="ghost" size="sm" disabled={disabled} onClick={() => setConfirmDisable(false)}>{uiT("Keep enabled")}</Button>
          <Button type="button" variant="destructive" size="sm" disabled={disabled} onClick={() => void save(false).catch(() => { /* Parent onSave mutate handler records and displays the error. */ })}>{disabled ? uiT("Saving…") : uiT("Confirm disable")}</Button>
        </div>
      </div>}

      <DialogFooter className="mt-4">
        <DialogClose asChild><Button type="button" variant="outline" disabled={disabled}>{uiT("Cancel")}</Button></DialogClose>
        <Button type="submit" disabled={disabled || ownershipUnavailable || !keyName || !apiBase.trim() || ((!activeConnection || simpleKey) && !apiKey.trim())}>
          {!activeConnection ? <Plus /> : null}{disabled ? uiT("Saving…") : !activeConnection ? providerId ? uiT("Add API key") : uiT("Create provider") : !activeConnection.enabled && enabled ? uiT("Enable API key") : activeConnection.enabled && !enabled ? uiT("Review disable") : uiT("Save changes")}
        </Button>
      </DialogFooter>
    </form>
  </section>;
}
