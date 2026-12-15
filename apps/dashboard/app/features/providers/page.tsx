import { useEffect } from 'react';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import PageHeader from '@/components/PageHeader';
import { WorkspaceShellSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import { loadCriticalRouteEndpoint, routeShouldRevalidate, useOptionalRouteLoaderData } from '@/lib/route-data';
import { canManagePlatform, useDashboardContext } from '@/shell/dashboard-context';
import { providerPathSegment, resolveProvider } from '@/shell/provider-route';
import ProviderAdministration from '@/features/provider-business/admin';
import ProviderConfigurationPage from '@/features/provider-business/ProviderConfigurationPage';
import { Link, useLocation, useNavigate, useNavigation, useParams, useRevalidator, useSearchParams, type LoaderFunctionArgs } from 'react-router';
import ProviderList from './ProviderList';

const validSections = new Set(["usage"]);

function CanonicalProviderRedirect({ to }: { to: string }) {
  const navigate = useNavigate();
  const navigation = useNavigation();
  const revalidator = useRevalidator();
  const location = useLocation();
  useEffect(() => {
    if (navigation.state !== 'idle' || revalidator.state !== 'idle') return;
    navigate(to, { replace: true });
  }, [location.pathname, location.search, navigate, navigation.state, revalidator.state, to]);
  return null;
}

export function clientLoader(args: LoaderFunctionArgs) {
  return loadCriticalRouteEndpoint(args, ({ snapshot }) => ({
    authorized: canManagePlatform(snapshot.session),
    endpoint: '/api/v1/admin/providers',
    persist: true,
  }));
}

export const shouldRevalidate = routeShouldRevalidate;

export default function ProvidersRoute() {
  const { t: uiT } = useUILocale();
  useOptionalRouteLoaderData();
  const { providerId, supplierId, section } = useParams();
  const activeProviderId = providerId ?? supplierId;
  const context = useDashboardContext();
  const [search] = useSearchParams();
  const location = useLocation();
  if (!activeProviderId) return <ProviderList />;
  const isUuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(activeProviderId);
  const resolvedProvider = context.providerDirectory ? resolveProvider(activeProviderId, context.providerDirectory) : undefined;
  const isUsageTask =
    section === 'usage' || section === 'settlements' || section === 'consumption';
  const isModelsTask = section === 'models' || section === 'offers';
  const taskTitle = isUsageTask
    ? uiT('Usage & settlement', '用量与结算')
    : isModelsTask
      ? uiT('Models', '模型')
      : uiT('Providers', '供应商');

  if (context.providerDirectory ? !resolvedProvider : (!isUuid && context.providerDirectoryLoading)) {
    if (context.providerDirectoryLoading || (!context.providerDirectory && !isUuid)) {
      return (
        <>
          <PageHeader title={taskTitle} syncRouteTitle />
          <WorkspaceShellSkeleton label={taskTitle} />
        </>
      );
    }
    if (context.providerDirectoryError) {
      // BQ1 (434): Transient directory read failure — keep the original destination,
      // provider, period, and safe filters intact while automatic bounded-backoff +
      // online recovery runs in useProviderDirectory.
      const recoveryCopy = isUsageTask
        ? uiT(
            'Usage & settlement will appear automatically once reconnected.',
            '恢复连接后将自动显示用量与结算。',
          )
        : isModelsTask
          ? uiT(
              'Models will appear automatically once reconnected.',
              '恢复连接后将自动显示模型。',
            )
          : uiT(
              'Provider details will appear automatically once reconnected.',
              '恢复连接后将自动显示供应商信息。',
            );
      return (
        <div className="space-y-5 pb-6">
          <PageHeader title={taskTitle} syncRouteTitle />
          <section
            role="status"
            className="max-w-md space-y-4 rounded-2xl border border-border bg-card p-6"
          >
            <div className="space-y-1.5">
              <p className="text-base font-semibold text-foreground">
                {uiT('Temporarily unable to connect', '暂时无法连接')}
              </p>
              <p className="text-sm text-muted-foreground">{recoveryCopy}</p>
            </div>
            <Button asChild variant="outline">
              <Link to="/admin/providers">{uiT('Back to providers', '返回供应商列表')}</Link>
            </Button>
          </section>
        </div>
      );
    }
    // BQ1 (433 & 435): Definitively unavailable or unauthorized provider link — neutral
    // state with a single return action to the authorized provider directory (never
    // exposing unresolved IDs, unhelpful retry, or falling back to another provider).
    return (
      <div className="space-y-5 pb-6">
        <PageHeader title={taskTitle} syncRouteTitle />
        <section
          role="status"
          className="max-w-md space-y-4 rounded-2xl border border-border bg-card p-6"
        >
          <p className="text-base font-semibold text-foreground">
            {uiT('This provider link is unavailable', '此供应商链接不可用')}
          </p>
          <Button asChild>
            <Link to="/admin/providers">{uiT('Back to providers', '返回供应商列表')}</Link>
          </Button>
        </section>
      </div>
    );
  }
  const canonicalSegment = resolvedProvider ? providerPathSegment(resolvedProvider) : activeProviderId;
  if (search.get("properties") === "supplier" || search.get("properties") === "provider") {
    const query = new URLSearchParams(search);
    query.delete('properties');
    return (
      <>
        <CanonicalProviderRedirect to={`/admin/providers/${encodeURIComponent(canonicalSegment)}${query.size ? '?' + query.toString() : ''}${location.hash}`} />
        <ProviderConfigurationPage key={resolvedProvider?.id ?? activeProviderId} resolvedProviderId={resolvedProvider?.id} />
      </>
    );
  }
  if (section && !validSections.has(section)) {
    if (section === "models" || section === "offers") {
      const query = new URLSearchParams(search);
      query.delete('supplier');
      query.set('provider', canonicalSegment);
      return (
        <CanonicalProviderRedirect
          to={`/admin/models?${query.toString()}${location.hash}`}
        />
      );
    }
    if (section === "settlements" || section === "consumption") {
      return (
        <>
          <CanonicalProviderRedirect to={`/admin/providers/${encodeURIComponent(canonicalSegment)}/usage${location.search}${location.hash}`} />
          <ProviderAdministration />
        </>
      );
    }
    return (
      <>
        <CanonicalProviderRedirect to={`/admin/providers/${encodeURIComponent(canonicalSegment)}${location.search}${location.hash}`} />
        <ProviderConfigurationPage key={resolvedProvider?.id ?? activeProviderId} resolvedProviderId={resolvedProvider?.id} />
      </>
    );
  }
  if (section === "usage") return <ProviderAdministration />;
  return <ProviderConfigurationPage key={resolvedProvider?.id ?? activeProviderId} resolvedProviderId={resolvedProvider?.id} />;
}
