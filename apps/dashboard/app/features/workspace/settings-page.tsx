import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import {
  Link,
  Navigate,
  useFetcher,
  useLocation,
  useSearchParams,
  type ActionFunctionArgs,
} from 'react-router';
import { NiuAdminClient } from '@niu-io/sdk/admin';
import { IconAlertTriangle } from '@tabler/icons-react';
import { settingsHref } from '@/features/account/settings-routes';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { ApiRequestError } from '@/lib/api-client';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import WorkspaceSpendingLimits from '@/features/billing/WorkspaceSpendingLimits';
import { useDashboardContext } from '@/shell/dashboard-context';
import { readRouterSessionSnapshot } from '@/shell/router-context';
import { useLocale } from '@/shell/ui-locale';
import { workspaceDisplayName } from '@/shell/workspace-route';
import {
  requestWorkspaceRename,
  validateWorkspaceName,
  WORKSPACE_NAME_MAX_BYTES,
  WorkspaceRenameUnconfirmedError,
  workspaceNameByteLength,
} from './rename';

export type WorkspaceRenameErrorCode =
  | 'invalid-name'
  | 'unauthenticated'
  | 'forbidden'
  | 'workspace-missing'
  | 'unconfirmed'
  | 'request-failed';

export type WorkspaceSettingsActionData = {
  intent: 'rename-workspace';
  workspaceId: string;
  submittedName: string;
  ok: boolean;
  name?: string;
  code?: WorkspaceRenameErrorCode;
  message?: string;
  uncertain?: boolean;
};

type RenameOutcome =
  | { workspaceId: string; kind: 'success'; name: string }
  | { workspaceId: string; kind: 'error'; code?: WorkspaceRenameErrorCode; message?: string; uncertain: boolean };

/**
 * The dashboard runs without a server in SPA mode, so the route mutation is a
 * `clientAction`. Data Mode binds it to `action` through `bindLazy`; the
 * framework SPA build reads `clientAction` directly.
 *
 * The action owns validation, authorization pre-checks and the idempotent
 * PATCH. Rendering, pending state and confirmed shell updates stay in the
 * component through `useFetcher` and the dashboard context.
 */
export async function clientAction({
  request: actionRequest,
  context,
}: ActionFunctionArgs): Promise<WorkspaceSettingsActionData> {
  const form = await actionRequest.formData();
  const workspaceId = String(form.get('workspaceId') ?? '');
  const submittedName = String(form.get('name') ?? '');
  const base = { intent: 'rename-workspace' as const, workspaceId, submittedName };

  if (form.get('intent') !== 'rename-workspace') {
    return { ...base, ok: false, code: 'request-failed', message: 'Unsupported workspace settings action.' };
  }

  const snapshot = readRouterSessionSnapshot(context);
  if (!snapshot.token) return { ...base, ok: false, code: 'unauthenticated' };
  const workspace = snapshot.workspaces.find(item => item.id === workspaceId);
  if (!workspace) return { ...base, ok: false, code: 'workspace-missing' };
  if (!snapshot.session?.permissions.write) return { ...base, ok: false, code: 'forbidden' };

  if (validateWorkspaceName(submittedName)) return { ...base, ok: false, code: 'invalid-name' };

  try {
    const result = await requestWorkspaceRename(snapshot.token, workspace, submittedName);
    return { ...base, ok: true, name: result.name };
  } catch (cause) {
    if (cause instanceof WorkspaceRenameUnconfirmedError) {
      return { ...base, ok: false, code: 'unconfirmed', message: cause.message, uncertain: true };
    }
    if (cause instanceof ApiRequestError) {
      return { ...base, ok: false, code: 'request-failed', message: cause.message, uncertain: cause.status >= 500 };
    }
    // A transport failure after dispatch has an unknown outcome. The rename is
    // idempotent, so the form can offer a safe retry without reloading.
    return { ...base, ok: false, code: 'request-failed', uncertain: true };
  }
}

export default function WorkspaceSettings() {
  const { isZh, t, format: uiF } = useLocale();
  const context = useDashboardContext();
  const location = useLocation();
  const [searchParams] = useSearchParams();
  const workspace = context.workspace;
  const nameInputRef = useRef<HTMLInputElement>(null);
  const renameButtonRef = useRef<HTMLButtonElement>(null);
  const suspendButtonRef = useRef<HTMLButtonElement>(null);
  const deleteButtonRef = useRef<HTMLButtonElement>(null);
  const fetcher = useFetcher<WorkspaceSettingsActionData>();
  const [name, setName] = useState(workspace ? workspaceDisplayName(workspace.name) : '');
  const [renameOpen, setRenameOpen] = useState(false);
  const [suspendOpen, setSuspendOpen] = useState(false);
  const [suspendReason, setSuspendReason] = useState('');
  const [suspendBusy, setSuspendBusy] = useState(false);
  const [suspendError, setSuspendError] = useState('');
  const [suspendNotice, setSuspendNotice] = useState('');
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [renameOutcome, setRenameOutcome] = useState<RenameOutcome | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [confirmation, setConfirmation] = useState('');
  const [deleteError, setDeleteError] = useState('');
  const operationScope = useRef(0);
  const handledFetcherData = useRef<WorkspaceSettingsActionData | null>(null);

  useLayoutEffect(() => {
    operationScope.current += 1;
    setRenameOpen(false);
    setSuspendOpen(false);
    setSuspendReason('');
    setSuspendBusy(false);
    setSuspendError('');
    setSuspendNotice('');
    setDeleteBusy(false);
    setRenameOutcome(null);
    setConfirming(false);
    setConfirmation('');
    setDeleteError('');
    return () => {
      operationScope.current += 1;
    };
  }, [workspace?.id]);

  useEffect(() => {
    setName(workspace ? workspaceDisplayName(workspace.name) : '');
  }, [workspace?.id, workspace?.name]);

  const submittedWorkspaceId = fetcher.formData ? String(fetcher.formData.get('workspaceId') ?? '') : '';
  const renaming = fetcher.state !== 'idle' && submittedWorkspaceId === workspace?.id;
  const busy = renaming || suspendBusy || deleteBusy;

  useEffect(() => {
    const data = fetcher.data;
    if (!data || handledFetcherData.current === data) return;
    handledFetcherData.current = data;
    const isCurrentWorkspace = workspace?.id === data.workspaceId;
    if (data.ok) {
      const confirmedName = data.name ?? data.submittedName;
      // The workspace directory outlives this form. Apply a confirmed rename
      // even when the user switched away while the request was in flight, but
      // only show the local success state for the workspace still on screen.
      context.applyWorkspaceRename(data.workspaceId, confirmedName);
      if (isCurrentWorkspace) {
        setName(confirmedName);
        setRenameOutcome({ workspaceId: data.workspaceId, kind: 'success', name: confirmedName });
        setRenameOpen(false);
      }
      return;
    }
    if (!isCurrentWorkspace) return;
    setRenameOutcome({
      workspaceId: data.workspaceId,
      kind: 'error',
      code: data.code,
      message: data.message,
      uncertain: Boolean(data.uncertain),
    });
  }, [context, fetcher.data, workspace]);

  if (!workspace) return null;

  const canEdit = Boolean(context.session?.permissions.write);
  const canDelete = Boolean(
    context.session?.permissions.manage_operators &&
      (context.session.kind === 'installation' ||
        context.session.permissions.platform_admin ||
        context.session.operator?.project_id === null),
  );
  const canToggleStatus = canDelete;
  const isSuspended = Boolean(workspace.deactivated_at);
  const canConfigureSpending = Boolean(
    context.session?.permissions.write &&
      (context.session?.kind === 'installation' ||
        !context.session?.operator?.role ||
        context.session?.operator?.role === 'owner'),
  );
  const currentName = workspaceDisplayName(workspace.name);
  const visibleOutcome = renameOutcome?.workspaceId === workspace.id ? renameOutcome : null;
  const nameError = visibleOutcome?.kind === 'error' ? visibleOutcome : null;
  const nameChanged = name.trim() !== currentName;

  // Billing is owned by the dedicated workspace route. The legacy settings
  // tab (and its nested BillingRoute) resolves there rather than rendering a
  // second billing view inside settings.
  const billingQuery = new URLSearchParams(searchParams);
  billingQuery.delete('section');
  const billingHref = `${location.pathname.replace(/\/settings\/?$/, '/billing')}${billingQuery.size ? '?' + billingQuery.toString() : ''}${location.hash}`;
  if (searchParams.get('section') === 'billing') return <Navigate replace to={billingHref} />;

  function renameErrorText(outcome: Extract<RenameOutcome, { kind: 'error' }>): string {
    switch (outcome.code) {
      case 'invalid-name':
        return t('Workspace names must be 1–200 bytes.', '工作空间名称必须为 1–200 字节。');
      case 'unauthenticated':
        return t('Your session expired. Sign in again to rename this workspace.', '会话已过期，请重新登录后再重命名工作空间。');
      case 'forbidden':
        return t('You do not have permission to rename this workspace.', '你没有重命名此工作空间的权限。');
      case 'workspace-missing':
        return t('This workspace is no longer available. Reload the page.', '此工作空间已不可用，请刷新页面。');
      case 'unconfirmed':
        return t('Could not confirm the workspace name. Reload before retrying.', '无法确认工作空间名称，请刷新后重试。');
      default: {
        if (!outcome.uncertain) return outcome.message ?? t('Could not rename workspace.', '无法重命名工作空间。');
        const retryNote = t(
          'The rename may or may not have been saved. Check the current name and submit again; repeating a rename is safe.',
          '重命名可能已保存，也可能未保存。请确认当前名称后再次提交；重复重命名是安全的。',
        );
        return outcome.message ? `${outcome.message} ${retryNote}` : retryNote;
      }
    }
  }

  function rename(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!workspace || busy) return;
    const trimmed = name.trim();
    if (
      !canEdit ||
      !trimmed ||
      workspaceNameByteLength(trimmed) > WORKSPACE_NAME_MAX_BYTES ||
      trimmed === currentName
    ) {
      if (!trimmed || workspaceNameByteLength(trimmed) > WORKSPACE_NAME_MAX_BYTES) {
        setRenameOutcome({ workspaceId: workspace.id, kind: 'error', code: 'invalid-name', uncertain: false });
        nameInputRef.current?.focus();
      }
      return;
    }
    setRenameOutcome(null);
    fetcher.submit({ intent: 'rename-workspace', workspaceId: workspace.id, name: trimmed }, { method: 'post' });
  }

  async function remove() {
    if (!workspace || workspace.is_default || busy || confirmation !== currentName) return;
    setDeleteBusy(true);
    setDeleteError('');
    const scope = operationScope.current;
    try {
      await context.deleteWorkspace(workspace);
      if (scope === operationScope.current) setConfirming(false);
    } catch (cause) {
      if (scope === operationScope.current) {
        setDeleteError(cause instanceof Error ? cause.message : t('Could not delete workspace.', '无法删除工作空间。'));
      }
    } finally {
      if (scope === operationScope.current) setDeleteBusy(false);
    }
  }

  async function toggleWorkspaceStatus() {
    if (!workspace || !context.token || busy) return;
    setSuspendBusy(true);
    setSuspendError('');
    setSuspendNotice('');
    const scope = operationScope.current;
    const nextActive = isSuspended;
    try {
      const client = new NiuAdminClient({
        fetch,
        adminToken: context.token,
        baseURL: new URL('/api/v1', window.location.origin).href,
      });
      const res = await client.setWorkspaceStatus(workspace.slug || workspace.route_slug || workspace.id, {
        active: nextActive,
        reason: nextActive ? null : suspendReason.trim() || null,
      });
      if (scope === operationScope.current) {
        setSuspendOpen(false);
        const pendingCount = (res.data.in_flight_reservations ?? 0) + (res.data.unsettled_attempts ?? 0);
        setSuspendNotice(
          nextActive
            ? t('Workspace reactivated.', '工作空间已恢复。')
            : pendingCount > 0
              ? uiF('New calls stopped. {0} in-flight/unsettled items remain for settlement.', [pendingCount])
              : t('New calls stopped.', '已停止新调用。'),
        );
      }
      await context.reloadWorkspaces();
    } catch (cause) {
      if (scope === operationScope.current) {
        setSuspendError(
          cause instanceof Error
            ? cause.message
            : t('Could not update workspace status.', '无法更新工作空间状态。'),
        );
      }
    } finally {
      if (scope === operationScope.current) setSuspendBusy(false);
    }
  }

  return (
    <div className="w-full min-w-0 divide-y divide-border/60 rounded-[var(--radius-panel)] bg-card px-5">
      {isSuspended && (
        <div className="py-5">
          <Alert variant="destructive" data-testid="workspace-suspended-alert">
            <IconAlertTriangle size={16} aria-hidden="true" />
            <AlertTitle>{t('This workspace is suspended', '该工作空间已停用')}</AlertTitle>
            <AlertDescription>
              {t(
                'New calls and delegated agent dispatches are blocked for this workspace. Sibling workspaces stay active, in-flight settlements complete normally, and historical records remain readable.',
                '该工作空间的新调用与委托 Agent 已停止；同组织下的其他工作空间不受影响，在途结算正常完成，历史记录保留只读可查。',
              )}
              {workspace.deactivated_reason ? ` (${workspace.deactivated_reason})` : ''}
            </AlertDescription>
          </Alert>
        </div>
      )}
      <section aria-labelledby="workspace-general-title" className="space-y-4 py-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 id="workspace-general-title" className="text-base font-semibold">
            {t('Workspace profile', '基本信息')}
          </h2>
          {canEdit && (
            <Button
              ref={renameButtonRef}
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              aria-label={t('Rename workspace', '重命名工作空间')}
              onClick={() => {
                setName(currentName);
                setRenameOutcome(null);
                setRenameOpen(true);
              }}
            >
              {t('Rename', '重命名')}
            </Button>
          )}
        </div>
        <dl className="grid gap-3 text-sm sm:grid-cols-2">
          <div className="min-w-0">
            <dt className="text-xs text-muted-foreground">{t('Workspace name', '工作空间名称')}</dt>
            <dd className="mt-1 font-medium break-words">{currentName}</dd>
          </div>
          {workspace.slug ? (
            <div className="min-w-0">
              <dt className="text-xs text-muted-foreground">{t('URL slug', '路径标识')}</dt>
              <dd className="mt-1">
                <code className="font-mono text-xs break-all text-muted-foreground">{`/workspaces/${workspace.slug}`}</code>
              </dd>
            </div>
          ) : null}
          <div className="min-w-0">
            <dt className="text-xs text-muted-foreground">{t('Status', '状态')}</dt>
            <dd className="mt-1">
              <Badge variant={isSuspended ? 'destructive' : 'secondary'} className="font-normal">
                {isSuspended ? t('Suspended', '已停用') : t('Active', '可用')}
              </Badge>
            </dd>
          </div>
        </dl>
        {visibleOutcome?.kind === 'success' && (
          <p role="status" className="text-sm text-muted-foreground">
            {t('Workspace renamed.', '工作空间已重命名。')}
          </p>
        )}
      </section>
      {context.token && (
        <WorkspaceSpendingLimits
          className="space-y-4 py-5"
          token={context.token}
          organization={workspace.organization_id}
          project={workspace.id}
          canConfigure={canConfigureSpending}
          refresh={0}
        />
      )}
      {context.organization && context.session?.permissions?.manage_operators && (
        <section aria-labelledby="workspace-members-link-title" className="space-y-3 py-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h2 id="workspace-members-link-title" className="text-base font-semibold">
              {t('Workspace members', '工作空间成员')}
            </h2>
            <Button asChild variant="outline" size="sm">
              <Link
                state={{ settingsReturnTo: location.pathname + location.search + location.hash }}
                to={`${settingsHref('members')}?workspace=${encodeURIComponent(workspace.slug || workspace.route_slug || workspace.id)}`}
              >
                {t('Manage members', '管理成员')}
              </Link>
            </Button>
          </div>
        </section>
      )}
      {canToggleStatus && (
        <section aria-labelledby="workspace-status-title" className="space-y-3 py-5">
          <h2 id="workspace-status-title" className="text-base font-semibold">
            {isSuspended ? t('Reactivate workspace', '恢复工作空间') : t('Suspend workspace', '停用工作空间')}
          </h2>
          <div className="flex flex-wrap items-center justify-between gap-4">
            <p className="text-sm text-muted-foreground">
              {isSuspended
                ? t(
                    'Restore new API calls and delegated agent access for this workspace.',
                    '恢复该工作空间的新调用和委托 Agent 访问。',
                  )
                : t(
                    'Block new calls for this workspace while preserving in-flight settlements, historical records, and sibling workspaces.',
                    '阻止新调用，保留在途结算和历史凭证；同组织下的其他工作空间不受影响。',
                  )}
            </p>
            <Button
              ref={suspendButtonRef}
              type="button"
              variant={isSuspended ? 'default' : 'outline'}
              disabled={busy}
              onClick={() => {
                setSuspendReason(workspace.deactivated_reason ?? '');
                setSuspendError('');
                setSuspendOpen(true);
              }}
            >
              {isSuspended ? t('Reactivate workspace', '恢复工作空间') : t('Suspend workspace', '停用工作空间')}
            </Button>
          </div>
          {suspendNotice && (
            <p role="status" className="text-sm text-muted-foreground">
              {suspendNotice}
            </p>
          )}
        </section>
      )}
      {canDelete && !workspace.is_default && (
        <section aria-labelledby="workspace-delete-title" className="space-y-3 py-5">
          <h2 id="workspace-delete-title" className="text-base font-semibold">
            {t('Delete workspace', '删除工作空间')}
          </h2>
          <div className="flex flex-wrap items-center justify-between gap-4">
            <p className="text-sm text-muted-foreground">
              {t(
                'Only workspaces without saved records can be deleted. Spending-limit history also prevents deletion, even without requests.',
                '只有没有保存记录的工作空间才能删除。消费限额历史也会阻止删除，即使没有请求。',
              )}
            </p>
            <Button
              ref={deleteButtonRef}
              variant="destructive"
              disabled={busy}
              onClick={() => {
                setConfirmation('');
                setDeleteError('');
                setConfirming(true);
              }}
            >
              {t('Delete workspace', '删除工作空间')}
            </Button>
          </div>
        </section>
      )}
      {!confirming && deleteError && (
        <p role="alert" className="text-sm text-destructive">
          {t(deleteError)}
        </p>
      )}
      <Dialog
        open={renameOpen}
        onOpenChange={open => {
          if (!renaming) {
            setRenameOpen(open);
            if (!open) {
              setName(currentName);
              setRenameOutcome(null);
            }
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={event => {
            if (renameButtonRef.current?.isConnected) {
              event.preventDefault();
              renameButtonRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{t('Rename workspace', '重命名工作空间')}</DialogTitle>
            <DialogDescription>
              {t(
                'Update the display name shown in the sidebar and workspace switcher.',
                '修改侧边栏与工作空间切换器中显示的显示名称。',
              )}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={rename} aria-busy={renaming} className="grid gap-4">
            <div className="grid gap-2">
              <Label htmlFor="workspace-name">{t('Workspace name', '工作空间名称')}</Label>
              <Input
                ref={nameInputRef}
                id="workspace-name"
                required
                autoFocus
                maxLength={WORKSPACE_NAME_MAX_BYTES}
                value={name}
                disabled={!canEdit || busy}
                aria-invalid={nameError?.code === 'invalid-name' ? true : undefined}
                aria-describedby={nameError?.code === 'invalid-name' ? 'workspace-name-error' : undefined}
                onChange={event => {
                  setName(event.target.value);
                  setRenameOutcome(null);
                }}
              />
            </div>
            {nameError && (
              <p id="workspace-name-error" role="alert" className="text-sm text-destructive">
                {renameErrorText(nameError)}
              </p>
            )}
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={renaming}
                onClick={() => {
                  setRenameOpen(false);
                  setName(currentName);
                  setRenameOutcome(null);
                }}
              >
                {t('Cancel', '取消')}
              </Button>
              <Button type="submit" disabled={!canEdit || busy || !name.trim() || !nameChanged}>
                {renaming ? t('Saving…', '保存中…') : t('Save changes', '保存更改')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
      <Dialog
        open={suspendOpen}
        onOpenChange={open => {
          if (!suspendBusy) {
            setSuspendOpen(open);
            if (!open) setSuspendError('');
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={event => {
            if (suspendButtonRef.current?.isConnected) {
              event.preventDefault();
              suspendButtonRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {isSuspended ? t('Reactivate workspace', '恢复工作空间') : t('Suspend workspace', '停用工作空间')}
            </DialogTitle>
            <DialogDescription>
              {isSuspended
                ? t(
                    'Restores new calls and delegated agent access for this workspace.',
                    '恢复该工作空间的新调用和委托 Agent 权限，其他工作空间不受影响。',
                  )
                : t(
                    'Blocks new calls, keeps in-flight settlements and historical records intact, and leaves sibling workspaces active.',
                    '阻止新调用，保留在途结算和历史凭证。',
                  )}
            </DialogDescription>
          </DialogHeader>
          {!isSuspended && (
            <div className="grid gap-2">
              <Label htmlFor="workspace-settings-suspend-reason">{t('Reason (optional)', '停用原因（选填）')}</Label>
              <Input
                id="workspace-settings-suspend-reason"
                maxLength={500}
                value={suspendReason}
                disabled={suspendBusy}
                placeholder={t('e.g. R&D environment paused', '例如：研发空间暂时停用')}
                onChange={event => setSuspendReason(event.target.value)}
              />
            </div>
          )}
          {suspendError && (
            <p role="alert" className="text-sm text-destructive">
              {suspendError}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={suspendBusy}
              onClick={() => {
                setSuspendOpen(false);
                setSuspendError('');
              }}
            >
              {t('Cancel', '取消')}
            </Button>
            <Button
              type="button"
              variant={isSuspended ? 'default' : 'destructive'}
              disabled={suspendBusy}
              onClick={() => void toggleWorkspaceStatus()}
            >
              {suspendBusy
                ? t('Updating…', '更新中…')
                : isSuspended
                  ? t('Confirm reactivation', '确认恢复')
                  : t('Confirm suspension', '确认停用')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog
        open={confirming}
        onOpenChange={open => {
          if (!deleteBusy) {
            setConfirming(open);
            if (!open) setDeleteError('');
          }
        }}
      >
        <DialogContent
          onCloseAutoFocus={event => {
            if (deleteButtonRef.current) {
              event.preventDefault();
              deleteButtonRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{isZh ? `删除 ${currentName}？` : uiF('Delete {0}?', [currentName])}</DialogTitle>
            <DialogDescription>
              {t(
                'Deletion is permanent and only allowed when the workspace has no saved records.',
                '删除操作不可撤销，且仅在工作空间无任何保存记录时可用。',
              )}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <Label htmlFor="workspace-delete-confirmation">{t('Type the workspace name to confirm', '输入工作空间名称以确认删除')}</Label>
            <Input
              id="workspace-delete-confirmation"
              value={confirmation}
              disabled={deleteBusy}
              onChange={event => setConfirmation(event.target.value)}
            />
          </div>
          {deleteError && (
            <p role="alert" className="text-sm text-destructive">
              {t(deleteError)}
            </p>
          )}
          <DialogFooter>
            <Button
              variant="outline"
              disabled={deleteBusy}
              onClick={() => {
                setConfirming(false);
                setDeleteError('');
              }}
            >
              {t('Cancel', '取消')}
            </Button>
            <Button variant="destructive" disabled={deleteBusy || confirmation !== currentName} onClick={() => void remove()}>
              {deleteBusy ? t('Deleting…', '删除中…') : t('Delete workspace', '删除工作空间')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
