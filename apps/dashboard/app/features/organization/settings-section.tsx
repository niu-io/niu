import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { WorkspaceCreateDialog, OrganizationCreateDialog } from '@/shell/WorkspaceSwitcher';
import type { DashboardContext } from '@/shell/dashboard-context';
import ConnectGate from '@/shell/ConnectGate';
import { prefetchRouteIntent } from '@/shell/prefetch';
import { organizationDisplayName, workspaceDisplayName, workspacePathSegment } from '@/shell/workspace-route';
import { settingsHref } from '@/features/account/settings-routes';
import { useLocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogFooter } from '@/components/ui/dialog';
import { IconDots, IconBuildings, IconPencil, IconPlus, IconSettings, IconUsers } from '@tabler/icons-react';
import { useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router';

/**
 * Canonical organization general settings. Member management and shared
 * credits remain dedicated Settings sections; this page links to them rather
 * than mounting a second copy of either management surface.
 */
export function OrganizationSettings({ context }: { context: DashboardContext }) {
  const { t: uiT, format: uiF } = useUILocale();
  const { t } = useLocale();
  const { organization, workspaces, session } = context;
  const [subview, setSubview] = useState<'workspace' | 'organization' | 'rename' | 'join' | null>(null);
  const subviewTrigger = useRef<HTMLButtonElement | null>(null);
  const organizationTrigger = useRef<HTMLButtonElement>(null);
  function closeSubview() {
    setSubview(null);
    requestAnimationFrame(() => {
      const trigger = subviewTrigger.current;
      (trigger?.isConnected ? trigger : organizationTrigger.current)?.focus();
    });
  }
  function closeCreation(open: boolean) {
    if (open) return;
    closeSubview();
  }
  const [nameDraft, setNameDraft] = useState(organization?.name ?? '');
  const [renaming, setRenaming] = useState(false);
  const [renameError, setRenameError] = useState('');
  const [renameSaved, setRenameSaved] = useState(false);
  const [joinToken, setJoinToken] = useState('');
  const [joining, setJoining] = useState(false);
  const [joinError, setJoinError] = useState('');
  const entries = workspaces.filter(item => item.organization_id === organization?.id);
  const canCreate = Boolean(session?.permissions.write && (session.kind === 'installation' || session.operator?.project_id === null));
  const canManageMembers = Boolean(organization && session?.permissions?.manage_operators);

  async function handleRename(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!organization || !context.renameOrganization || renaming) return;
    const trimmed = nameDraft.trim();
    if (!trimmed) {
      setRenameError(t('Enter an organization name.', '请输入名称。'));
      return;
    }
    setRenaming(true);
    setRenameError('');
    setRenameSaved(false);
    try {
      await context.renameOrganization(organization, trimmed);
      setRenameSaved(true);
      closeSubview();
    } catch (error) {
      setRenameError(error instanceof Error && error.message ? error.message : t('Could not update organization name.', '无法更新名称。'));
    } finally {
      setRenaming(false);
    }
  }

  async function handleJoinOrganization(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!context.joinOrganization || joining) return;
    const trimmed = joinToken.trim();
    if (!trimmed) {
      setJoinError(t('Enter a member access token.', '请输入访问令牌。'));
      return;
    }
    setJoining(true);
    setJoinError('');
    try {
      await context.joinOrganization(trimmed);
      setJoinToken('');
      closeSubview();
    } catch (error) {
      setJoinError(error instanceof Error && error.message ? error.message : t('Could not join organization.', '无法加入组织。'));
    } finally {
      setJoining(false);
    }
  }

  return <div className="organization-settings w-full min-w-0">
    <PageHeader
      title={t('Organization', '组织')}
      action={(context.createOrganization || (session?.kind === 'operator' && context.joinOrganization)) &&
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button ref={organizationTrigger} variant="ghost" size="icon" aria-label={t('Organization actions', '组织操作')}><IconDots /></Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {context.createOrganization && <DropdownMenuItem onSelect={() => { subviewTrigger.current = organizationTrigger.current; setSubview('organization'); }}>
              {t('Create organization', '新建组织')}
            </DropdownMenuItem>}
            {session?.kind === 'operator' && context.joinOrganization && <DropdownMenuItem onSelect={() => { subviewTrigger.current = organizationTrigger.current; setJoinError(''); setSubview('join'); }}>
              {t('Join organization', '加入组织')}
            </DropdownMenuItem>}
          </DropdownMenuContent>
        </DropdownMenu>}
    />
    <div>
    {!organization && context.workspaceLoading ? <FormSectionSkeleton fields={2} label={t('Loading organization…', '加载组织…')} /> : !organization ? <Empty><EmptyHeader><EmptyMedia variant="icon"><IconBuildings size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No organization is available. Create a workspace to get started.")}</EmptyDescription></EmptyHeader></Empty> : <>
      <section className="pb-6" aria-labelledby="organization-details-title">
        <div className="flex flex-wrap items-center gap-3">
          <h2 id="organization-details-title" className="break-words text-xl font-semibold">{organizationDisplayName(organization.name)}</h2>
          {canCreate && context.renameOrganization && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={event => {
                subviewTrigger.current = event.currentTarget;
                setNameDraft(organization.name);
                setRenameError('');
                setRenameSaved(false);
                setSubview('rename');
              }}
            >
              <IconPencil size={15} aria-hidden="true" />
              {t('Rename', '重命名')}
            </Button>
          )}
        </div>
        {organization.slug && <p className="mt-1 break-all text-sm text-muted-foreground">{organization.slug}</p>}
        {renameSaved ? <p role="status" className="text-sm text-muted-foreground">{t('Organization name saved.', '已保存。')}</p> : null}
      </section>
      <section className="border-t pt-5" aria-labelledby="organization-workspaces-title">
        <div className="flex flex-wrap items-center gap-4"><div><h3 id="organization-workspaces-title" className="font-semibold">{t('Workspaces', '工作空间')}</h3></div>{canCreate && entries.length > 0 && <Button variant="outline" size="sm" onClick={event => { subviewTrigger.current = event.currentTarget; setSubview('workspace'); }}><IconPlus size={16} />{t('Create workspace', '新建工作空间')}</Button>}</div>
        {entries.length ? <ul className="mt-3 grid gap-1">{entries.map(item => { const seg = workspacePathSegment(item, workspaces); const overviewTo = `/workspaces/${seg}`; const settingsTo = `/workspaces/${seg}/settings`; const membersTo = `${settingsHref('members')}?workspace=${encodeURIComponent(seg)}`; return <li key={item.id} className="flex min-h-10 items-center gap-1"><Link className="min-w-0 break-words py-1 pr-2 hover:underline" to={overviewTo} onMouseEnter={() => prefetchRouteIntent(overviewTo)} onFocus={() => prefetchRouteIntent(overviewTo)}><span>{workspaceDisplayName(item.name)}</span></Link><Button asChild variant="ghost" size="icon"><Link to={settingsTo} onMouseEnter={() => prefetchRouteIntent(settingsTo)} onFocus={() => prefetchRouteIntent(settingsTo)} aria-label={uiF("Settings for {0}", [workspaceDisplayName(item.name)])} title={uiF("Settings for {0}", [workspaceDisplayName(item.name)])}><IconSettings size={16}/></Link></Button>{canManageMembers && <Button asChild variant="ghost" size="icon"><Link replace to={membersTo} onMouseEnter={() => prefetchRouteIntent(membersTo)} onFocus={() => prefetchRouteIntent(membersTo)} aria-label={uiF("Members for {0}", [workspaceDisplayName(item.name)])} title={uiF("Members for {0}", [workspaceDisplayName(item.name)])}><IconUsers size={16} /></Link></Button>}</li>; })}</ul> : <Empty className="min-h-36 py-6"><EmptyHeader><EmptyMedia variant="icon"><IconBuildings size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No workspaces yet.")}</EmptyDescription></EmptyHeader>{canCreate && <EmptyContent><Button variant="outline" onClick={event => { subviewTrigger.current = event.currentTarget; setSubview('workspace'); }}><IconPlus size={16} />{t('Create workspace', '新建工作空间')}</Button></EmptyContent>}</Empty>}
      </section>
    </>}
    </div>
    {subview === 'rename' && organization && (
      <Dialog open onOpenChange={open => { if (!open) closeSubview(); }}>
        <DialogContent aria-describedby={undefined} onCloseAutoFocus={event => { event.preventDefault(); subviewTrigger.current?.focus(); }}>
          <DialogHeader><DialogTitle>{t('Rename organization', '重命名')}</DialogTitle></DialogHeader>
        <form className="grid max-w-md gap-4" onSubmit={handleRename}>
          <div className="grid gap-2">
            <Label htmlFor="organization-rename-name">{t('Organization name', '名称')}</Label>
            <Input
              id="organization-rename-name"
              autoFocus
              value={nameDraft}
              maxLength={200}
              disabled={renaming}
              onChange={event => {
                setNameDraft(event.target.value);
                setRenameError('');
                setRenameSaved(false);
              }}
            />
          </div>
          {renameError ? <p role="alert" className="text-sm text-destructive">{uiT(renameError)}</p> : null}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={renaming} onClick={() => { setRenameError(''); closeSubview(); }}>
              {t('Cancel', '取消')}
            </Button>
            <Button
              type="submit"
              disabled={renaming || !nameDraft.trim() || nameDraft.trim() === organization.name}
            >
              {renaming ? t('Saving…', '保存中…') : t('Save name', '保存')}
            </Button>
          </DialogFooter>
        </form>
        </DialogContent>
      </Dialog>
    )}
    {subview === 'join' && (
      <Dialog open onOpenChange={open => { if (!open) closeSubview(); }}>
        <DialogContent aria-describedby={undefined} onCloseAutoFocus={event => { event.preventDefault(); subviewTrigger.current?.focus(); }}>
          <DialogHeader><DialogTitle>{t('Join an existing organization', '加入组织')}</DialogTitle></DialogHeader>
        <form className="grid max-w-md gap-4" onSubmit={handleJoinOrganization}>
          <div className="grid gap-2">
            <Label htmlFor="organization-join-token">{t('Member access token', '访问令牌')}</Label>
            <Input
              id="organization-join-token"
              type="password"
              autoFocus
              autoComplete="off"
              value={joinToken}
              disabled={joining}
              placeholder={t('Paste issued token', '粘贴令牌')}
              onChange={event => {
                setJoinToken(event.target.value);
                setJoinError('');
              }}
            />
          </div>
          {joinError ? <p role="alert" className="text-sm text-destructive">{uiT(joinError)}</p> : null}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={joining} onClick={() => { setJoinToken(''); setJoinError(''); closeSubview(); }}>
              {t('Cancel', '取消')}
            </Button>
            <Button type="submit" disabled={joining || !joinToken.trim()}>
              {joining ? t('Joining…', '正在加入…') : t('Join organization', '加入组织')}
            </Button>
          </DialogFooter>
        </form>
        </DialogContent>
      </Dialog>
    )}
    <WorkspaceCreateDialog context={context} open={subview === 'workspace'} onOpenChange={closeCreation}/>
    <OrganizationCreateDialog context={context} open={subview === 'organization'} onOpenChange={closeCreation}/>
  </div>;
}

export default function OrganizationSettingsRoute() {
  return <ConnectGate>{context => <OrganizationSettings key={context.organization?.id} context={context} />}</ConnectGate>;
}
