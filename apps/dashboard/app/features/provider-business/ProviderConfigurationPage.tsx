import { useParams, useSearchParams } from 'react-router';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import ConnectGate from '@/shell/ConnectGate';
import { useDashboardContext } from '@/shell/dashboard-context';
import { resolveProvider, useProviderParams } from '@/shell/provider-route';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { workspaceModelsHref } from '@/shell/workspace-route';
import ProvidersView from '@/features/providers/components/ProvidersView';
import ProviderSettings from './ProviderSettings';
import ModelCosts from './ModelCosts';

export default function ProviderConfigurationPage({ resolvedProviderId }: { resolvedProviderId?: string }) {
  const { t: uiT } = useUILocale();
  const context = useDashboardContext();
  const [search] = useSearchParams();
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

  const { section } = useParams();
  if (!(context.session?.kind === 'installation' || context.session?.permissions?.platform_admin)) {
    return <p>{uiT('Provider access required', '需要供应商管理权限')}</p>;
  }
  const showKeys =
    section === 'keys' ||
    search.get('manage') === 'keys' ||
    search.has('create') ||
    search.has('vendor') ||
    search.has('action');
  return (
    <div className="space-y-6 pb-6">
      <PageHeader title={resolvedProvider?.name || uiT('Providers')} />
      {section === 'settings' ? (
        <ProviderSettings key={canonicalId} />
      ) : showKeys ? (
        <ConnectGate>
          {({ token, session, refreshWorkspace }) =>
            session ? (
              <ProvidersView
                embedded
                key={`keys:${token}:${canonicalId}`}
                token={token}
                session={session}
                refreshWorkspace={refreshWorkspace}
                catalogPath={workspaceModelsHref(context.workspace, context.workspaces)}
                providerId={canonicalId}
                providerSlug={activeSlug || canonicalId}
                organizationId={context.organization?.id}
              />
            ) : (
              <section className="rounded-[var(--radius-panel)] bg-card p-5">
                <FormSectionSkeleton fields={2} label={uiT('Checking session permissions…')} />
              </section>
            )
          }
        </ConnectGate>
      ) : canonicalId && context.token ? (
        <ModelCosts
          key={canonicalId}
          token={context.token}
          providerId={canonicalId}
          path={`/admin/providers/${encodeURIComponent(activeSlug)}`}
          catalog={workspaceModelsHref(context.workspace, context.workspaces)}
        />
      ) : null}
    </div>
  );
}
