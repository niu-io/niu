import { useEffect } from 'react';
import { Link, useLocation, useNavigate, useNavigation, useParams, useRevalidator, useSearchParams, type LoaderFunctionArgs } from 'react-router';
import { IconServer2 } from '@tabler/icons-react';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import PageHeader from '@/components/PageHeader';
import { WorkspaceShellSkeleton } from '@/components/PageSkeletons';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { loadCriticalRouteEndpoint, routeShouldRevalidate, useOptionalRouteLoaderData } from '@/lib/route-data';
import { canManagePlatform, useDashboardContext } from '@/shell/dashboard-context';
import { providerPathSegment, resolveProvider } from '@/shell/provider-route';
import ProviderAdministration from '@/features/provider-business/admin';
import ProviderConfigurationPage from '@/features/provider-business/ProviderConfigurationPage';
import ProviderList from './ProviderList';

const validSections = new Set(["models", "usage", "settlements", "keys", "settings"]);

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

function providerTaskTitle(section: string | undefined, uiT: (en: string, zh?: string) => string): string {
  if (section === 'keys') return uiT('API keys & health','密钥与健康');
  if (section === 'settings') return uiT('Settings','设置');
  if (section === 'usage' || section === 'consumption') return uiT('Usage & settlements', '用量与结算');
  if (section === 'settlements') return uiT('Settlements', '结算');
  if (section === 'models' || section === 'offers') return uiT('Models & discounts', '模型与报价');
  return uiT('Providers', '供应商');
}

export default function ProvidersRoute() {
  const { t: uiT } = useUILocale();
  useOptionalRouteLoaderData();
  const { providerId, supplierId, section } = useParams();
  const activeProviderId = providerId ?? supplierId;
  const context = useDashboardContext();
  const [search] = useSearchParams();
  const location = useLocation();

  // Automatically recover transient directory failures when connectivity or tab focus returns,
  // preserving the exact requested route and never jumping to a different provider.
  const directoryFailed = Boolean(context.providerDirectoryError && activeProviderId);
  const reloadDirectory = context.reloadProviderDirectory;
  useEffect(() => {
    if (!directoryFailed || !reloadDirectory) return;
    const recover = () => {
      if (document.visibilityState !== 'hidden') reloadDirectory();
    };
    const timer = window.setTimeout(recover, 5_000);
    window.addEventListener('online', recover);
    window.addEventListener('focus', recover);
    document.addEventListener('visibilitychange', recover);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('online', recover);
      window.removeEventListener('focus', recover);
      document.removeEventListener('visibilitychange', recover);
    };
  }, [directoryFailed, reloadDirectory]);

  if (!activeProviderId) return <ProviderList />;
  const isUuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(activeProviderId);
  const resolvedProvider = context.providerDirectory ? resolveProvider(activeProviderId, context.providerDirectory) : undefined;
  const taskTitle = providerTaskTitle(section, uiT);

  if (context.providerDirectory ? !resolvedProvider : (!isUuid && (context.providerDirectoryLoading || Boolean(context.providerDirectoryError)))) {
    if (context.providerDirectoryError) {
      // Transient directory failure: preserve task title and auto-recover without redirecting away.
      return (
        <div className="space-y-5">
          <PageHeader title={taskTitle} syncRouteTitle />
          <Alert variant="destructive">
            <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
              <span>{uiT("The Provider directory could not be loaded. Retrying automatically…", "暂时无法读取供应商目录，网络恢复后将自动重试。")}</span>
              {context.reloadProviderDirectory && (
                <Button variant="outline" size="sm" onClick={context.reloadProviderDirectory}>
                  {uiT("Retry", "重试")}
                </Button>
              )}
            </AlertDescription>
          </Alert>
        </div>
      );
    }
    if (context.providerDirectoryLoading || (!context.providerDirectory && !isUuid)) {
      return (
        <div className="space-y-5">
          <WorkspaceShellSkeleton label={uiT("Loading Provider…", "正在加载供应商…")} />
        </div>
      );
    }
    // Confirmed missing/invalid provider link: retain task title, end loading, and provide direct return to list.
    return (
      <div className="space-y-5">
        <PageHeader title={taskTitle} syncRouteTitle />
        <Empty className="min-h-48 bg-transparent py-8">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconServer2 size={20} aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{uiT("Provider unavailable", "该供应商不存在或已不可用")}</EmptyTitle>
            <EmptyDescription>
              {uiT(
                "This provider link could not be found. Return to the provider directory to choose an available provider.",
                "未找到此链接对应的供应商。请返回供应商列表选择可用项。",
              )}
            </EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button asChild variant="outline">
              <Link to="/admin/providers">{uiT("Back to providers", "返回供应商列表")}</Link>
            </Button>
          </EmptyContent>
        </Empty>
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
    if (section === "consumption") {
      return (
        <>
          <CanonicalProviderRedirect to={`/admin/providers/${encodeURIComponent(canonicalSegment)}/usage${location.search}${location.hash}`} />
          <ProviderAdministration />
        </>
      );
    }
    if (section === "offers") {
      const nextQuery = new URLSearchParams(location.search);
      if (!nextQuery.has('view')) nextQuery.set('view', 'text');
      return (
        <>
          <CanonicalProviderRedirect to={`/admin/providers/${encodeURIComponent(canonicalSegment)}/models?${nextQuery.toString()}${location.hash}`} />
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
  if ((section === "models" && (search.has("view") || search.get('action')==='edit-agreement')) || section === "usage" || section === "settlements") {
    return <ProviderAdministration />;
  }
  return <ProviderConfigurationPage key={resolvedProvider?.id ?? activeProviderId} resolvedProviderId={resolvedProvider?.id} />;
}
