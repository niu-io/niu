import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState, type RefObject } from 'react';
import { NavLink, useLocation } from 'react-router';
import {
  IconLayoutSidebarLeftCollapse as PanelLeftClose,
  IconLayoutSidebarLeftExpand as PanelLeftOpen,
  IconSelector as ChevronsUpDown,
} from '@tabler/icons-react';
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbSeparator,
} from '@/components/ui/breadcrumb';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useSidebar } from '@/components/ui/sidebar';
import { cn } from '@/lib/utils';
import type { RouteTitleOverride } from '@/components/PageHeader';
import type { Organization, Workspace } from './dashboard-context';
import { useLocale } from './ui-locale';
import { navigation } from './navigation';
import ProductRailLink from './ProductRailLink';
import { workspaceDisplayName } from './workspace-route';

type NavItem = (typeof navigation)[number];

function WorkspaceSidebarToggle({
  buttonRef,
  supplierArea = false,
  modelsArea = false,
  settingsArea = false,
  activityArea = false,
  adminArea = false,
}: {
  buttonRef: RefObject<HTMLButtonElement | null>;
  supplierArea?: boolean;
  modelsArea?: boolean;
  settingsArea?: boolean;
  activityArea?: boolean;
  adminArea?: boolean;
}) {
  const { t: uiT } = useUILocale();
  const { t } = useLocale();
  const { isMobile, openMobile, state, toggleSidebar } = useSidebar();
  if (!isMobile && !modelsArea) return null;
  const expanded = isMobile ? openMobile : state === 'expanded';
  const targetArea = adminArea
    ? uiT("admin navigation")
    : activityArea
      ? uiT("activity navigation")
      : settingsArea
        ? uiT("settings navigation")
        : modelsArea
          ? uiT("model filters")
          : supplierArea
            ? uiT("provider navigation")
            : uiT("workspace navigation");
  const controlsId = adminArea
    ? 'admin-navigation'
    : activityArea
      ? 'activity-navigation'
      : settingsArea
        ? 'settings-navigation'
        : modelsArea
          ? 'model-filters'
          : supplierArea
            ? 'supplier-navigation'
            : 'workspace-navigation';

  return (
    <Button
      ref={buttonRef}
      type="button"
      variant="ghost"
      size="icon"
      className="sidebar-toggle"
      onClick={toggleSidebar}
      aria-expanded={expanded}
      aria-controls={controlsId}
      aria-label={`${expanded ? uiT("Collapse") : uiT("Expand")} ${targetArea}`}
      title={expanded ? t('Collapse navigation', '收起导航') : t('Expand navigation', '展开导航')}
    >
      {expanded ? <PanelLeftClose aria-hidden="true" /> : <PanelLeftOpen aria-hidden="true" />}
    </Button>
  );
}

export default function ShellHeader({
  toggleRef,
  hasSidebar,
  modelFiltersAvailable,
  supplierArea,
  supplierManagement,
  destination,
  settingsArea,
  activityArea,
  adminArea,
  workspaceDirectoryArea,
  phoneNavigation,
  brandingName,
  logo,
  activeWorkspacePath,
  activePath,
  organization,
  workspace,
  workspaces,
  selectWorkspace,
  adminSupplierId,
  adminSupplierName,
  providerDirectoryLoading = false,
  platform,
  modelsHref,
  title,
  routeTitleOverride = null,
}: {
  toggleRef: RefObject<HTMLButtonElement | null>;
  hasSidebar: boolean;
  modelFiltersAvailable: boolean;
  supplierArea: boolean;
  supplierManagement: boolean;
  destination: string;
  settingsArea: boolean;
  activityArea: boolean;
  adminArea: boolean;
  workspaceDirectoryArea: boolean;
  phoneNavigation: boolean;
  brandingName: string;
  logo: string;
  activeWorkspacePath: string;
  activePath: string;
  organization?: Organization | null;
  workspace: Workspace | null;
  workspaces: Workspace[];
  selectWorkspace: (next: Workspace) => void;
  activeNavigation: NavItem | undefined;
  scopedNavigation: NavItem[];
  adminSupplierId: string;
  adminSupplierName: string;
  providerDirectoryLoading?: boolean;
  platform: boolean;
  modelsHref: string;
  title: string;
  routeTitleOverride?: RouteTitleOverride | null;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const { t } = useLocale();
  const location = useLocation();
  const { state: sidebarState } = useSidebar();
  const trimmedPath = location.pathname.replace(/\/+$/, '');
  const activeRouteTitleOverride =
    routeTitleOverride && routeTitleOverride.pathname === location.pathname
      ? routeTitleOverride.title
      : null;
  const isProviderOverview = Boolean(
    adminSupplierId && (
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}`
    ),
  );
  const isProviderTabSurface = Boolean(
    isProviderOverview ||
    (adminSupplierId && (
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/settings` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/keys` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/models` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/offers` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/usage` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/consumption` ||
      trimmedPath === `/admin/providers/${encodeURIComponent(adminSupplierId)}/settlements` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/keys` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/models` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/offers` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/usage` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/consumption` ||
      trimmedPath === `/admin/suppliers/${encodeURIComponent(adminSupplierId)}/settlements`
    )),
  );
  useEffect(() => {
    if (!adminSupplierId || !adminSupplierName) return;
    document.title = isProviderOverview
      ? `${adminSupplierName} · ${brandingName}`
      : `${title} · ${adminSupplierName} · ${brandingName}`;
  }, [adminSupplierId, adminSupplierName, brandingName, isProviderOverview, title]);
  const headerRef = useRef<HTMLElement>(null);
  const tabsHost = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const host = tabsHost.current;
    if (!host) return;
    function revealSelectedTab() {
      if (!host || host.scrollWidth <= host.clientWidth) return;
      const tab = host.querySelector('[role="tab"][aria-selected="true"]');
      if (!tab) return;
      const bounds = host.getBoundingClientRect();
      const selected = tab.getBoundingClientRect();
      if (selected.right > bounds.right) host.scrollLeft += selected.right - bounds.right;
      else if (selected.left < bounds.left) host.scrollLeft -= bounds.left - selected.left;
    }
    const selection = new MutationObserver(revealSelectedTab);
    selection.observe(host, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-selected'] });
    const size = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(revealSelectedTab);
    size?.observe(host);
    revealSelectedTab();
    return () => { selection.disconnect(); size?.disconnect(); };
  }, []);
  const [scrolled, setScrolled] = useState(false);

  useEffect(() => {
    const scroller = headerRef.current?.closest<HTMLElement>('.main-panel') ?? null;
    const syncScroll = () => {
      const panelTop = scroller ? scroller.scrollTop : 0;
      setScrolled(panelTop > 8 || window.scrollY > 8);
    };
    syncScroll();
    scroller?.addEventListener('scroll', syncScroll, { passive: true });
    window.addEventListener('scroll', syncScroll, { passive: true });
    return () => {
      scroller?.removeEventListener('scroll', syncScroll);
      window.removeEventListener('scroll', syncScroll);
    };
  }, [location.pathname]);

  const scopedWorkspaces = organization
    ? workspaces.filter(item => item.organization_id === organization.id)
    : workspaces;
  const headerWorkspaces = scopedWorkspaces.length ? scopedWorkspaces : workspaces;

  return (
    <header ref={headerRef} className="dashboard-page-header" data-scrolled={scrolled ? 'true' : undefined}>
      {(hasSidebar || modelFiltersAvailable) && (
        <WorkspaceSidebarToggle
          buttonRef={toggleRef}
          supplierArea={supplierArea}
          settingsArea={settingsArea}
          activityArea={activityArea}
          adminArea={adminArea}
        />
      )}
      {phoneNavigation && hasSidebar && (
        <ProductRailLink className="mobile-header-brand" to={activeWorkspacePath} aria-label={uiF("{0} home", [brandingName])}>
          <img src={logo} alt="" />
        </ProductRailLink>
      )}
      {destination === 'Workspace' && !workspaceDirectoryArea && !supplierArea && !adminArea ? (
        <Breadcrumb aria-label={uiT("Breadcrumb")} className="breadcrumbs">
          <BreadcrumbList data-workspace-trail="" className="flex-nowrap gap-1 sm:gap-2.5">
            <BreadcrumbItem className="min-w-0 overflow-hidden gap-0">
              <BreadcrumbLink asChild>
                <ProductRailLink
                  className="max-w-[42vw] min-w-0 shrink truncate sm:max-w-64"
                  to={activeWorkspacePath}
                >
                  {workspace ? workspaceDisplayName(workspace.name) : t('Workspace', '工作空间')}
                </ProductRailLink>
              </BreadcrumbLink>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    className={cn('size-6 shrink-0', sidebarState === 'expanded' && 'min-[960px]:hidden')}
                    aria-label={uiT("Switch workspace in header")}
                    disabled={!headerWorkspaces.length}
                  >
                    <ChevronsUpDown className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuLabel>{t('Workspaces', '工作空间')}</DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    value={workspace?.id ?? ''}
                    onValueChange={id => {
                      const next = headerWorkspaces.find(item => item.id === id);
                      if (next) selectWorkspace(next);
                    }}
                  >
                    {headerWorkspaces.map(item => {
                      const displayName = workspaceDisplayName(item.name);
                      const hasDuplicateName = headerWorkspaces.filter(candidate => workspaceDisplayName(candidate.name) === displayName).length > 1;
                      const slugLabel = hasDuplicateName && (item.slug || item.route_slug) ? ` · ${item.slug || item.route_slug}` : '';
                      return (
                        <DropdownMenuRadioItem key={item.id} value={item.id}>
                          {displayName}{slugLabel}
                        </DropdownMenuRadioItem>
                      );
                    })}
                  </DropdownMenuRadioGroup>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem asChild>
                    <ProductRailLink to="/workspaces">{t('All workspaces', '所有工作空间')}</ProductRailLink>
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </BreadcrumbItem>
            <BreadcrumbSeparator>/</BreadcrumbSeparator>
            {activePath.startsWith('keys/') && (
              <>
                <BreadcrumbItem>
                  <BreadcrumbLink asChild>
                    <ProductRailLink to={`${activeWorkspacePath}/keys`}>
                      {t('Keys', '密钥')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator>/</BreadcrumbSeparator>
              </>
            )}
            {activePath.startsWith('models/') && (
              <>
                <BreadcrumbItem>
                  <BreadcrumbLink asChild>
                    <ProductRailLink to={`${activeWorkspacePath}/models${location.search}`}>
                      {t('Models', '模型')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator>/</BreadcrumbSeparator>
              </>
            )}
            {activePath.startsWith('routing/') && (
              <>
                <BreadcrumbItem>
                  <BreadcrumbLink asChild>
                    <ProductRailLink to={`${activeWorkspacePath}/routing`}>
                      {t('Routing', '模型路由')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator>/</BreadcrumbSeparator>
              </>
            )}
            {activePath.startsWith('evaluations/') && (
              <>
                <BreadcrumbItem>
                  <BreadcrumbLink asChild>
                    <ProductRailLink to={`${activeWorkspacePath}/evaluations`}>
                      {t('Evaluations', '评估')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator>/</BreadcrumbSeparator>
              </>
            )}
            {activePath.startsWith('events/') && (
              <>
                <BreadcrumbItem>
                  <BreadcrumbLink asChild>
                    <ProductRailLink to={`${activeWorkspacePath}/events`}>
                      {t('Events', '事件订阅')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator>/</BreadcrumbSeparator>
              </>
            )}
            <BreadcrumbItem className="min-w-0">
              <h1 key={location.pathname} className="dashboard-route-title">{activeRouteTitleOverride ?? title}</h1>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
      ) : adminSupplierId ? (
        <Breadcrumb aria-label={uiT("Breadcrumb")} className="breadcrumbs">
          <BreadcrumbList className="flex-nowrap gap-1.5 sm:gap-2.5">
            <BreadcrumbItem className="hidden sm:inline-flex">
              <BreadcrumbLink asChild>
                <ProductRailLink to="/admin/providers">{t('Providers', '供应商')}</ProductRailLink>
              </BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator className="hidden sm:block" />
            {!adminSupplierName && !providerDirectoryLoading ? (
              <BreadcrumbItem className="min-w-0">
                <h1 key={location.pathname} className="dashboard-route-title truncate" aria-current="page">
                  {activeRouteTitleOverride ?? title}
                </h1>
              </BreadcrumbItem>
            ) : isProviderTabSurface ? (
              <BreadcrumbItem className="min-w-0">
                <h1 key={location.pathname} className="dashboard-route-title truncate" aria-current="page">
                  {activeRouteTitleOverride ?? (adminSupplierName || t('Loading Provider…', '正在加载供应商…'))}
                </h1>
              </BreadcrumbItem>
            ) : (
              <>
                <BreadcrumbItem className="min-w-0">
                  <BreadcrumbLink asChild>
                    <ProductRailLink
                      className="max-w-44 truncate sm:max-w-none"
                      to={`/admin/providers/${encodeURIComponent(adminSupplierId)}`}
                    >
                      {adminSupplierName || t('Loading Provider…', '正在加载供应商…')}
                    </ProductRailLink>
                  </BreadcrumbLink>
                </BreadcrumbItem>
                <BreadcrumbSeparator />
                <BreadcrumbItem className="min-w-0">
                  <h1 key={location.pathname} className="dashboard-route-title truncate" aria-current="page">
                    {activeRouteTitleOverride ?? title}
                  </h1>
                </BreadcrumbItem>
              </>
            )}
          </BreadcrumbList>
        </Breadcrumb>
      ) : location.pathname.startsWith('/admin/customers/') ? (
        <Breadcrumb aria-label={uiT("Breadcrumb")} className="breadcrumbs">
          <BreadcrumbList className="flex-nowrap gap-1.5 sm:gap-2.5">
            <BreadcrumbItem className="hidden sm:inline-flex">
              <BreadcrumbLink asChild>
                <ProductRailLink to={{ pathname: '/admin/customers', search: location.state?.customerDirectorySearch ?? '' }}>{t('Customers', '客户管理')}</ProductRailLink>
              </BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator className="hidden sm:block" />
            <BreadcrumbItem className="min-w-0">
              <h1 key={location.pathname} className="dashboard-route-title truncate" aria-current="page">
                {activeRouteTitleOverride ?? title}
              </h1>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
      ) : (
        <Breadcrumb aria-label={uiT("Breadcrumb")} className="breadcrumbs">
          <BreadcrumbList className="flex-nowrap gap-1.5 sm:gap-2.5">
            {(settingsArea ||
              !(
                adminArea ||
                workspaceDirectoryArea ||
                destination === 'Global' ||
                destination === 'Models' ||
                (supplierArea && !supplierManagement)
              )) && (
              <>
                <BreadcrumbItem className="hidden sm:inline-flex">
                  <span>
                    {settingsArea
                      ? ['organization', 'members', 'billing', 'payments'].includes(location.pathname.split('/')[2] ?? '')
                        ? t('Organization settings', '组织设置')
                        : t('Account settings', '账户设置')
                      : supplierArea
                        ? t('Providers', '模型供应商')
                        : platform
                          ? t('Platform', '平台')
                          : t('Workspace', '工作空间')}
                  </span>
                </BreadcrumbItem>
                <BreadcrumbSeparator className="hidden sm:block">/</BreadcrumbSeparator>
              </>
            )}
            <BreadcrumbItem className="min-w-0">
              <h1 key={location.pathname} className="dashboard-route-title">
                {activeRouteTitleOverride ? (
                  activeRouteTitleOverride
                ) : destination === 'Models' && activePath.startsWith('models/') ? (
                  <NavLink to={modelsHref + location.search}>
                    {t('Models', '模型')}
                  </NavLink>
                ) : (
                  title
                )}
              </h1>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
      )}
      <div
        ref={tabsHost}
        id="dashboard-page-tabs"
        className="dashboard-page-tabs"
      />
      <div
        id="dashboard-page-actions"
        className="dashboard-page-actions"
      />
    </header>
  );
}
