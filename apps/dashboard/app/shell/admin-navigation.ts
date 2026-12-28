import {
  IconActivity,
  IconAlertTriangle,
  IconChartLine,
  IconCpu,
  IconHistory,
  IconLayoutDashboard,
  IconServer2,
  IconSettings,
  IconShieldCheck,
  IconTag,
  IconUsers,
  type TablerIcon,
} from '@tabler/icons-react';

import type { AdminSession } from './dashboard-context';

export function canManageInstallationFilters(session?: AdminSession | null) {
  return session?.kind === 'installation' && session.permissions.manage_operators === true;
}

export type AdminNavItem = {
  to: string;
  labelEn: string;
  labelZh: string;
  icon: TablerIcon;
  end?: boolean;
  resaleOnly?: boolean;
  installationOnly?: boolean;
  badgeKey?: 'pendingRegistrations';
};

export type AdminNavGroup = {
  id: string;
  labelEn?: string;
  labelZh?: string;
  icon?: TablerIcon;
  items: AdminNavItem[];
};

const ADMIN_NAV_GROUPS: AdminNavGroup[] = [
  {
    id: 'supply-and-commercial',
    items: [
      { to: '/admin', labelEn: 'Overview', labelZh: '总览', icon: IconLayoutDashboard, end: true },
      { to: '/admin/providers', labelEn: 'Providers', labelZh: '供应商', icon: IconServer2 },
      { to: '/admin/routing', labelEn: 'Models', labelZh: '模型', icon: IconCpu },
      { to: '/admin/pricing', labelEn: 'Pricing', labelZh: '价格', icon: IconTag, resaleOnly: true },
      {
        to: '/admin/customers',
        labelEn: 'Customers',
        labelZh: '客户',
        icon: IconUsers,
        resaleOnly: true,
        badgeKey: 'pendingRegistrations',
      },
    ],
  },
  {
    id: 'finance-and-evidence',
    items: [
      { to: '/admin/reports', labelEn: 'Finance', labelZh: '财务', icon: IconChartLine, resaleOnly: true },
      { to: '/admin/requests', labelEn: 'Requests', labelZh: '请求', icon: IconActivity },
      { to: '/admin/incidents', labelEn: 'Incidents', labelZh: '故障', icon: IconAlertTriangle },
      { to: '/admin/audit', labelEn: 'Audit', labelZh: '审计', icon: IconHistory },
    ],
  },
  {
    id: 'platform',
    items: [
      { to: '/admin/filters', labelEn: 'Filters', labelZh: '过滤器', icon: IconShieldCheck, installationOnly: true },
      { to: '/admin/settings', labelEn: 'Settings', labelZh: '设置', icon: IconSettings },
    ],
  },
];

export function getAdminNavGroups(_operatingMode?: string, session?: AdminSession | null): AdminNavGroup[] {
  if (canManageInstallationFilters(session)) return ADMIN_NAV_GROUPS;
  return ADMIN_NAV_GROUPS.map(group => ({
    ...group,
    items: group.items.filter(item => !item.installationOnly),
  }));
}

export function isAdminNavItemActive(item: AdminNavItem, pathname: string): boolean {
  const clean = pathname.replace(/\/+$/, '') || '/';
  if (item.end) {
    return clean === item.to;
  }
  if (item.to === '/admin/providers') {
    return (
      clean === '/admin/providers' ||
      clean.startsWith('/admin/providers/') ||
      clean === '/admin/suppliers' ||
      clean.startsWith('/admin/suppliers/')
    );
  }
  if (item.to === '/admin/routing') {
    return (
      clean === '/admin/routing' ||
      clean.startsWith('/admin/routing/') ||
      clean === '/admin/pools' ||
      clean.startsWith('/admin/pools/') ||
      clean === '/admin/route-pools' ||
      clean.startsWith('/admin/route-pools/')
    );
  }
  if (item.to === '/admin/customers') {
    return (
      clean === '/admin/customers' ||
      clean.startsWith('/admin/customers/') ||
      clean === '/admin/registrations' ||
      clean.startsWith('/admin/registrations/')
    );
  }
  if (item.to === '/admin/settings') {
    return (
      clean === '/admin/settings' ||
      clean.startsWith('/admin/settings/') ||
      clean === '/admin/branding' ||
      clean.startsWith('/admin/branding/') ||
      clean === '/admin/payments' ||
      clean.startsWith('/admin/payments/')
    );
  }
  return clean === item.to || clean.startsWith(`${item.to}/`);
}

export function isAdminNavGroupActive(group: AdminNavGroup, pathname: string): boolean {
  return group.items.some(item => isAdminNavItemActive(item, pathname));
}
