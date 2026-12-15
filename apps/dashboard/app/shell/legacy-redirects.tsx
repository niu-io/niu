import {
  Navigate,
  redirect,
  useLocation,
  useParams,
  type LoaderFunctionArgs,
} from 'react-router';
import {
  buildAdminModelsScopeUrl,
  getActiveNavigationHash,
  providerSectionPath,
  resolveModelsRedirectTarget,
  shouldDeferLegacyRedirect,
} from './legacy-redirect-route';

/**
 * Components and loaders for retired dashboard paths. Each entry keeps the
 * canonical target, query and anchor behaviour that predates the move to the
 * domain route modules.
 */

function parseRequestUrl(request: Request): URL {
  return new URL(request.url, 'http://localhost');
}

export function requestSuffix(request: Request): string {
  const url = parseRequestUrl(request);
  const hash =
    url.hash ||
    getActiveNavigationHash() ||
    (typeof window !== 'undefined' ? window.location.hash : '');
  return `${url.search}${hash}`;
}

export function LegacyProviderPortalRedirect() {
  const { provider, supplier, section } = useParams();
  const location = useLocation();
  const target = provider ?? supplier ?? '';
  if (section === 'models' || section === 'offers') {
    return (
      <Navigate
        replace
        to={buildAdminModelsScopeUrl(target, location.search, location.hash)}
      />
    );
  }
  const mapped = section ? providerSectionPath(section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return (
    <Navigate
      replace
      to={`/admin/providers/${encodeURIComponent(target)}${suffix}${location.search}${location.hash}`}
    />
  );
}

export function legacyProviderPortalLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const target = params.provider ?? params.supplier ?? '';
  if (params.section === 'models' || params.section === 'offers') {
    const url = parseRequestUrl(request);
    return redirect(
      buildAdminModelsScopeUrl(target, url.search, url.hash || getActiveNavigationHash()),
    );
  }
  const mapped = params.section ? providerSectionPath(params.section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return redirect(`/admin/providers/${encodeURIComponent(target)}${suffix}${requestSuffix(request)}`);
}

export function LegacyProviderDetailSectionRedirect() {
  const { provider, supplier } = useParams();
  const location = useLocation();
  return (
    <Navigate
      replace
      to={`/providers/${encodeURIComponent(provider ?? supplier ?? '')}/usage${location.search}${location.hash}`}
    />
  );
}

export function legacyProviderDetailSectionLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const target = params.provider ?? params.supplier ?? '';
  return redirect(`/providers/${encodeURIComponent(target)}/usage${requestSuffix(request)}`);
}

export function LegacyAdminProviderDetailRedirect({ section }: { section: string }) {
  const { providerId = '' } = useParams();
  const location = useLocation();
  return (
    <Navigate
      replace
      to={`/admin/providers/${encodeURIComponent(providerId)}/${section}${location.search}${location.hash}`}
    />
  );
}

export function legacyAdminProviderDetailLoader(section: string) {
  return ({ request, params, context }: LoaderFunctionArgs) => {
    if (shouldDeferLegacyRedirect(request, context)) return null;
    return redirect(`/admin/providers/${encodeURIComponent(params.providerId ?? '')}/${section}${requestSuffix(request)}`);
  };
}

export function LegacyProviderOverviewRedirect() {
  const location = useLocation();
  return <Navigate to={'/admin/providers' + location.search + location.hash} replace />;
}

export function legacyProviderOverviewLoader({ request, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  return redirect(`/admin/providers${requestSuffix(request)}`);
}

export function LegacyProviderSectionRedirect() {
  const { section } = useParams();
  const location = useLocation();
  const mapped = providerSectionPath(section ?? '');
  return (
    <Navigate
      to={`/admin/providers${mapped ? `/${mapped}` : ''}${location.search}${location.hash}`}
      replace
    />
  );
}

export function legacyProviderSectionLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const mapped = providerSectionPath(params.section ?? '');
  return redirect(`/admin/providers${mapped ? `/${mapped}` : ''}${requestSuffix(request)}`);
}

export function LegacyAdminProviderSectionRedirect({ section }: { section: string }) {
  const location = useLocation();
  const search = new URLSearchParams(location.search);
  const provider = search.get('provider') ?? search.get('supplier');
  search.delete('provider');
  search.delete('supplier');
  if (section === 'models' || section === 'offers') {
    return (
      <Navigate
        to={buildAdminModelsScopeUrl(provider, location.search, location.hash)}
        replace
      />
    );
  }
  const mapped = providerSectionPath(section);
  return (
    <Navigate
      to={`${
        provider
          ? `/admin/providers/${encodeURIComponent(provider)}${mapped ? `/${mapped}` : ''}`
          : '/admin/providers'
      }${search.size ? '?' + search.toString() : ''}${location.hash}`}
      replace
    />
  );
}

export function legacyAdminProviderSectionLoader(section: string) {
  return ({ request, context }: LoaderFunctionArgs) => {
    if (shouldDeferLegacyRedirect(request, context)) return null;
    const url = parseRequestUrl(request);
    const search = new URLSearchParams(url.search);
    const provider = search.get('provider') ?? search.get('supplier');
    search.delete('provider');
    search.delete('supplier');
    if (section === 'models' || section === 'offers') {
      return redirect(
        buildAdminModelsScopeUrl(provider, url.search, url.hash || getActiveNavigationHash()),
      );
    }
    const mapped = providerSectionPath(section);
    return redirect(
      `${
        provider
          ? `/admin/providers/${encodeURIComponent(provider)}${mapped ? `/${mapped}` : ''}`
          : '/admin/providers'
      }${search.size ? '?' + search.toString() : ''}${url.hash || getActiveNavigationHash()}`,
    );
  };
}

export function LegacyAdminSupplierDetailRedirect() {
  const { supplierId, section } = useParams();
  const location = useLocation();
  if (section === 'models' || section === 'offers') {
    return (
      <Navigate
        to={buildAdminModelsScopeUrl(supplierId, location.search, location.hash)}
        replace
      />
    );
  }
  const mapped = section ? providerSectionPath(section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return (
    <Navigate
      to={`/admin/providers/${encodeURIComponent(supplierId ?? '')}${suffix}${location.search}${location.hash}`}
      replace
    />
  );
}

export function legacyAdminSupplierDetailLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  if (params.section === 'models' || params.section === 'offers') {
    const url = parseRequestUrl(request);
    return redirect(
      buildAdminModelsScopeUrl(params.supplierId, url.search, url.hash || getActiveNavigationHash()),
    );
  }
  const mapped = params.section ? providerSectionPath(params.section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return redirect(`/admin/providers/${encodeURIComponent(params.supplierId ?? '')}${suffix}${requestSuffix(request)}`);
}

export function LegacyProviderAccountRedirect() {
  const { provider, section } = useParams();
  const location = useLocation();
  const mapped = section ? providerSectionPath(section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return (
    <Navigate
      to={`/providers/${encodeURIComponent(provider ?? '')}${suffix}${location.search}${location.hash}`}
      replace
    />
  );
}

export function legacyProviderAccountLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const mapped = params.section ? providerSectionPath(params.section) : '';
  const suffix = mapped ? `/${mapped}` : '';
  return redirect(`/providers/${encodeURIComponent(params.provider ?? '')}${suffix}${requestSuffix(request)}`);
}

export function GenerationsRedirect() {
  const location = useLocation();
  return <Navigate to={'/generations' + location.search + location.hash} replace />;
}

export function generationsRedirectLoader({ request, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  return redirect(`/generations${requestSuffix(request)}`);
}

export function WorkspaceChatRedirect() {
  const { workspace } = useParams();
  const location = useLocation();
  const search = new URLSearchParams(location.search);
  if (workspace) search.set('workspace', workspace);
  return <Navigate to={`/generations${search.size ? `?${search.toString()}` : ''}${location.hash}`} replace />;
}

export function workspaceChatRedirectLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const url = parseRequestUrl(request);
  const search = new URLSearchParams(url.search);
  if (params.workspace) search.set('workspace', params.workspace);
  return redirect(`/generations${search.size ? `?${search.toString()}` : ''}${url.hash || getActiveNavigationHash()}`);
}

export function legacyPathTarget(to: string, workspace: string | undefined, search: string, hash: string) {
  const [path, presetQuery = ''] = to.split('?');
  const merged = new URLSearchParams(presetQuery);
  new URLSearchParams(search).forEach((value, key) => merged.set(key, value));
  const target = path.startsWith('../') && workspace
    ? `/workspaces/${encodeURIComponent(workspace)}/${path.slice(3)}` : path;
  return `${target}${merged.size ? `?${merged}` : ''}${hash}`;
}

export function LegacyPathRedirect({ to }: { to: string }) {
  const location = useLocation();
  const { workspace } = useParams();
  return <Navigate to={legacyPathTarget(to, workspace, location.search, location.hash)} replace />;
}

export function legacyPathRedirectLoader(to: string) {
  return ({ request, params, context }: LoaderFunctionArgs) => {
    if (shouldDeferLegacyRedirect(request, context)) return null;
    const url = parseRequestUrl(request);
    return redirect(legacyPathTarget(to, params.workspace, url.search, url.hash || getActiveNavigationHash()));
  };
}

export function WorkspaceSectionRedirect({ section }: { section: string }) {
  const { slug, workspace } = useParams();
  const location = useLocation();
  const suffix = slug ? `/${encodeURIComponent(slug)}` : '';
  return <Navigate to={legacyPathTarget(`../${section}${suffix}`, workspace, location.search, location.hash)} replace />;
}

export function workspaceSectionRedirectLoader(section: string) {
  return ({ request, params, context }: LoaderFunctionArgs) => {
    if (shouldDeferLegacyRedirect(request, context)) return null;
    const ws = encodeURIComponent(params.workspace ?? 'default');
    const suffix = params.slug ? `/${encodeURIComponent(params.slug)}` : '';
    return redirect(`/workspaces/${ws}/${section}${suffix}${requestSuffix(request)}`);
  };
}

export function legacyModelsRedirectLoader({ request, params, context }: LoaderFunctionArgs) {
  if (shouldDeferLegacyRedirect(request, context)) return null;
  const url = parseRequestUrl(request);
  return redirect(resolveModelsRedirectTarget(params['*'], url.search, url.hash || getActiveNavigationHash(), context));
}
