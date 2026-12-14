import { useEffect, useState } from 'react';
import { IconShieldCheck as ShieldCheck } from '@tabler/icons-react';
import { Link, useNavigate, useParams } from 'react-router';
import PageHeader, { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import ConnectGate from '@/shell/ConnectGate';
import { useDashboardContext } from '@/shell/dashboard-context';
import { providerPathSegment, resolveProvider, useProviderParams } from '@/shell/provider-route';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { workspaceModelsHref } from '@/shell/workspace-route';
import { cachedGet, peekCachedGet } from '@/features/providers/api';
import ProvidersView from '@/features/providers/components/ProvidersView';
import ProviderSettings from './ProviderSettings';

type DirectoryProviderSummary = {
  id: string;
  slug?: string;
  name: string;
  ready_models?: number;
  ready_offers?: number;
  configured_api_keys?: number;
  api_keys?: number;
};

export default function ProviderConfigurationPage({
  resolvedProviderId,
}: {
  resolvedProviderId?: string;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const navigate = useNavigate();
  const context = useDashboardContext();
  const rawParams = useParams<'providerId' | 'supplierId'>();
  const { providerId, supplierId } = useProviderParams();
  const activeSlugOrId = providerId ?? supplierId ?? '';
  const canonicalId = resolvedProviderId || activeSlugOrId;
  const resolvedProvider = context.providerDirectory
    ? resolveProvider(canonicalId, context.providerDirectory)
    : undefined;
  const rawSegment = rawParams.providerId ?? rawParams.supplierId ?? '';
  const activeSlug =
    resolvedProvider?.slug ||
    (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(rawSegment) ? rawSegment : '');
  const navSegment = resolvedProvider ? providerPathSegment(resolvedProvider) : activeSlug || canonicalId;

  const [summary, setSummary] = useState<DirectoryProviderSummary | null>(() => {
    const cached = context.token
      ? peekCachedGet<{ data: DirectoryProviderSummary[] }>(context.token, '/api/v1/admin/providers')?.data
      : null;
    return cached?.find(item => item.id === canonicalId || item.slug === activeSlug) ?? null;
  });

  useEffect(() => {
    if (!context.token || !canonicalId) return;
    const controller = new AbortController();
    const refresh = () => {
      void cachedGet<{ data: DirectoryProviderSummary[] }>(context.token, '/api/v1/admin/providers', {
        signal: controller.signal,
        force: true,
      })
        .then(res => {
          if (controller.signal.aborted) return;
          const match = (res.data ?? []).find(item => item.id === canonicalId || item.slug === activeSlug);
          if (match) setSummary(match);
        })
        .catch(() => {
          /* Provider identity falls back cleanly to directory context. */
        });
    };
    refresh();
    window.addEventListener('niu:provider-connections-updated', refresh);
    window.addEventListener('niu:provider-profile-updated', refresh);
    return () => {
      controller.abort();
      window.removeEventListener('niu:provider-connections-updated', refresh);
      window.removeEventListener('niu:provider-profile-updated', refresh);
    };
  }, [context.token, canonicalId, activeSlug]);

  if (!(context.session?.kind === 'installation' || context.session?.permissions?.platform_admin)) {
    return (
      <>
        <PageHeader title={uiT('Providers')} />
        <section className="panel provider-access-message">
          <ShieldCheck />
          <h2>{uiT('Provider access required')}</h2>
          <p>{uiT('Providers and agreed rates are controlled by platform administration.')}</p>
        </section>
      </>
    );
  }

  const displayName = summary?.name || resolvedProvider?.name || uiT('Providers');
  const readyCount = summary?.ready_models ?? summary?.ready_offers ?? 0;
  const keyCount = summary?.configured_api_keys ?? summary?.api_keys ?? 0;
  const subtitleParts: string[] = [];
  if (readyCount > 0) {
    subtitleParts.push(readyCount === 1 ? uiT('1 model ready') : uiF('{0} models ready', [readyCount]));
  }
  if (keyCount > 0) {
    subtitleParts.push(keyCount === 1 ? uiF('{0} key', [keyCount]) : uiF('{0} keys', [keyCount]));
  }
  const modelsCatalogHref = workspaceModelsHref(context.workspace, context.workspaces);

  return (
    <div className="space-y-6 pb-6">
      <Tabs
        value="keys"
        onValueChange={next => {
          if (next === 'usage' && navSegment) {
            navigate(`/admin/providers/${encodeURIComponent(navSegment)}/usage`);
          }
        }}
      >
        <PageHeader
          title={displayName}
          syncRouteTitle={Boolean(displayName)}
          tabs={
            <TabsList variant="line" aria-label={uiT('Provider sections')}>
              <TabsTrigger value="keys">{uiT('Keys')}</TabsTrigger>
              <TabsTrigger value="usage">{uiT('Usage & settlement')}</TabsTrigger>
            </TabsList>
          }
        />
      </Tabs>

      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <h1 className="text-lg font-semibold leading-snug text-foreground break-words">
            {displayName}
          </h1>
          {subtitleParts.length > 0 && (
            <p className="text-xs text-muted-foreground">{subtitleParts.join(' · ')}</p>
          )}
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to={modelsCatalogHref}>{uiT('View models')}</Link>
        </Button>
      </div>

      <PageHeaderTabsTargetContext.Provider value="">
        <ConnectGate>
          {({ token, session, refreshWorkspace }) =>
            session ? (
              <ProvidersView
                embedded
                key={`keys:${token}:${canonicalId}`}
                token={token}
                session={session}
                refreshWorkspace={refreshWorkspace}
                catalogPath={modelsCatalogHref}
                providerId={canonicalId}
                providerSlug={activeSlug || canonicalId}
                providerName={displayName}
                organizationId={context.organization?.id}
              />
            ) : (
              <section className="rounded-[var(--radius-panel)] bg-card p-5">
                <FormSectionSkeleton fields={2} label={uiT('Checking session permissions…')} />
              </section>
            )
          }
        </ConnectGate>

        <details className="space-y-3">
          <summary className="cursor-pointer text-sm font-medium text-muted-foreground hover:text-foreground">
            {uiT('Profile and integration')}
          </summary>
          <ProviderSettings key={`profile:${canonicalId}`} />
        </details>
      </PageHeaderTabsTargetContext.Provider>
    </div>
  );
}
