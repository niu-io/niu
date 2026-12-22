import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { useProbeBudget } from '@/features/providers/use-probe-budget';
import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { providerPathSegment } from '@/shell/provider-route';
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';
import { useDashboardContext } from '@/shell/dashboard-context';
import { providerAvailability, replacementHref, type ProviderSetup } from './provider-setup';
import ProviderMark from './components/ProviderMark';
import { identifyProvider } from '@/lib/providers';
import { matchesProviderPresetQuery, providerPreset, type ProviderPreset } from './provider-presets';
import ProviderConnectDialog from './components/ProviderConnectDialog';
import { Badge } from '@/components/ui/badge';
import { Checkbox } from '@/components/ui/checkbox';
import PageHeader from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { Label } from '@/components/ui/label';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription, DialogFooter } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem, DropdownMenuRadioGroup, DropdownMenuRadioItem } from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader } from '@/components/ui/empty';
import { IconDots as MoreHorizontal, IconPlus as Plus, IconChevronDown, IconServer2 } from '@tabler/icons-react';
import { providerLogoPresets, providerLogoIsMonochrome } from './provider-logos';
import { TableSkeleton } from '@/components/PageSkeletons';
import { fetchQuery, invalidateForMutation, peekQuery } from '@/lib/query-cache';
import { prefetchRouteIntent } from '@/shell/prefetch';
import { cachedGet, type ProviderConnection, prefetchGet, providerAdapterApiLabels, request, writeMayHaveCommitted, type OnboardProviderCredentialResult, type ProviderAdapter } from './api';

type ProviderSummary = ProviderSetup & { id: string; slug?: string; name: string; logo_url?: string; api_keys?: number; models?: number; members?: number };
const PROVIDERS_PATH = '/api/v1/admin/providers';

const PRESET_PRIORITY: Record<string, number> = {
  google: 0,
  deepseek: 1,
  typesafe: 2,
  openrouter: 3,
  openai: 4,
  anthropic: 5,
};

function sortPresetsGoogleFirst(items: ProviderPreset[]): ProviderPreset[] {
  return [...items].sort((a, b) => {
    const pa = PRESET_PRIORITY[a.id] ?? 99;
    const pb = PRESET_PRIORITY[b.id] ?? 99;
    if (pa !== pb) return pa - pb;
    return a.name.localeCompare(b.name);
  });
}

export default function ProviderList() {
  const { t: uiT, format: uiF } = useUILocale();
  const { token } = useDashboardContext();
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const scope = token || 'public';
  const initialProviders = token ? peekQuery<{ data: ProviderSummary[] }>(scope, PROVIDERS_PATH)?.data ?? null : null;
  const [providers, setProviders] = useState<ProviderSummary[] | null>(initialProviders);
  const [loading, setLoading] = useState(() => Boolean(token && !initialProviders));
  const [error, setError] = useState('');
  const [revision, setRevision] = useState(0);
  const lastRevision = useRef(0);
  const [replacements, setReplacements] = useState<Map<string, string[]> | null>(new Map());
  useEffect(() => {
    setReplacements(new Map());
    if (!token) return;
    const controller = new AbortController();
    const { signal } = controller;
    void cachedGet<{ data: ProviderConnection[] }>(token, '/api/v1/admin/providers/connections', { signal, freshMs: 15_000, force: revision > 0 })
      .then(({data}) => {
        if (signal.aborted) return;
        const pending = new Map<string, string[]>();
        for (const connection of data) {
          const id = (connection.provider ?? connection.supplier)?.id;
          if (!id || !connection.rotation_pending || connection.owner_funded || connection.access_scope === 'personal') continue;
          const labels = pending.get(id) ?? [];
          labels.push(connection.identity?.short_label ?? '');
          pending.set(id, labels);
        }
        setReplacements(pending);
      })
      .catch(() => {if (!signal.aborted) setReplacements(null);});
    return () => controller.abort();
  }, [token, revision]);
  const cachedPresets = token ? peekQuery<{ data: ProviderServiceDescriptor[] }>(scope, '/api/v1/admin/providers/presets')?.data ?? null : null;
  const [providerPresets, setProviderPresets] = useState<ProviderPreset[]>(() => (cachedPresets ? sortPresetsGoogleFirst(cachedPresets.map(providerPreset)) : []));
  const [presetError, setPresetError] = useState('');
  const [presetsLoading, setPresetsLoading] = useState(() => !cachedPresets);
  const [connected,setConnected]=useState<OnboardProviderCredentialResult>();
  const [preset, setPreset] = useState<ProviderPreset | null>(null);
  const [presetQuery, setPresetQuery] = useState('');
  const [dialog, setDialog] = useState<'add' | 'delete' | ''>('');
  const [selected, setSelected] = useState<ProviderSummary | null>(null);
  const [name, setName] = useState('');
  const [customAdapter, setCustomAdapter] = useState<ProviderAdapter>('openai');
  const [customApiBase, setCustomApiBase] = useState('');
  const { probeCurrency, capLabel, capNanos, resetBudget, connectionBudget, reviewFirst, reviewNotice } = useProbeBudget(customApiBase);
  const [profileOnly, setProfileOnly] = useState(false);
  function resetConsent() {
    setCustomProbeAuthorized(false);
    setCustomPublishAtCost(false);
  }
  const [customApiKey, setCustomApiKey] = useState('');
  const [customProbeAuthorized, setCustomProbeAuthorized] = useState(false);
  const [customPublishAtCost, setCustomPublishAtCost] = useState(false);
  const [description, setDescription] = useState('');
  const [website, setWebsite] = useState('');
  const [logo, setLogo] = useState('');
  const [busy, setBusy] = useState(false);
  const addTrigger = useRef<HTMLButtonElement | null>(null);
  const dialogTrigger = useRef<HTMLButtonElement | null>(null);
  const actionTriggers = useRef(new Map<string, HTMLButtonElement>());
  const customIdempotencyKeyRef = useRef<string>(
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`,
  );

  useEffect(() => {
    const controller = new AbortController();
    const force = lastRevision.current !== revision;
    lastRevision.current = revision;
    const cached = token ? peekQuery<{ data: ProviderSummary[] }>(scope, PROVIDERS_PATH)?.data ?? null : null;
    if (cached && !force) {
      setProviders(cached);
      setLoading(false);
    } else if (!cached) {
      setLoading(true);
    }
    setError('');
    void fetchQuery<{ data: ProviderSummary[] }>(
      scope,
      PROVIDERS_PATH,
      signal => request<{ data: ProviderSummary[] }>(token, PROVIDERS_PATH, 'GET', undefined, signal),
      { signal: controller.signal, force, awaitRevalidate: true },
    )
      .then(result => { if (!controller.signal.aborted) setProviders(result.data); })
      .catch(reason => { if (!controller.signal.aborted) setError(reason.message); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [scope, token, revision]);

  useEffect(() => {
    const controller = new AbortController();
    const cached = token ? peekQuery<{ data: ProviderServiceDescriptor[] }>(scope, '/api/v1/admin/providers/presets')?.data ?? null : null;
    if (cached) {
      setProviderPresets(sortPresetsGoogleFirst(cached.map(providerPreset)));
      setPresetsLoading(false);
    } else {
      setPresetsLoading(true);
    }
    setPresetError('');
    void fetchQuery<{ data: ProviderServiceDescriptor[] }>(
      scope,
      '/api/v1/admin/providers/presets',
      signal => request<{ data: ProviderServiceDescriptor[] }>(token, '/api/v1/admin/providers/presets', 'GET', undefined, signal),
      { signal: controller.signal, freshMs: 5 * 60_000, force: revision > 0, awaitRevalidate: true },
    )
      .then(result => {
        if (!controller.signal.aborted) {
          setProviderPresets(sortPresetsGoogleFirst(result.data.map(providerPreset)));
        }
      })
      .catch(reason => {
        if (!controller.signal.aborted) {
          setPresetError(reason instanceof Error ? reason.message : 'Could not load Provider presets.');
        }
      })
      .finally(() => { if (!controller.signal.aborted) setPresetsLoading(false); });
    return () => controller.abort();
  }, [scope, token, revision]);

  // Support deep link `/admin/providers?connect=google` to open the preset onboarding dialog directly.
  const requestedConnect = searchParams.get('connect')?.trim().toLowerCase() ?? '';
  useEffect(() => {
    if (!requestedConnect || !providerPresets.length || preset) return;
    const matched = providerPresets.find(item => item.id.toLowerCase() === requestedConnect);
    if (matched) {
      setPreset(matched);
      const next = new URLSearchParams(searchParams);
      next.delete('connect');
      setSearchParams(next, { replace: true });
    }
  }, [requestedConnect, providerPresets, preset, searchParams, setSearchParams]);

  function open(action: typeof dialog, provider: ProviderSummary | null = null) {
    setError(''); setSelected(provider); setName(provider?.name ?? '');
    setCustomAdapter('openai'); setCustomApiBase(''); setCustomApiKey('');
    customIdempotencyKeyRef.current = typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
    resetBudget(); resetConsent(); setProfileOnly(false);
    setDescription(''); setWebsite(''); setLogo(''); setDialog(action);
  }

  const deletionBlocked = Boolean(selected && ((selected.api_keys ?? 0) > 0 || (selected.models ?? 0) > 0 || (selected.offers ?? 0) > 0 || (selected.members ?? 0) > 0));

  async function save(event: FormEvent) {
    event.preventDefault(); if (busy || (dialog === 'delete' && deletionBlocked)) return;
    setBusy(true); setError('');
    try {
      if (dialog === 'add' && !profileOnly) {
        if (!customApiBase.trim() || !customApiKey.trim()) return;
        const authorized = !reviewFirst && customProbeAuthorized;
        const autoPublish = authorized && customPublishAtCost;
        const onboarded = await request<{ data: OnboardProviderCredentialResult }>(
          token,
          '/api/v1/admin/providers/connections/onboard',
          'POST',
          {
            name: name.trim() || new URL(customApiBase.trim()).hostname,
            adapter: customAdapter,
            api_base: customApiBase.trim(),
            api_key: customApiKey.trim(),
            probe_budget_authorized: authorized,
            probe_budget_currency: probeCurrency,
            probe_budget_cap_nanos: authorized ? capNanos : 0,
            auto_publish_standard_price: autoPublish,
            retail_publication_consent: autoPublish,
            idempotency_key: customIdempotencyKeyRef.current,
          },
        );
        invalidateForMutation(token, PROVIDERS_PATH, 'POST');
        setDialog('');
        setCustomApiKey('');
        window.dispatchEvent(new Event('niu:provider-profile-updated'));
        window.dispatchEvent(new Event('niu:provider-connections-updated'));
        setConnected(onboarded.data);
        setRevision(value => value + 1);
        return;
      }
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
          setError('Provider was created, but its page could not be opened. Refresh the list to find it before adding another Provider.');
        }
        return;
      }
      setDialog(''); setRevision(value => value + 1);
    } catch (reason) {
      if (dialog === 'add' && writeMayHaveCommitted(reason)) {
        setDialog('');
        setCustomApiKey('');
        setError('Provider creation could not be confirmed. Refresh the list before adding another Provider; the previous request may have saved it.');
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

  const visible = providers ?? [];
  const filteredConfigured = useMemo(() => {
    const q = presetQuery.trim().toLowerCase();
    if (!q) return visible;
    return visible.filter(p => p.name.toLowerCase().includes(q) || (p.slug ?? '').toLowerCase().includes(q));
  }, [visible, presetQuery]);

  const availablePresets = useMemo(
    () =>
      providerPresets.filter(
        item =>
          !visible.some(
            p =>
              p.slug?.toLowerCase() === item.id ||
              identifyProvider(p.slug ?? '')?.id === item.id ||
              p.name.toLowerCase() === item.name.toLowerCase() ||
              identifyProvider(p.name)?.id === item.id,
          ) && matchesProviderPresetQuery(item, presetQuery),
      ),
    [providerPresets, visible, presetQuery],
  );

  const modelFamily = (item: ProviderPreset) => {
    if (item.id === 'openrouter') return uiT('Multi-model router', '多模型聚合');
    if (item.id === 'volcengine') return uiT('Doubao / Ark', '豆包 / 方舟');
    if (item.modelFamily && item.name.toLowerCase().includes(item.modelFamily.toLowerCase())) return '';
    return item.modelFamily;
  };
  return (
    <>
      {(preset || connected) && (
        <ProviderConnectDialog
          key={preset?.id ?? connected?.vendor.id}
          preset={preset ?? undefined}
          initialResult={connected}
          onCloseAutoFocus={event => {
            const target = dialogTrigger.current?.isConnected ? dialogTrigger.current : addTrigger.current;
            if (target?.isConnected) { event.preventDefault(); target.focus(); }
          }}
          onClose={() => { setPreset(null);setConnected(undefined); }}
          onSaved={() => {
            invalidateForMutation(token, PROVIDERS_PATH, 'POST');
            setRevision(value => value + 1);
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
          }}
        />
      )}

      <PageHeader
        title={uiT('Providers')}
        action={
          <Button
            ref={addTrigger}
            variant="outline"
            size="sm"
            onClick={event => { dialogTrigger.current = event.currentTarget; open('add'); }}
          >
            <Plus className="size-4" aria-hidden="true" />
            <span>{uiT('Custom provider', '自定义接入')}</span>
          </Button>
        }
      />

      <div className="space-y-7 pb-6">
        {/* Search first — clean unified discovery bar, zero placeholder slabs */}
        <div className="flex flex-wrap items-center gap-3">
          <Input
            type="search"
            value={presetQuery}
            onChange={event => setPresetQuery(event.target.value)}
            placeholder={uiT('Provider or model name', '输入供应商或模型名称')}
            aria-label={uiT('Search Providers', '搜索供应商')}
            className="min-w-0 flex-1 basis-48"
          />
          <Button asChild variant={presetQuery.trim() ? 'outline' : 'ghost'}>
            <Link to={`/admin/routing?${new URLSearchParams({q:presetQuery.trim()})}`}>
              {presetQuery.trim() ? uiT('Search models', '用此名称查模型') : uiT('Find a model', '按模型找渠道')}
            </Link>
          </Button>
        </div>

        {!replacements && !error && visible.length > 0 && (
          <p role="alert" className="flex flex-wrap items-center gap-2 text-sm">
            {uiT('Could not check pending key replacements.', '暂时无法核对换钥进度。')}
            <Button variant="outline" size="sm" onClick={() => setRevision(value=>value+1)}>{uiT('Retry')}</Button>
          </p>
        )}
        {error && !dialog && (
          <p role="alert" className="flex items-center gap-2 text-sm text-destructive">
            <span>{uiT(error)}</span>
            <Button variant="ghost" size="sm" onClick={() => setRevision(value => value + 1)}>{uiT('Retry')}</Button>
          </p>
        )}

        {loading ? (
          <TableSkeleton columns={3} rows={5} label={uiT('Loading Providers…')} />
        ) : (
          <>
            {/* Connected providers section (only shown when at least one exists; zero empty box!) */}
            {visible.length > 0 && (
              <section aria-labelledby="configured-providers-title" className="space-y-2.5">
                <h2 id="configured-providers-title" className="text-sm font-medium text-muted-foreground">
                  {uiT('My providers', '我的供应商')}
                </h2>
                {filteredConfigured.length === 0 ? (
                  <p className="text-sm text-muted-foreground">{uiT('No provider by that name. Use Search models to look up a model ID.', '没有同名供应商。若输入的是型号，请点“用此名称查模型”。')}</p>
                ) : (
                  <ul
                    className="grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3 min-[1800px]:grid-cols-4"
                    aria-label={uiT('Configured Providers')}
                  >
                    {filteredConfigured.map(provider => {
                      const availability = providerAvailability(provider);
                      const warmProvider = () => {
                        prefetchRouteIntent('providers');
                        if (token) prefetchGet(token, `/api/v1/admin/providers/${encodeURIComponent(provider.id)}`);
                      };
                      const waiting = replacements?.get(provider.id) ?? [];
                      const activeCount = provider.ready_offers ?? 0;
                      const blockedCount = provider.isolated_offers ?? 0;
                      const detailHref = '/admin/providers/' + encodeURIComponent(providerPathSegment(provider));
                      return (
                        <li
                          key={provider.id}
                          className="group/row flex min-w-0 cursor-pointer flex-col gap-3 rounded-xl border border-border/75 bg-card p-4 transition-colors hover:border-foreground/20 hover:bg-muted/35"
                          onClick={event => {
                            if (shouldIgnoreRowNavigation(event)) return;
                            void navigate(detailHref);
                          }}
                        >
                          <div className="flex min-w-0 items-start justify-between gap-2">
                            <div className="flex min-w-0 flex-1 items-center gap-3">
                              <ProviderMark
                                url={provider.logo_url}
                                preset={providerPresets.find(
                                  item =>
                                    item.name.toLowerCase() === provider.name.toLowerCase() ||
                                    item.id === identifyProvider(provider.name)?.id,
                                )}
                              />
                              <div className="min-w-0">
                                <Link
                                  className="block truncate font-medium text-foreground group-hover/row:underline underline-offset-4 hover:underline"
                                  to={detailHref}
                                  onMouseEnter={warmProvider}
                                  onFocus={warmProvider}
                                >
                                  {provider.name}
                                </Link>
                                <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
                                  <span>
                                    {availability.usable
                                      ? uiT(`${activeCount} ready`, `${activeCount} 个模型可用`)
                                      : availability.isolated
                                        ? (provider.isolated_offers ?? 0) === 1
                                          ? uiT('1 model isolated by upstream errors', '1 个模型因上游异常隔离')
                                          : uiT(`${provider.isolated_offers ?? 0} models isolated by upstream errors`, `${provider.isolated_offers ?? 0} 个模型因上游异常隔离`)
                                        : uiT(availability.detail)}
                                  </span>
                                  {availability.usable && blockedCount > 0 && (
                                    <Link className="text-amber-800 underline underline-offset-4 dark:text-amber-300" to={`${detailHref}/models?status=review`}>
                                      {uiT(`${blockedCount} isolated`, `${blockedCount} 个受阻`)}
                                    </Link>
                                  )}
                                </p>
                              </div>
                            </div>
                            <DropdownMenu>
                              <DropdownMenuTrigger asChild>
                                <Button
                                  variant="ghost"
                                  size="icon-sm"
                                  className="-mr-1 -mt-1 shrink-0"
                                  ref={node => {
                                    if (node) actionTriggers.current.set(provider.id, node);
                                    else actionTriggers.current.delete(provider.id);
                                  }}
                                  onClick={event => { dialogTrigger.current = event.currentTarget; }}
                                  onFocus={event => { dialogTrigger.current = event.currentTarget; }}
                                  aria-label={uiF('Actions for {0}', [provider.name])}
                                >
                                  <MoreHorizontal />
                                </Button>
                              </DropdownMenuTrigger>
                              <DropdownMenuContent align="end">
                                <DropdownMenuItem asChild>
                                  <Link to={`${detailHref}/keys`} onMouseEnter={warmProvider} onFocus={warmProvider}>
                                    {uiT('Keys and health', '密钥与健康')}
                                  </Link>
                                </DropdownMenuItem>
                                <DropdownMenuItem asChild>
                                  <Link to={`${detailHref}/settings`}>
                                    {uiT('Provider settings', '供应商设置')}
                                  </Link>
                                </DropdownMenuItem>
                                <DropdownMenuItem asChild>
                                  <Link to={`${detailHref}/usage`} onMouseEnter={warmProvider} onFocus={warmProvider}>
                                    {uiT('Usage & Billing', '用量与结算')}
                                  </Link>
                                </DropdownMenuItem>
                                <DropdownMenuItem
                                  variant="destructive"
                                  onSelect={() => {
                                    dialogTrigger.current = actionTriggers.current.get(provider.id) ?? null;
                                    open('delete', provider);
                                  }}
                                >
                                  {uiT('Delete Provider')}
                                </DropdownMenuItem>
                              </DropdownMenuContent>
                            </DropdownMenu>
                          </div>
                          {waiting.length > 0 && provider.slug && (
                            <Link className="inline-block text-xs font-medium text-amber-800 underline underline-offset-4 dark:text-amber-300"
                              to={replacementHref(provider.slug, waiting.length === 1 ? waiting[0] : null)}>
                              {waiting.length === 1
                                ? uiT(waiting[0] ? `Review replacement · ${waiting[0]}` : 'Review key replacement', waiting[0] ? `查看待处理的换钥 · ${waiting[0]}` : '查看待处理的换钥')
                                : uiT(`Review ${waiting.length} key replacements`, `查看 ${waiting.length} 项待处理的换钥`)}
                            </Link>
                          )}
                          <div className="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border/50 pt-3">
                            {!availability.usable && (
                              <Badge variant={availability.isolated ? 'destructive' : 'outline'}>
                                {availability.isolated ? uiT('Upstream isolated', '上游隔离待验证') : uiT(availability.label)}
                              </Badge>
                            )}
                            <Button
                              className="ml-auto"
                              asChild={availability.section !== 'refresh'}
                              onClick={availability.section === 'refresh' ? () => setRevision(value => value + 1) : undefined}
                              variant="outline"
                              size="sm"
                            >
                              {availability.section === 'refresh' ? (
                                uiT(availability.action)
                              ) : (
                                <Link
                                  to={
                                    detailHref +
                                    (!provider.enabled_api_keys || availability.isolated ? '/keys' :
                                    (availability.section === 'config' || availability.section === 'models'
                                      ? ''
                                      : '/' + availability.section))
                                  }
                                  onMouseEnter={warmProvider}
                                  onFocus={warmProvider}
                                >
                                  {availability.usable ? uiT('Manage models','管理模型') : uiT(availability.action)}
                                </Link>
                              )}
                            </Button>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            )}

            {/* Available Providers directory: Google AI Studio FIRST, hairline-separated rows */}
            <section aria-labelledby="provider-presets-title" className="space-y-2.5">
              <h2 id="provider-presets-title" className="text-sm font-medium text-muted-foreground">
                {uiT('Available Providers')}
              </h2>
              {presetError && (
                <p role="alert" className="flex items-center gap-2 text-sm text-destructive">
                  <span>{uiT(presetError)}</span>
                  <Button variant="ghost" size="sm" onClick={() => setRevision(value => value + 1)}>{uiT('Retry')}</Button>
                </p>
              )}
              {presetsLoading ? (
                <TableSkeleton columns={2} rows={5} label={uiT('Loading Providers…')} />
              ) : availablePresets.length === 0 && presetQuery.trim() ? (
                <Empty className="min-h-20 py-4">
                  <EmptyHeader>
                    <EmptyDescription>{uiT('No matching Providers found.', '未找到匹配的供应商。')}</EmptyDescription>
                  </EmptyHeader>
                </Empty>
              ) : (
                <ul
                  className="grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3 min-[1800px]:grid-cols-4"
                  aria-label={uiT('Available Providers')}
                >
                  {availablePresets.map(item => (
                    <li
                      key={item.id}
                      className="group/row flex min-w-0 cursor-pointer items-center justify-between gap-3 rounded-xl border border-border/75 bg-card p-4 transition-colors hover:border-foreground/20 hover:bg-muted/35"
                      onClick={event => {
                        if (shouldIgnoreRowNavigation(event)) return;
                        dialogTrigger.current = event.currentTarget.querySelector('button');
                        setPreset(item);
                      }}
                    >
                      <span className="flex min-w-0 items-center gap-3">
                        <ProviderMark preset={item} />
                        <span className="min-w-0">
                          <span className="block truncate font-medium text-foreground group-hover/row:underline underline-offset-4">{item.name}</span>
                          {modelFamily(item) && (
                            <span className="block truncate text-xs text-muted-foreground">{modelFamily(item)}</span>
                          )}
                        </span>
                      </span>
                      <Button
                        variant={item.id === 'google' && visible.length === 0 ? 'default' : 'outline'}
                        size="sm"
                        className="shrink-0"
                        onClick={event => { dialogTrigger.current = event.currentTarget; setPreset(item); }}
                        aria-label={uiF('Connect {0}', [item.name])}
                      >
                        {uiT('Connect')}
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          </>
        )}
      </div>

      <Dialog open={Boolean(dialog)} onOpenChange={nextOpen => { if (!nextOpen && !busy) { setCustomApiKey(''); setDialog(''); } }}>
        <DialogContent
          className="niu-modal max-h-[calc(100dvh-2rem)] overflow-y-auto"
          onCloseAutoFocus={event => {
            if (dialogTrigger.current?.isConnected) {
              event.preventDefault();
              dialogTrigger.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{dialog === 'delete' ? uiF('Delete {0}?', [selected?.name]) : uiT('Custom provider', '自定义接入')}</DialogTitle>
            <DialogDescription>
              {dialog === 'delete'
                ? deletionBlocked
                  ? uiT('This Provider has API keys or models and cannot be deleted. Audit history is retained.')
                  : uiT('Deleting the Provider retains its audit history.', '删除供应商后仍保留审计记录。')
                : profileOnly
                  ? uiT('Save a provider profile now and add a key later.', '先保存资料，稍后再添加密钥。')
                  : uiT(
                    'Free catalog and price lookup after connecting.',
                    '连接后免费查目录和报价，不扣费、不发布售价。',
                  )}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={event => void save(event)} className="space-y-5">
            {dialog !== 'delete' && (
              <fieldset disabled={busy} className="space-y-4">
                {!profileOnly && <>
                <div className="space-y-2">
                  <Label htmlFor="custom-provider-base">{uiT('API base URL', 'API 接口地址')}</Label>
                  <Input
                    id="custom-provider-base" autoFocus required
                    type="url"
                    maxLength={2048}
                    value={customApiBase}
                    onChange={event => { setCustomApiBase(event.target.value); resetBudget(); resetConsent(); }}
                    placeholder="https://api.example.com/v1"
                  />
                </div>
                <div className="space-y-2">
                  <Label>{uiT('API format', '接口协议')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="outline" disabled={busy} aria-label={uiT('API format', '接口协议')}>
                        <span>{uiT(providerAdapterApiLabels[customAdapter])}</span>
                        <IconChevronDown aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={customAdapter} onValueChange={val => { setCustomAdapter(val as ProviderAdapter); resetConsent(); }}>
                        {(['openai', 'anthropic', 'gemini', 'openrouter', 'ark'] as const).map(adapter => (
                          <DropdownMenuRadioItem key={adapter} value={adapter}>{uiT(providerAdapterApiLabels[adapter])}</DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
                <div className="space-y-2">
                  <Label htmlFor="custom-provider-key">{uiT('Provider API key', '供应商 API 密钥')}</Label>
                  <Input
                    id="custom-provider-key" required
                    type="password"
                    autoComplete="new-password"
                    maxLength={8192}
                    value={customApiKey}
                    onChange={event => { setCustomApiKey(event.target.value); resetConsent(); }}
                    placeholder={uiT('Paste your API key', '粘贴您的 API 密钥')}
                  />
                </div>
                </>}
                <div className="grid gap-2">
                  <Label htmlFor="supplier-name">{profileOnly ? uiT('Provider name','供应商名称') : uiT('Provider name (optional)','供应商名称（可选）')}</Label>
                  <Input
                    id="supplier-name"
                    maxLength={100}
                    required={profileOnly}
                    value={name}
                    onChange={event => setName(event.target.value)}
                    placeholder={profileOnly ? uiT('e.g. Custom Gateway', '例如：自建网关') : uiT('Defaults to domain', '留空则使用域名')}
                  />
                </div>
                <details className="text-sm">
                  <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                    {uiT('Advanced options', '高级选项')}
                  </summary>
                  <div className="mt-3 space-y-3 border-t border-border/60 pt-3">
                    {!profileOnly && (
                      reviewFirst ? (
                        <p className="text-xs text-muted-foreground">{reviewNotice}</p>
                      ) : (
                        <div className="space-y-2.5">
                          <div className="flex items-start gap-2.5">
                            <Checkbox
                              id="custom-probe-auth"
                              checked={customProbeAuthorized}
                              onCheckedChange={checked => {
                                const next = checked === true;
                                setCustomProbeAuthorized(next);
                                if (!next) setCustomPublishAtCost(false);
                              }}
                              disabled={busy}
                              className="mt-0.5"
                            />
                            <Label htmlFor="custom-probe-auth" className="cursor-pointer text-xs font-normal leading-snug">
                              {uiT(
                                `Auto-verify eligible models (up to ${capLabel})`,
                                `自动试通已核价模型（上限 ${capLabel}）`,
                              )}
                            </Label>
                          </div>
                          {customProbeAuthorized && connectionBudget(busy)}
                          {customProbeAuthorized && (
                            <div className="flex items-start gap-2.5">
                              <Checkbox
                                id="custom-retail-consent"
                                checked={customPublishAtCost}
                                onCheckedChange={checked => setCustomPublishAtCost(checked === true)}
                                disabled={busy}
                                className="mt-0.5"
                              />
                              <Label htmlFor="custom-retail-consent" className="cursor-pointer text-xs font-normal leading-snug">
                                {uiT(
                                  'Publish missing selling prices at verified cost',
                                  '按核定成本补齐缺失的售价',
                                )}
                              </Label>
                            </div>
                          )}
                        </div>
                      )
                    )}
                    {profileOnly && (
                      <div className="space-y-4">
                        <div className="grid gap-2"><Label htmlFor="provider-create-website">{uiT('Website (optional)')}</Label><Input id="provider-create-website" type="url" maxLength={2048} value={website} onChange={event => setWebsite(event.target.value)} placeholder="https://example.com" /></div>
                        <div className="grid gap-2"><Label htmlFor="provider-create-description">{uiT('Description (optional)')}</Label><Textarea id="provider-create-description" rows={3} maxLength={2000} value={description} onChange={event => setDescription(event.target.value)} placeholder={uiT('A short description of this Provider.')} /></div>
                        <div className="grid gap-2">
                          <Label htmlFor="provider-create-logo">{uiT('Logo URL (optional)')}</Label>
                          <div className="flex min-w-0 items-center gap-3"><ProviderMark url={logo} /><Input id="provider-create-logo" type="url" maxLength={2048} value={logo} onChange={event => setLogo(event.target.value)} placeholder="https://example.com/logo.png" aria-describedby="provider-create-logo-help" /></div>
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild><Button type="button" variant="outline" aria-label={uiT('Choose Provider logo')} disabled={busy}>{providerLogoPresets.find(p => p.url === logo)?.name ?? (logo ? uiT('Custom logo') : uiT('Default logo'))}<IconChevronDown aria-hidden="true" /></Button></DropdownMenuTrigger>
                            <DropdownMenuContent align="start">
                              <DropdownMenuRadioGroup value={logo} onValueChange={setLogo}>
                                <DropdownMenuRadioItem value=""><IconServer2 aria-hidden="true" />{uiT('Default logo')}</DropdownMenuRadioItem>
                                {providerLogoPresets.map(p => <DropdownMenuRadioItem key={p.name} value={p.url}><img src={p.src} alt="" className={`size-4 object-contain${providerLogoIsMonochrome(p.url) ? ' dark:invert' : ''}`} />{p.name}</DropdownMenuRadioItem>)}
                              </DropdownMenuRadioGroup>
                            </DropdownMenuContent>
                          </DropdownMenu>
                          <p id="provider-create-logo-help" className="text-xs text-muted-foreground">{uiT('Choose a preset or enter a public image URL.', '选择预设图标或填写公开图片地址。')}</p>
                        </div>
                      </div>
                    )}
                    <Label className="flex cursor-pointer items-center gap-2 text-xs font-normal">
                      <Checkbox checked={profileOnly} onCheckedChange={value => {
                        setProfileOnly(value === true);
                        resetConsent();
                        setCustomApiKey('');
                        setError('');
                      }} />
                      {uiT('Save a profile without connecting', '仅保存资料，暂不接入')}
                    </Label>
                  </div>
                </details>
              </fieldset>
            )}
            {error && <p role="alert" className="text-destructive">{error}</p>}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={busy} onClick={() => { setDialog(''); setCustomApiKey(''); }}>{uiT('Cancel')}</Button>
              <Button
                variant={dialog === 'delete' ? 'destructive' : 'default'}
                disabled={busy || (dialog === 'delete' ? deletionBlocked : profileOnly ? !name.trim() : !customApiKey.trim() || !customApiBase.trim())}
              >
                {busy
                  ? dialog === 'delete'
                    ? uiT('Deleting…')
                    : uiT('Adding…')
                  : dialog === 'delete'
                    ? uiT('Delete Provider')
                    : !profileOnly
                      ? reviewFirst || !customProbeAuthorized ? uiT('Connect & check prices','连接并查价') : customPublishAtCost ? uiT('Connect & publish prices','连接并发布售价') : uiT('Connect & verify', '连接并试通')
                      : uiT('Save profile', '保存资料')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}
