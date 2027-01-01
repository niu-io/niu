import { Empty, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { Area, AreaChart, YAxis } from 'recharts';
import { ChartContainer, ChartTooltip, ChartTooltipContent } from '@/components/ui/chart';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { IconBuildings, IconDotsVertical, IconPlus, IconSettings, IconList, IconKey, IconUsers } from '@tabler/icons-react';
import type { DashboardContext } from '@/shell/dashboard-context';
import { organizationDisplayName, workspaceDisplayName, workspacePathSegment } from '@/shell/workspace-route';
import { WorkspaceCreateDialog } from '@/shell/WorkspaceSwitcher';
import { useLocale } from '@/shell/ui-locale';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Table, TableHeader, TableBody, TableHead, TableRow, TableCell } from '@/components/ui/table';
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem } from '@/components/ui/dropdown-menu';

export default function WorkspaceDirectory({context}: {context: DashboardContext}) {
  const navigate = useNavigate();
  const { t: uiT, format: uiF } = useUILocale();
  const { locale, isZh, t } = useLocale();
  const [creating, setCreating] = useState(false);
  const canCreate = Boolean(context.session?.permissions.write && (context.session.kind === 'installation' || context.session.operator?.project_id === null));
  const date = (value: number) => new Intl.DateTimeFormat(locale, {month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC'}).format(value);
  const headerAction = (canCreate || context.openCreateOrganization) ? <>
    {context.openCreateOrganization ? (
      <Button variant="outline" size="sm" className="header-icon-action" data-create="organization" aria-label={t('Create organization', '创建组织')} title={t('Create organization', '创建组织')} onClick={context.openCreateOrganization}>
        <IconBuildings aria-hidden="true" />
        <span>{t('Create organization', '创建组织')}</span>
      </Button>
    ) : null}
    {canCreate ? (
      <Button size="sm" className="header-icon-action" data-create="workspace" aria-label={uiT("Create workspace")} title={t('Create workspace', '创建工作空间')} onClick={() => setCreating(true)}>
        <IconPlus aria-hidden="true"/>
        <span>{t('Create workspace', '创建工作空间')}</span>
      </Button>
    ) : null}
  </> : undefined;
  return <>
    <PageHeader title={t('Workspaces', '工作空间')} action={headerAction} />
    {context.workspaceLoading ? <TableSkeleton columns={5} rows={4} label={t('Loading workspaces…', '正在加载工作空间…')} />
      : context.workspaceError ? <div role="alert" className="grid justify-items-start gap-3"><p>{t('Could not load your workspaces.', '无法加载您的工作空间。')}</p><Button variant="secondary" onClick={context.reloadWorkspaces}>{t('Try again', '重试')}</Button></div>
      : context.workspaces.length === 0 ? <Empty><EmptyHeader><EmptyMedia variant="icon"><IconBuildings size={18} aria-hidden="true" /></EmptyMedia><EmptyTitle>{t('No workspaces available.', '暂无可用工作空间。')}</EmptyTitle></EmptyHeader></Empty>
      : <Table aria-label={uiT("Workspaces")}>
        <TableHeader><TableRow><TableHead>{t('Name', '名称')}</TableHead><TableHead className="hidden sm:table-cell text-right">{t('Active keys', '有效密钥')}</TableHead><TableHead className="hidden sm:table-cell text-right">{t('Requests · 30 days', '近 30 天请求数')}</TableHead><TableHead className="hidden sm:table-cell">{t('Last request', '最近请求')}</TableHead><TableHead className="w-12 text-right"><span className="sr-only">{t('Actions', '操作')}</span></TableHead></TableRow></TableHeader>
        <TableBody>{(() => {
          const orgById = new Map(context.organizations.map(item => [item.id, item]));
          const showOrganization =
            context.organizations.length > 1 ||
            new Set(context.workspaces.map(item => item.organization_id)).size > 1;
          return context.workspaces.map(workspace => {
          const name = workspaceDisplayName(workspace.name);
          const path = `/workspaces/${workspacePathSegment(workspace, context.workspaces)}`;
          const orgMeta = orgById.get(workspace.organization_id);
          return <TableRow key={workspace.id} className="cursor-pointer" onClick={event => { if (shouldIgnoreRowNavigation(event)) return; void navigate(path); }}>
            <TableCell className="whitespace-normal min-w-48"><Link to={path} className="font-medium break-words">{name}</Link>{workspace.is_default && <Badge variant="secondary" className="ml-2">{t('Default', '默认')}</Badge>}
              {showOrganization && <p className="mt-1 text-xs text-muted-foreground">{organizationDisplayName(workspace.organization_name, orgMeta?.account_kind)}</p>}

              {workspace.created_at_ms != null && <p className="mt-1 text-xs text-muted-foreground">{isZh ? `创建于 ${date(workspace.created_at_ms)}` : uiF("Created {0}", [date(workspace.created_at_ms)])}</p>}
              <dl className="mt-3 grid grid-cols-2 gap-x-4 gap-y-2 text-xs sm:hidden">
                <div><dt className="text-muted-foreground">{t('Active keys', '有效密钥')}</dt><dd className="mt-1"><Link className="hover:underline" to={`${path}/keys`}>{workspace.active_key_count?.toLocaleString(locale) ?? t('Unavailable', '不可用')}</Link></dd></div>
                <div><dt className="text-muted-foreground">{t('Requests · 30 days', '近 30 天请求数')}</dt><dd className="mt-1"><Link className="hover:underline" to={`${path}/executions`}>{workspace.requests_30d?.toLocaleString(locale) ?? t('Unavailable', '不可用')}</Link></dd></div>
                <div className="col-span-2"><dt className="text-muted-foreground">{t('Last request', '最近请求')}</dt><dd className="mt-1">{workspace.last_request_at_ms != null ? date(workspace.last_request_at_ms) : workspace.requests_30d == null ? t('Unavailable', '不可用') : t('No requests yet', '暂无请求')}</dd></div>
              </dl>
            </TableCell>
            <TableCell className="hidden sm:table-cell text-right tabular-nums"><Link className="hover:underline tabular-nums" to={`${path}/keys`}>{workspace.active_key_count?.toLocaleString(locale) ?? t('Unavailable', '不可用')}</Link></TableCell>
            <TableCell className="hidden sm:table-cell text-right tabular-nums"><Link className="hover:underline tabular-nums" to={`${path}/executions`}>{workspace.requests_30d?.toLocaleString(locale) ?? t('Unavailable', '不可用')}</Link>{workspace.requests_by_day?.some(point => point.request_count > 0) ? <ChartContainer config={{request_count:{label:t('Requests', '请求数'),color:'var(--chart-1)'}}} className="mt-1.5 ml-auto h-8 w-36" aria-label={uiF("Daily requests for {0} · past 30 calendar days · UTC", [name])}><AreaChart accessibilityLayer data={workspace.requests_by_day}><YAxis domain={[0, (max: number) => Math.max(max, 1)]} hide /><ChartTooltip content={<ChartTooltipContent labelFormatter={(_label,payload) => payload[0]?.payload ? new Intl.DateTimeFormat(locale,{month:'short',day:'numeric',timeZone:'UTC'}).format(payload[0].payload.start_ms)+' UTC' : ''}/>}/><Area dataKey="request_count" type="monotone" strokeLinecap="round" strokeLinejoin="round" stroke="var(--color-request_count)" fill="var(--color-request_count)" fillOpacity={0.14} strokeWidth={1.5} isAnimationActive={false}/></AreaChart></ChartContainer> : null}</TableCell>
            <TableCell className="hidden sm:table-cell text-muted-foreground">{workspace.last_request_at_ms != null ? date(workspace.last_request_at_ms) : workspace.requests_30d == null ? t('Unavailable', '不可用') : t('No requests yet', '暂无请求')}</TableCell>
            <TableCell className="text-right align-top sm:align-middle"><DropdownMenu>
              <DropdownMenuTrigger asChild><Button variant="ghost" size="icon" aria-label={uiF("Actions for {0}", [name])}><IconDotsVertical aria-hidden="true"/></Button></DropdownMenuTrigger>
              <DropdownMenuContent align="end" collisionPadding={12}>
                <DropdownMenuItem asChild><Link to={`${path}/settings`}><IconSettings/>{t('Workspace settings', '工作空间设置')}</Link></DropdownMenuItem>
                <DropdownMenuItem asChild><Link to={`${path}/executions`}><IconList/>{t('View logs', '查看请求日志')}</Link></DropdownMenuItem>
                <DropdownMenuItem asChild><Link to={`${path}/keys`}><IconKey/>{t('Keys', '密钥')}</Link></DropdownMenuItem>
                {context.session?.permissions.manage_operators && <DropdownMenuItem asChild><Link to={`/settings/members?workspace=${encodeURIComponent(workspacePathSegment(workspace, context.workspaces))}`}><IconUsers/>{t('Members', '成员')}</Link></DropdownMenuItem>}
              </DropdownMenuContent>
            </DropdownMenu></TableCell>
          </TableRow>;
        }); })()}</TableBody>
      </Table>}
    <WorkspaceCreateDialog context={context} open={creating} onOpenChange={setCreating}/>
  </>;
}
