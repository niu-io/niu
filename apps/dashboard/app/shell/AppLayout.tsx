import SettingsDialog from '@/features/account/settings-dialog';
import { useSettingsBackground } from './settings-background';
import ShellSectionTabs from './ShellSectionTabs';
import { ShellNavigationContext, SidebarRouteDismiss } from './ShellNavigation';
import {
  Fragment,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type FocusEvent,
  type PointerEvent,
} from 'react';
import { Navigate, Outlet, useNavigate, useRevalidator } from 'react-router';
import { FormSectionSkeleton, WorkspaceShellSkeleton } from '@/components/PageSkeletons';
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar';
import { legacySettingsTarget } from '@/features/account/settings-routes';
import { reconcileActiveRouteLoad } from '@/lib/route-data';
import { subscribeMutations } from '@/lib/query-cache';
import AccountMenu from './AccountMenu';
import { useBranding } from './branding';
import type { DashboardContext, GatewayStatus } from './dashboard-context';
import { prefetchRouteIntent, scheduleWorkspaceWarmup } from './prefetch';
import { resolveProvider } from './provider-route';
import ProductRailLink from './ProductRailLink';
import { ProviderNav } from './ProviderNav';
import AppError from './route-error';
import {
  notifySessionSnapshotReady,
  resetActiveSessionSnapshot,
  setActiveSessionSnapshot,
  subscribeSessionSnapshot,
} from './router-context';
import RouterPending from './RouterPending';
import { TabResourceContext } from '@/components/ui/tabs';
import ShellHeader from './ShellHeader';
import {
  AdminProviderTabs,
  GatewayOutageDialog,
  ShellSidebar,
  SignOutFailureDialog,
} from './ShellSections';
import { PageHeaderRouteTitleContext, type RouteTitleOverride } from '@/components/PageHeader';
import { useAccountAppearance } from './useAccountAppearance';
import { useCatalogModels } from './useCatalogModels';
import { useGatewayConnection } from './useGatewayConnection';
import { useProviderDirectory } from './useProviderDirectory';
import { useRouteMetadata } from './useRouteMetadata';
import { useSessionController } from './useSessionController';
import { useLocale } from './ui-locale';
import { useWorkspaceController } from './useWorkspaceController';
import { workspacePathSegment } from './workspace-route';
import WorkspaceRecovery from './WorkspaceRecovery';
import { OrganizationCreateDialog, WorkspaceCreateDialog } from './WorkspaceSwitcher';

export { ProviderNav, ProviderNav as SupplierNav };
export const ErrorBoundary = AppError;

const sidebarBreakpoint = 960;

export default function AppLayout() {
  const { t, format: uiF } = useLocale();
  const uiT = (en: string) => t(en);
  const { settings: branding, logo } = useBranding();
  const revalidator = useRevalidator();
  const revalidatorRef = useRef(revalidator);
  revalidatorRef.current = revalidator;

  const [workspaceCreateOpen, setWorkspaceCreateOpen] = useState(false);
  const [organizationCreateOpen, setOrganizationCreateOpen] = useState(false);
  const [routeTitleOverride, setRouteTitleOverride] = useState<RouteTitleOverride | null>(null);
  const openCreateOrganization = useCallback(() => setOrganizationCreateOpen(true), []);

  const navigate = useNavigate();
  const gateway = useGatewayConnection();
  const { health, checked: healthChecked } = gateway;

  const sessionCtrl = useSessionController(gateway);
  const {
    token,
    draftToken,
    setDraftToken,
    session,
    setSession,
    sessionChecked,
    signOutFailed,
    setSignOutFailed,
    error,
    principalKey,
    authorityKey,
    connectionRevision,
    connectionController,
    latestIdentityRef,
    syncAuthorityImmediate,
    authenticate,
    connect,
    signOut,
    refreshWorkspace,
    updateProfile,
    roleSwitch,
    bindCallbacks,
  } = sessionCtrl;

  const appearance = useAccountAppearance(
    token,
    JSON.stringify([token, session?.kind, session?.operator?.id]),
    session?.kind === 'operator',
    session?.operator?.id ?? '',
    branding.default_appearance,
    sessionChecked,
  );

  const routeMeta = useRouteMetadata(session, branding.display_name);
  const {
    location,
    matches,
    isGlobalChat,
    settingsArea,
    supplierArea,
    adminSupplierId,
    workspaceDirectoryArea,
    usesSelectedWorkspace,
    loginArea,
    publicModelsArea,
    publicPricingArea,
    inviteArea,
  } = routeMeta;

  const {
    authorizedProviders,
    providerDirectoryLoading,
    providerDirectoryError,
    reloadProviderDirectory,
    adminSupplierName,
  } = useProviderDirectory(token, session, supplierArea, adminSupplierId);

  const modelResetBridgeRef = useRef<{
    resetModels: (loading: boolean) => void;
    abortModels: () => void;
  }>({
    resetModels: () => {},
    abortModels: () => {},
  });

  const workspaceCtrl = useWorkspaceController({
    token,
    session,
    setSession,
    principalKey,
    authorityKey,
    connectionRevision,
    latestIdentityRef,
    syncAuthorityImmediate,
    refreshWorkspace,
    resetModels: useCallback((loading: boolean) => modelResetBridgeRef.current.resetModels(loading), []),
    abortModels: useCallback(() => modelResetBridgeRef.current.abortModels(), []),
    usesSelectedWorkspace,
    settingsArea,
    workspaceDirectoryArea,
    isGlobalChat,
  });

  const {
    organizations,
    organization,
    selectOrganization,
    organizationSwitching,
    organizationSwitchError,
    createOrganization,
    renameOrganization,
    joinOrganization,
    acceptInvitation,
    workspaces,
    workspace: activeContextWorkspace,
    effectiveActiveWorkspace,
    workspaceLoading,
    authorityWorkspacesReady,
    reloadWorkspaces,
    workspaceError: effectiveWorkspaceError,
    selectWorkspace,
    createWorkspace,
    applyWorkspaceRename,
    deleteWorkspace,
    chatKeys,
    rememberChatKey,
    forgetChatKey,
    modelOrganizationId,
    modelWorkspaceId,
    modelsHref,
    activeWorkspacePath,
    resetWorkspacesForSignOut,
    resetWorkspacesForAuthorityChange,
    resetWorkspacesForPrincipalChange,
    bumpWorkspaceRevisionOnRecovery,
    getWorkspaceNavigation,
    getWorkspaceError,
  } = workspaceCtrl;

  const catalogModels = useCatalogModels({
    includeUncallable: matches.some(match => match.id === 'workspace-models') &&
      Boolean(session?.permissions?.platform_admin || (session?.kind === 'installation' && session?.permissions?.manage_operators !== false)),
    token,
    authorityKey,
    modelOrganizationId,
    modelWorkspaceId,
    connectionRevision,
    connectionController,
    latestAuthorityRef: latestIdentityRef,
  });

  const { models, modelsLoading, modelsError, refreshModels, resetModels, abortModels } = catalogModels;
  modelResetBridgeRef.current = { resetModels, abortModels };

  bindCallbacks({
    resetModels,
    abortModels,
    refreshModels,
    resetWorkspacesForSignOut,
    resetWorkspacesForAuthorityChange,
    resetWorkspacesForPrincipalChange,
    bumpWorkspaceRevisionOnRecovery,
    getWorkspaceNavigation,
    getWorkspaceError,
  });


  // Synchronously publish the verified session/authority snapshot so React Router v8 Data Mode loaders always read current context.
  setActiveSessionSnapshot({
    token,
    principalKey,
    authorityKey,
    session,
    organizations,
    workspaces,
    activeWorkspace: activeContextWorkspace ?? effectiveActiveWorkspace,
  });

  useEffect(() => {
    return () => {
      resetActiveSessionSnapshot();
    };
  }, []);

  useEffect(() => {
    reconcileActiveRouteLoad(location.pathname, authorityKey);
  }, [location.pathname, authorityKey]);

  useEffect(() => {
    if (loginArea || !authorityKey) return;
    const hasDeferredMatch = matches.some(match => {
      const matchRecord = match as { loaderData?: unknown; data?: unknown };
      const data = (matchRecord.loaderData ?? matchRecord.data) as
        | { status?: string; reason?: string }
        | null
        | undefined;
      if (!data || data.status !== 'deferred') return false;
      if (data.reason === 'workspace-pending' || location.pathname.startsWith('/workspaces/')) {
        return authorityWorkspacesReady;
      }
      return data.reason === 'unauthenticated';
    });
    if (!hasDeferredMatch) return;
    if (supplierArea && authorizedProviders.length > 0) {
      const parts = location.pathname.split('/');
      const index = parts[1] === 'admin' ? 3 : 2;
      if (parts[index - 1] === 'providers' || parts[index - 1] === 'suppliers') {
        const provider = resolveProvider(decodeURIComponent(parts[index] ?? ''), authorizedProviders);
        if (provider?.slug && parts[index] !== provider.slug) {
          return;
        }
      }
    }
    if (authorityWorkspacesReady && effectiveActiveWorkspace) {
      const preferredSegment = workspacePathSegment(effectiveActiveWorkspace, workspaces);
      if (!usesSelectedWorkspace && location.pathname.startsWith('/workspaces/')) {
        const currentSegment = location.pathname.split('/').filter(Boolean)[1];
        if (currentSegment && currentSegment !== preferredSegment) {
          return;
        }
      } else if (usesSelectedWorkspace) {
        const requested = new URLSearchParams(location.search).get('workspace');
        if (requested && requested !== preferredSegment) {
          return;
        }
      }
    }
    notifySessionSnapshotReady();
  }, [
    authorityKey,
    authorityWorkspacesReady,
    authorizedProviders,
    effectiveActiveWorkspace,
    location.pathname,
    location.search,
    loginArea,
    matches,
    supplierArea,
    usesSelectedWorkspace,
    workspaces,
  ]);

  useEffect(() => {
    const triggerRevalidate = () => {
      if (revalidatorRef.current.state === 'idle') {
        void revalidatorRef.current.revalidate();
      }
    };
    const unsubMutations = subscribeMutations(triggerRevalidate);
    const unsubSession = subscribeSessionSnapshot(triggerRevalidate);
    return () => {
      unsubMutations();
      unsubSession();
    };
  }, []);

  useEffect(() => {
    if (!token || !authorityKey) return;
    return scheduleWorkspaceWarmup({
      token,
      principalKey,
      authorityKey,
      session,
      organizations,
      workspaces,
      activeWorkspace: activeContextWorkspace ?? effectiveActiveWorkspace,
    });
  }, [
    token,
    principalKey,
    authorityKey,
    session,
    organizations,
    workspaces,
    activeContextWorkspace,
    effectiveActiveWorkspace,
  ]);

  const gatewayStatus: GatewayStatus =
    health?.status === 'ok' ? 'online' : healthChecked ? 'offline' : 'checking';

  const context = useMemo<DashboardContext>(
    () => ({
      appearance,
      sessionChecked,
      token,
      session,
      roleSwitch,
      updateProfile,
      providerDirectory: authorizedProviders,
      providerDirectoryLoading,
      providerDirectoryError,
      reloadProviderDirectory,
      organizations,
      organization,
      selectOrganization,
      organizationSwitching,
      organizationSwitchError,
      createOrganization,
      renameOrganization,
      joinOrganization,
      acceptInvitation,
      openCreateOrganization,
      workspaces,
      workspace: activeContextWorkspace,
      workspaceLoading,
      reloadWorkspaces,
      workspaceError: effectiveWorkspaceError,
      selectWorkspace,
      createWorkspace,
      applyWorkspaceRename,
      deleteWorkspace,
      chatKeys,
      rememberChatKey,
      forgetChatKey,
      draftToken,
      setDraftToken,
      models,
      health,
      gatewayStatus,
      error,
      connect,
      connectWithToken: authenticate,
      signOut,
      modelsLoading,
      modelsError,
      refreshModels,
      refreshWorkspace,
    }),
    [
      appearance,
      sessionChecked,
      token,
      session,
      roleSwitch,
      updateProfile,
      authorizedProviders,
      providerDirectoryLoading,
      providerDirectoryError,
      reloadProviderDirectory,
      organizations,
      organization,
      selectOrganization,
      organizationSwitching,
      organizationSwitchError,
      createOrganization,
      renameOrganization,
      joinOrganization,
      acceptInvitation,
      openCreateOrganization,
      workspaces,
      activeContextWorkspace,
      workspaceLoading,
      reloadWorkspaces,
      effectiveWorkspaceError,
      selectWorkspace,
      createWorkspace,
      applyWorkspaceRename,
      deleteWorkspace,
      chatKeys,
      rememberChatKey,
      forgetChatKey,
      draftToken,
      setDraftToken,
      models,
      health,
      gatewayStatus,
      error,
      connect,
      authenticate,
      signOut,
      modelsLoading,
      modelsError,
      refreshModels,
      refreshWorkspace,
    ],
  );

  const canKeepSettingsBackground = Boolean(token) && gatewayStatus === 'online' && gateway.everConnected && (supplierArea || (!effectiveWorkspaceError && !workspaceLoading && authorityWorkspacesReady));
  const settingsBackground = useSettingsBackground(routeMeta, authorityKey, context, activeWorkspacePath, canKeepSettingsBackground);
  const shown = settingsBackground.shown;
  // Route metadata already localizes labels; resource names must stay verbatim.
  const shownTitle = shown.title;
  const routeTitleController = useMemo(
    () => ({ pathname: shown.location.pathname, setOverride: setRouteTitleOverride }),
    [shown.location.pathname],
  );

  const sidebarViewportWidth = useRef(typeof window !== 'undefined' ? window.innerWidth : sidebarBreakpoint);
  const [phoneNavigation, setPhoneNavigation] = useState(
    () => typeof window !== 'undefined' && window.innerWidth <= 580,
  );
  const [sidebarOpen, setSidebarOpen] = useState(
    () => typeof window !== 'undefined' && window.innerWidth >= sidebarBreakpoint,
  );
  const toggleRef = useRef<HTMLButtonElement>(null);
  const sidebarRef = useRef<HTMLDivElement>(null);

  const hasSidebar = true;
  const modelFiltersAvailable = false;
  const legacySettings = useMemo(
    () =>
      settingsArea
        ? null
        : legacySettingsTarget(location.pathname, location.search, location.hash, session),
    [settingsArea, location.pathname, location.search, location.hash, session?.kind],
  );
  // Navigate compares its state prop by identity. Keep it stable so a render
  // that happens before the redirect commits cannot enqueue the same
  // navigation repeatedly.
  const legacySettingsState = useMemo(() => {
    if (!legacySettings) return null;
    return location.state && typeof location.state === 'object'
      ? { ...location.state, settingsReturnTo: legacySettings.returnTo }
      : { settingsReturnTo: legacySettings.returnTo };
  }, [legacySettings?.returnTo, location.state]);

  const [lastGenerationsHref, setLastGenerationsHref] = useState('/generations');
  useEffect(() => {
    setLastGenerationsHref('/generations');
  }, [token]);
  useEffect(() => {
    if (location.pathname !== '/generations' && !location.pathname.startsWith('/generations/')) return;
    const params = new URLSearchParams(location.search);
    if (
      (location.pathname.startsWith('/generations/') && location.pathname !== '/generations/') ||
      params.get('session') ||
      params.get('video-session') ||
      params.get('job') ||
      params.get('intent')
    ) {
      setLastGenerationsHref(`${location.pathname}${location.search}`);
    } else {
      setLastGenerationsHref('/generations');
    }
  }, [location.pathname, location.search]);
  const defaultGenerationsHref = activeContextWorkspace
    ? `/generations?workspace=${encodeURIComponent(workspacePathSegment(activeContextWorkspace, workspaces))}`
    : '/generations';
  const generationsHref = lastGenerationsHref === '/generations' ? defaultGenerationsHref : lastGenerationsHref;

  useEffect(() => {
    const closeOnCompactViewport = () => {
      const width = window.innerWidth;
      setPhoneNavigation(width <= 580);
      if (sidebarViewportWidth.current >= sidebarBreakpoint && width < sidebarBreakpoint) {
        setSidebarOpen(false);
        if (sidebarRef.current?.contains(document.activeElement)) toggleRef.current?.focus();
      }
      sidebarViewportWidth.current = width;
    };
    window.addEventListener('resize', closeOnCompactViewport);
    return () => window.removeEventListener('resize', closeOnCompactViewport);
  }, []);

  const publicModelsAllowed =
    publicModelsArea && !new URLSearchParams(location.search).get('workspace')?.trim();

  useEffect(() => {
    if (!loginArea && !publicModelsAllowed && !publicPricingArea && !token && sessionChecked) {
      navigate('/login', { state: { from: location.pathname + location.search + location.hash }, replace: true });
    }
  }, [loginArea, publicModelsAllowed, publicPricingArea, token, sessionChecked, navigate, location.pathname, location.search, location.hash]);

  const previousPathnameRef = useRef(location.pathname);
  useEffect(() => {
    if (previousPathnameRef.current === location.pathname) return;
    previousPathnameRef.current = location.pathname;
    if (document.querySelector('[role="dialog"], [role="menu"]')) return;
    const active = document.activeElement;
    const contentEl = document.getElementById('dashboard-content');
    if (contentEl && active instanceof HTMLElement && active.closest('a[href]') && !contentEl.contains(active)) {
      contentEl.focus({ preventScroll: true });
    }
  }, [location.pathname]);

  const handleLinkIntentPrefetch = useCallback((event: PointerEvent<HTMLElement> | FocusEvent<HTMLElement>) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const anchor = target.closest('a[href]');
    if (!(anchor instanceof HTMLAnchorElement)) return;
    if (anchor.target && anchor.target !== '_self') return;
    if (anchor.hasAttribute('download')) return;
    const rawHref = anchor.getAttribute('href');
    if (!rawHref || rawHref.startsWith('#') || rawHref.startsWith('mailto:') || rawHref.startsWith('tel:')) return;
    try {
      const url = new URL(rawHref, window.location.origin);
      if (url.origin !== window.location.origin) return;
      prefetchRouteIntent({ pathname: url.pathname, search: url.search });
    } catch {
      /* Ignore malformed hrefs. */
    }
  }, []);

  const signOutFailure = (
    <SignOutFailureDialog open={signOutFailed} onOpenChange={setSignOutFailed} onRetry={() => void signOut()} />
  );
  const gatewayOutage = (
    <GatewayOutageDialog
      open={gatewayStatus === 'offline'}
      checking={gateway.checking}
      onRetry={() => void gateway.check()}
    />
  );

  if (publicPricingArea) {
    return (
      <>
        {gatewayOutage}
        {signOutFailure}
        <Outlet context={context} />
      </>
    );
  }
  if (publicModelsAllowed && !token) {
    if (!sessionChecked) {
      return (
        <>
          {gatewayOutage}
          {signOutFailure}
          <RouterPending />
        </>
      );
    }
    return (
      <>
        {gatewayOutage}
        {signOutFailure}
        <Outlet context={context} />
      </>
    );
  }
  if (!loginArea && !token) {
    return (
      <>
        {gatewayOutage}
        {signOutFailure}
        <RouterPending />
      </>
    );
  }
  if (location.pathname === '/connect' && token) return <Outlet context={context} />;
  if (loginArea || (inviteArea && token)) return <div className="dashboard-login-shell"><Outlet context={context} /></div>;

  if (legacySettings) {
    return <Navigate replace state={legacySettingsState ?? undefined} to={legacySettings.to} />;
  }

  return (
    <>{settingsBackground.wrap(<ShellNavigationContext.Provider value={{context: {...context, workspace: activeContextWorkspace ?? effectiveActiveWorkspace}, workspacePath: activeWorkspacePath, modelsHref, generationsHref, onCreateWorkspace: () => setWorkspaceCreateOpen(true)}}><SidebarProvider
      open={sidebarOpen}
      onOpenChange={setSidebarOpen}
      className={shown.adminArea ? 'app-shell is-admin-shell' : 'app-shell'}
      onPointerOver={handleLinkIntentPrefetch}
      onFocusCapture={handleLinkIntentPrefetch}
      style={
        {
          '--sidebar-width': 'var(--context)',
          '--sidebar-width-icon': 'var(--workspace-sidebar-icon-width)',
          '--sidebar-width-mobile': 'var(--context)',
        } as CSSProperties
      }
    >
      <SidebarRouteDismiss />
      <a className="dashboard-skip" href="#dashboard-content">
        {t('Skip to content', '跳转到主内容')}
      </a>
      <WorkspaceCreateDialog
        context={context}
        open={workspaceCreateOpen}
        onOpenChange={setWorkspaceCreateOpen}
      />
      <OrganizationCreateDialog
        context={context}
        open={organizationCreateOpen}
        onOpenChange={setOrganizationCreateOpen}
      />
      {hasSidebar && (
        <ShellSidebar
          sidebarRef={sidebarRef}
          toggleRef={toggleRef}
          adminArea={shown.adminArea}
          activityArea={shown.activityArea}
          settingsArea={shown.settingsArea}
          supplierArea={shown.supplierArea}
          contextual={shown.activityArea || shown.settingsArea || shown.supplierManagement || shown.destination === 'Workspace'}
          creationAvailable
          context={context}
          activeWorkspacePath={activeWorkspacePath}
          models={models}
          activePath={shown.activePath}
          onCreateWorkspace={() => setWorkspaceCreateOpen(true)}
        />
      )}
      <SidebarInset className="main-panel">
        {phoneNavigation && !hasSidebar && !shown.isGlobalChat && (
          <nav className="mobile-product-navigation" aria-label={uiT('Product navigation')}>
            <ProductRailLink to={activeWorkspacePath} aria-label={uiF('{0} home', [branding.display_name])}>
              <img src={logo} alt="" />
            </ProductRailLink>
            <AccountMenu context={context} workspacePath={activeWorkspacePath} supplierArea={shown.supplierArea} mobile />
          </nav>
        )}
        {!shown.isGlobalChat && (
          <ShellHeader
            toggleRef={toggleRef}
            hasSidebar={hasSidebar}
            modelFiltersAvailable={modelFiltersAvailable}
            supplierArea={shown.supplierArea}
            supplierManagement={shown.supplierManagement}
            destination={shown.destination}
            settingsArea={shown.settingsArea}
            activityArea={shown.activityArea}
            adminArea={shown.adminArea}
            workspaceDirectoryArea={shown.workspaceDirectoryArea}
            phoneNavigation={phoneNavigation}
            brandingName={branding.display_name}
            logo={logo}
            activeWorkspacePath={activeWorkspacePath}
            activePath={shown.activePath}
            organization={organization}
            workspace={effectiveActiveWorkspace}
            workspaces={workspaces}
            selectWorkspace={selectWorkspace}
            activeNavigation={shown.activeNavigation}
            scopedNavigation={shown.scopedNavigation}
            adminSupplierId={shown.adminSupplierId}
            adminSupplierName={adminSupplierName}
            providerDirectoryLoading={providerDirectoryLoading}
            platform={shown.platform}
            modelsHref={modelsHref}
            title={shownTitle}
            routeTitleOverride={routeTitleOverride}
          />
        )}
        <PageHeaderRouteTitleContext.Provider value={routeTitleController}>
        <div className="page-content" id="dashboard-content" tabIndex={-1}>
          {gatewayStatus === 'checking' && (
            <WorkspaceShellSkeleton label={t('Connecting to your workspace…', '正在连接工作空间…')} />
          )}
          {gatewayOutage}
          {signOutFailure}
          {gateway.everConnected && (
            <div className="gateway-route-content" hidden={gatewayStatus !== 'online'}>
              {(!settingsArea || settingsBackground.hasBackground) && <ShellSectionTabs context={context} />}
              {shown.adminSupplierId && Boolean(adminSupplierName) && (
                <AdminProviderTabs
                  adminSupplierId={shown.adminSupplierId}
                  operatingMode={session?.operating_mode}
                  gatewayStatus={gatewayStatus}
                />
              )}
                <div>
                  {token && !supplierArea && !settingsArea && effectiveWorkspaceError ? (
                    <WorkspaceRecovery problem={effectiveWorkspaceError} onRetry={reloadWorkspaces} />
                  ) : token && !supplierArea && !settingsArea && (workspaceLoading || !authorityWorkspacesReady) ? (
                    <WorkspaceShellSkeleton label={t('Loading workspace…', '正在加载工作空间…')} />
                  ) : (
                    <Suspense fallback={<p role="status" className="text-sm text-muted-foreground">{t('Loading page…', '正在加载页面…')}</p>}>
                      <TabResourceContext.Provider value={JSON.stringify([shown.location.pathname, effectiveActiveWorkspace?.id])}>
                        <Fragment key={authorityKey || 'anonymous'}>{settingsBackground.content ?? (settingsBackground.pendingReturn ? <WorkspaceShellSkeleton label={t('Opening workspace…', '正在打开工作空间…')} /> : null)}</Fragment>
                      </TabResourceContext.Provider>
                    </Suspense>
                  )}
                </div>
            </div>
          )}
        </div>
        </PageHeaderRouteTitleContext.Provider>
      </SidebarInset>
    {(settingsArea || settingsBackground.openingSettings) && settingsBackground.renderModal(<SettingsDialog context={context} pendingSection={settingsBackground.pendingSection}>{settingsBackground.openingSettings ? <FormSectionSkeleton fields={3} label={t('Opening settings…', '正在打开设置…')} /> : settingsBackground.settingsOutlet}</SettingsDialog>)}</SidebarProvider></ShellNavigationContext.Provider>)}</>
  );
}
