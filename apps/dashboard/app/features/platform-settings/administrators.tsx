import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import {
  IconDots,
  IconPlus,
  IconRefresh,
  IconShieldCheck,
  IconShieldLock,
} from '@tabler/icons-react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { TableSkeleton } from '@/components/PageSkeletons';
import { cachedGet, peekCachedGet, request } from '@/lib/api-client';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale } from '@/shell/ui-locale';

type AdminLevel = 'platform_admin' | 'root_admin';

export type PlatformAdministratorEntry = {
  operator_id: string;
  name: string;
  email: string | null;
  level: AdminLevel;
  root_admin: boolean;
  organization_id: string | null;
  organization_name: string | null;
  created_at: string;
  granted_at: string | null;
  granted_by: string | null;
  granted_reason: string | null;
};

export type PlatformAdminEventEntry = {
  id: string;
  operator_id: string;
  operator_name: string;
  operator_email: string | null;
  granted: boolean;
  role_level: AdminLevel;
  actor_kind: string;
  actor_operator_id: string | null;
  actor_label: string;
  reason: string | null;
  created_at: string;
};

type AdministratorsResponse = {
  data: {
    can_manage: boolean;
    requires_password_confirmation: boolean;
    root_admin_count: number;
    administrators: PlatformAdministratorEntry[];
    events: PlatformAdminEventEntry[];
  };
};

type ActionDialogState =
  | null
  | {
      kind: 'promote' | 'demote' | 'revoke';
      target: PlatformAdministratorEntry;
    };

function readAuditTimezone(): 'utc' | 'local' {
  try {
    return window.localStorage.getItem('niu.audit-timezone') === 'utc' ? 'utc' : 'local';
  } catch {
    return 'local';
  }
}

function formatDateTime(value: string | null | undefined, locale: string): string {
  if (!value) return '—';
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return value;
  const tzMode = readAuditTimezone();
  try {
    const formatted = new Intl.DateTimeFormat(locale, {
      dateStyle: 'medium',
      timeStyle: 'short',
      ...(tzMode === 'utc' ? { timeZone: 'UTC' } : {}),
    }).format(parsed);
    return tzMode === 'utc' ? `${formatted} UTC` : formatted;
  } catch {
    return value;
  }
}

function actorLabelLocalized(
  actorKind: string,
  actorLabel: string,
  t: (en: string, zh?: string) => string,
): string {
  if (actorKind === 'installation') return t('Installation token', '实例管理员令牌');
  if (actorKind === 'database_administrator') return t('Database administrator', '数据库管理员');
  if (actorKind === 'root_admin') return actorLabel || t('Root administrator', '根管理员');
  return actorLabel || '—';
}

export function PlatformAdministratorsSection({ token }: { token: string }) {
  const { locale, t, format } = useLocale();
  const context = useDashboardContext();
  const currentOperatorId = context.session?.operator?.id ?? null;

  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState('');
  const [data, setData] = useState<AdministratorsResponse['data'] | null>(null);
  const [statusNotice, setStatusNotice] = useState('');

  // Grant dialog state
  const grantTriggerRef = useRef<HTMLButtonElement>(null);
  const actionTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [grantOpen, setGrantOpen] = useState(false);
  const [grantEmail, setGrantEmail] = useState('');
  const [grantLevel, setGrantLevel] = useState<AdminLevel>('platform_admin');
  const [grantReason, setGrantReason] = useState('');
  const [grantPassword, setGrantPassword] = useState('');
  const [grantSaving, setGrantSaving] = useState(false);
  const [grantError, setGrantError] = useState('');

  // Action (promote/demote/revoke) dialog state
  const [actionDialog, setActionDialog] = useState<ActionDialogState>(null);
  const [actionReason, setActionReason] = useState('');
  const [actionPassword, setActionPassword] = useState('');
  const [actionSaving, setActionSaving] = useState(false);
  const [actionError, setActionError] = useState('');

  const load = useCallback(
    async (silent = false) => {
      if (!token) return;
      const endpoint = '/api/v1/admin/administrators';
      const cached = !silent ? peekCachedGet<AdministratorsResponse>(token, endpoint) : undefined;
      if (cached?.data) {
        setData(cached.data);
        setLoading(false);
      } else if (silent) {
        setRefreshing(true);
      } else {
        setLoading(true);
      }
      setError('');
      try {
        const res = await cachedGet<AdministratorsResponse>(token, endpoint, { force: silent });
        setData(res.data);
      } catch (cause) {
        setError(
          cause instanceof Error
            ? cause.message
            : 'Could not load platform administrators.',
        );
      } finally {
        setLoading(false);
        setRefreshing(false);
      }
    },
    [token],
  );

  useEffect(() => {
    void load(false);
  }, [load]);

  function openGrantDialog() {
    setGrantEmail('');
    setGrantLevel('platform_admin');
    setGrantReason('');
    setGrantPassword('');
    setGrantError('');
    setGrantOpen(true);
  }

  function openActionDialog(kind: 'promote' | 'demote' | 'revoke', target: PlatformAdministratorEntry) {
    setActionReason('');
    setActionPassword('');
    setActionError('');
    setActionDialog({ kind, target });
  }

  async function submitGrant(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (grantSaving) return;
    const trimmedEmail = grantEmail.trim();
    if (!trimmedEmail || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmedEmail)) {
      setGrantError(t('Enter a valid account email address.', '请输入有效的账号邮箱地址。'));
      return;
    }
    if (data?.requires_password_confirmation && !grantPassword) {
      setGrantError(t('Enter your current password to confirm.', '请输入当前密码以确认操作。'));
      return;
    }
    setGrantSaving(true);
    setGrantError('');
    try {
      await request(token, '/api/v1/admin/administrators', 'POST', {
        email: trimmedEmail,
        level: grantLevel,
        ...(grantReason.trim() ? { reason: grantReason.trim() } : {}),
        ...(data?.requires_password_confirmation ? { current_password: grantPassword } : {}),
      });
      setGrantOpen(false);
      setGrantPassword('');
      setStatusNotice(
        grantLevel === 'root_admin'
          ? format(
              t('Granted root administrator access to {0}.', '已向 {0} 授予根管理员权限。'),
              [trimmedEmail],
            )
          : format(
              t('Granted platform administrator access to {0}.', '已向 {0} 授予平台管理员权限。'),
              [trimmedEmail],
            ),
      );
      await load(true);
    } catch (cause) {
      setGrantError(
        cause instanceof Error
          ? cause.message
          : t('Could not grant administrator access.', '无法授予管理员权限，请重试。'),
      );
    } finally {
      setGrantSaving(false);
    }
  }

  async function submitAction(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!actionDialog || actionSaving) return;
    if (data?.requires_password_confirmation && !actionPassword) {
      setActionError(t('Enter your current password to confirm.', '请输入当前密码以确认操作。'));
      return;
    }
    setActionSaving(true);
    setActionError('');
    const { kind, target } = actionDialog;
    try {
      const level =
        kind === 'promote' ? 'root_admin' : kind === 'demote' ? 'platform_admin' : 'none';
      await request(
        token,
        `/api/v1/admin/administrators/${encodeURIComponent(target.operator_id)}`,
        'PUT',
        {
          level,
          ...(actionReason.trim() ? { reason: actionReason.trim() } : {}),
          ...(data?.requires_password_confirmation ? { current_password: actionPassword } : {}),
        },
      );
      setActionDialog(null);
      setActionPassword('');
      if (target.operator_id === currentOperatorId) {
        await context.connectWithToken(token);
      }
      setStatusNotice(
        kind === 'promote'
          ? format(t('Promoted {0} to root administrator.', '已将 {0} 提升为根管理员。'), [target.name])
          : kind === 'demote'
            ? format(
                t('Changed {0} to delegated platform administrator.', '已将 {0} 调整为平台管理员。'),
                [target.name],
              )
            : format(t('Revoked administrator access from {0}.', '已撤销 {0} 的管理员权限。'), [
                target.name,
              ]),
      );
      await load(true);
    } catch (cause) {
      setActionError(
        cause instanceof Error
          ? cause.message
          : t('Could not update administrator access.', '无法更新管理员权限，请重试。'),
      );
    } finally {
      setActionSaving(false);
    }
  }

  const administrators = data?.administrators ?? [];
  const events = data?.events ?? [];
  const canManage = Boolean(data?.can_manage);
  const rootCount = data?.root_admin_count ?? 0;

  return (
    <div className="space-y-6">
      <section
        className="space-y-4 rounded-[var(--radius-panel)] bg-card p-5"
        aria-label={t('Platform administrators', '平台管理员')}
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0 space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-base font-semibold">
                {t('Platform administrators', '平台管理员')}
              </h2>
              {data && !canManage && (
                <Badge variant="outline">{t('Read only', '只读')}</Badge>
              )}
            </div>
            {!canManage && <p className="text-sm text-muted-foreground">
              {t('Only root administrators can change access.', '仅根管理员可更改权限。')}
            </p>}
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="icon-sm"
              disabled={loading || refreshing}
              aria-label={t('Refresh administrators', '刷新管理员列表')}
              title={t('Refresh', '刷新')}
              onClick={() => void load(true)}
            >
              <IconRefresh className={`size-4${refreshing ? ' animate-spin' : ''}`} aria-hidden="true" />
            </Button>
            {canManage && (
              <Button
                ref={grantTriggerRef}
                type="button"
                size="sm"
                onClick={openGrantDialog}
              >
                <IconPlus className="size-4" aria-hidden="true" />
                <span>{t('Grant administrator', '添加管理员')}</span>
              </Button>
            )}
          </div>
        </div>

        {statusNotice && (
          <p role="status" className="text-sm text-muted-foreground">
            {statusNotice}
          </p>
        )}

        {error && (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-3 rounded-lg bg-muted/60 px-4 py-3 text-sm"
          >
            <p className="text-destructive">{t(error)}</p>
            <Button type="button" variant="outline" size="sm" onClick={() => void load(false)}>
              {t('Retry', '重试')}
            </Button>
          </div>
        )}

        {loading ? (
          <TableSkeleton columns={canManage ? 4 : 3} rows={3} label={t('Loading administrators…', '正在加载管理员…')} />
        ) : administrators.length === 0 ? (
          <Empty className="min-h-36 py-7">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <IconShieldLock className="size-5" aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>{t('No administrators assigned', '暂无平台管理员')}</EmptyTitle>
              <EmptyDescription>
                {t(
                  'Grant platform administrator access to an existing user account to manage this deployment without sharing installation tokens.',
                  '向现有用户账号授予平台管理员权限，即可安全管理此部署而无需共享实例令牌。',
                )}
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <div className="overflow-x-auto">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t('Account', '账号')}</TableHead>
                  <TableHead>{t('Role', '权限级别')}</TableHead>
                  <TableHead>{t('Granted', '授权记录')}</TableHead>
                  {canManage && <TableHead className="w-16 text-right">{t('Actions', '操作')}</TableHead>}
                </TableRow>
              </TableHeader>
              <TableBody>
                {administrators.map(admin => {
                  const isSelf = currentOperatorId === admin.operator_id;
                  const isLastRoot = admin.root_admin && rootCount <= 1;
                  return (
                    <TableRow key={admin.operator_id}>
                      <TableCell className="min-w-48">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-medium">{admin.name}</span>
                          {isSelf && (
                            <Badge variant="outline" className="text-xs">
                              {t('You', '当前账号')}
                            </Badge>
                          )}
                        </div>
                        {admin.email && (
                          <div className="mt-0.5 text-xs text-muted-foreground break-all">
                            {admin.email}
                          </div>
                        )}
                      </TableCell>
                      <TableCell className="whitespace-nowrap">
                        <Badge variant={admin.root_admin ? 'default' : 'secondary'}>
                          {admin.root_admin ? (
                            <IconShieldLock className="mr-1 size-3.5" aria-hidden="true" />
                          ) : (
                            <IconShieldCheck className="mr-1 size-3.5" aria-hidden="true" />
                          )}
                          {admin.root_admin
                            ? t('Root administrator', '根管理员')
                            : t('Platform administrator', '平台管理员')}
                        </Badge>
                      </TableCell>
                      <TableCell className="min-w-44 text-sm text-muted-foreground">
                        <div>
                          {admin.granted_by
                            ? `${
                                admin.granted_by === 'Installation administrator'
                                  ? t('Installation token', '实例管理员令牌')
                                  : admin.granted_by === 'Database administrator'
                                    ? t('Database administrator', '数据库管理员')
                                    : admin.granted_by
                              }${admin.granted_at ? ` · ${formatDateTime(admin.granted_at, locale)}` : ''}`
                            : formatDateTime(admin.created_at, locale)}
                        </div>
                        {admin.granted_reason && (
                          <div className="mt-0.5 text-xs text-muted-foreground">
                            {admin.granted_reason}
                          </div>
                        )}
                      </TableCell>
                      {canManage && (
                        <TableCell className="text-right">
                          <DropdownMenu>
                            <DropdownMenuTrigger asChild>
                              <Button
                                type="button"
                                variant="ghost"
                                size="icon-sm"
                                aria-label={format(t('Actions for {0}', '{0} 的操作'), [admin.name])}
                                onClick={event => {
                                  actionTriggerRef.current = event.currentTarget;
                                }}
                              >
                                <IconDots className="size-4" aria-hidden="true" />
                              </Button>
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="end">
                              {admin.root_admin ? (
                                <DropdownMenuItem
                                  disabled={isLastRoot}
                                  onSelect={() => openActionDialog('demote', admin)}
                                >
                                  {t('Change to platform administrator', '降级为平台管理员')}
                                </DropdownMenuItem>
                              ) : (
                                <DropdownMenuItem
                                  onSelect={() => openActionDialog('promote', admin)}
                                >
                                  {t('Promote to root administrator', '提升为根管理员')}
                                </DropdownMenuItem>
                              )}
                              <DropdownMenuItem
                                variant="destructive"
                                disabled={isLastRoot}
                                onSelect={() => openActionDialog('revoke', admin)}
                              >
                                {t('Revoke administrator access', '撤销管理员权限')}
                              </DropdownMenuItem>
                            </DropdownMenuContent>
                          </DropdownMenu>
                        </TableCell>
                      )}
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          </div>
        )}
      </section>

      {!loading && events.length > 0 && (
        <section
          className="space-y-4 rounded-[var(--radius-panel)] bg-card p-5"
          aria-label={t('Recent administrator changes', '近期权限变更记录')}
        >
          <div>
            <h3 className="text-sm font-semibold">
              {t('Recent administrator changes', '近期权限变更记录')}
            </h3>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {t(
                'Immutable record of root and delegated platform administrator grants and revocations.',
                '根管理员与平台管理员的授权与撤销审计记录（不可篡改）。',
              )}
            </p>
          </div>
          <div className="overflow-x-auto">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t('Action', '变更类型')}</TableHead>
                  <TableHead>{t('Target account', '目标账号')}</TableHead>
                  <TableHead>{t('Changed by', '操作人')}</TableHead>
                  <TableHead>{t('Time', '时间')}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {events.slice(0, 15).map(event => {
                  const actionText = event.granted
                    ? event.role_level === 'root_admin'
                      ? t('Root admin granted', '授予根管理员')
                      : t('Platform admin granted', '授予平台管理员')
                    : event.role_level === 'root_admin'
                      ? t('Root admin revoked', '撤销根管理员')
                      : t('Platform admin revoked', '撤销平台管理员');
                  return (
                    <TableRow key={event.id}>
                      <TableCell className="whitespace-nowrap">
                        <Badge variant={event.granted ? 'secondary' : 'outline'}>
                          {actionText}
                        </Badge>
                      </TableCell>
                      <TableCell className="min-w-40">
                        <div className="font-medium">{event.operator_name}</div>
                        {event.operator_email && (
                          <div className="text-xs text-muted-foreground break-all">
                            {event.operator_email}
                          </div>
                        )}
                        {event.reason && (
                          <div className="mt-0.5 text-xs text-muted-foreground">
                            {event.reason}
                          </div>
                        )}
                      </TableCell>
                      <TableCell className="text-sm text-muted-foreground whitespace-nowrap">
                        {actorLabelLocalized(event.actor_kind, event.actor_label, t)}
                      </TableCell>
                      <TableCell className="text-sm text-muted-foreground whitespace-nowrap">
                        {formatDateTime(event.created_at, locale)}
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          </div>
        </section>
      )}

      {/* Grant Administrator Dialog */}
      <Dialog
        open={grantOpen}
        onOpenChange={open => {
          if (!grantSaving) {
            setGrantOpen(open);
            if (!open) {
              setGrantPassword('');
              setGrantError('');
            }
          }
        }}
      >
        <DialogContent
          className="sm:max-w-lg"
          onCloseAutoFocus={event => {
            if (grantTriggerRef.current?.isConnected) {
              event.preventDefault();
              grantTriggerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{t('Grant administrator access', '添加管理员')}</DialogTitle>
            <DialogDescription>
              {t(
                'Assign platform administration to an existing active user account by email.',
                '通过邮箱将平台管理权限授予现有的有效用户账号。',
              )}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={event => void submitGrant(event)} className="space-y-4">
            <fieldset disabled={grantSaving} className="space-y-4">
              <div className="grid gap-2">
                <Label htmlFor="admin-grant-email">{t('Account email', '账号邮箱')}</Label>
                <Input
                  id="admin-grant-email"
                  type="email"
                  autoFocus
                  required
                  value={grantEmail}
                  onChange={event => {
                    setGrantEmail(event.target.value);
                    setGrantError('');
                  }}
                  placeholder="ops@company.com"
                />
              </div>

              <fieldset className="grid gap-2">
                <legend className="text-sm font-medium leading-snug">{t('Administrator level', '权限级别')}</legend>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  <Button
                    type="button"
                    variant="outline"
                    aria-pressed={grantLevel === 'platform_admin'}
                    className="h-auto flex-col items-start gap-1 px-3 py-2.5 text-left whitespace-normal"
                    onClick={() => setGrantLevel('platform_admin')}
                  >
                    <span className="font-medium">{t('Platform administrator', '平台管理员')}</span>
                    <span className="text-xs font-normal text-muted-foreground">
                      {t(
                        'Manages Providers, pricing, customers, and settings. Cannot manage administrators.',
                        '管理供应商、定价、客户与平台设置；不可增删管理员。',
                      )}
                    </span>
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    aria-pressed={grantLevel === 'root_admin'}
                    className="h-auto flex-col items-start gap-1 px-3 py-2.5 text-left whitespace-normal"
                    onClick={() => setGrantLevel('root_admin')}
                  >
                    <span className="font-medium">{t('Root administrator', '根管理员')}</span>
                    <span className="text-xs font-normal text-muted-foreground">
                      {t(
                        'Full platform authority including granting/revoking administrators; lands in Admin console.',
                        '最高平台权限，可授予与撤销管理员；登录后默认进入管理后台。',
                      )}
                    </span>
                  </Button>
                </div>
              </fieldset>

              <div className="grid gap-2">
                <Label htmlFor="admin-grant-reason">{t('Reason (optional)', '备注原因（可选）')}</Label>
                <Input
                  id="admin-grant-reason"
                  maxLength={240}
                  value={grantReason}
                  onChange={event => setGrantReason(event.target.value)}
                  placeholder={t('e.g. Day-to-day Provider and pricing operations', '例如：负责日常供应商与售价运维')}
                />
              </div>

              {data?.requires_password_confirmation && (
                <div className="grid gap-2">
                  <Label htmlFor="admin-grant-password">{t('Your current password', '输入当前密码确认')}</Label>
                  <Input
                    id="admin-grant-password"
                    type="password"
                    autoComplete="current-password"
                    required
                    value={grantPassword}
                    onChange={event => {
                      setGrantPassword(event.target.value);
                      setGrantError('');
                    }}
                    placeholder={t('Enter your password to confirm', '请输入您的当前登录密码')}
                  />
                </div>
              )}
            </fieldset>

            {grantError && (
              <p role="alert" className="text-sm text-destructive">
                {grantError}
              </p>
            )}

            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                disabled={grantSaving}
                onClick={() => setGrantOpen(false)}
              >
                {t('Cancel', '取消')}
              </Button>
              <Button type="submit" disabled={grantSaving || !grantEmail.trim()}>
                {grantSaving
                  ? t('Granting…', '正在授予…')
                  : t('Grant access', '确认授予')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      {/* Promote / Demote / Revoke Dialog */}
      <Dialog
        open={Boolean(actionDialog)}
        onOpenChange={open => {
          if (!actionSaving && !open) {
            setActionDialog(null);
            setActionPassword('');
            setActionError('');
          }
        }}
      >
        <DialogContent
          className="sm:max-w-lg"
          onCloseAutoFocus={event => {
            if (actionTriggerRef.current?.isConnected) {
              event.preventDefault();
              actionTriggerRef.current.focus();
            }
          }}
        >
          {actionDialog && (
            <>
              <DialogHeader>
                <DialogTitle>
                  {actionDialog.kind === 'promote'
                    ? format(t('Promote {0} to root administrator?', '将 {0} 提升为根管理员？'), [
                        actionDialog.target.name,
                      ])
                    : actionDialog.kind === 'demote'
                      ? format(
                          t('Change {0} to platform administrator?', '将 {0} 降级为平台管理员？'),
                          [actionDialog.target.name],
                        )
                      : format(
                          t('Revoke administrator access from {0}?', '撤销 {0} 的管理员权限？'),
                          [actionDialog.target.name],
                        )}
                </DialogTitle>
                <DialogDescription>
                  {actionDialog.kind === 'promote'
                    ? t(
                        'This account will be able to grant and revoke other platform and root administrators, and will land in Admin console by default on sign-in.',
                        '该账号将获得授予和撤销其他管理员的最高权限，且登录后默认进入管理后台。',
                      )
                    : actionDialog.kind === 'demote'
                      ? t(
                          'This account keeps daily platform administration access but will no longer be able to manage other administrators.',
                          '该账号仍保留日常平台管理权限，但将无法再授予或撤销其他管理员。',
                        )
                      : t(
                          'This account immediately loses platform administration access and any active browser admin mode ends right away. Its regular workspace access remains intact.',
                          '该账号将立即失去管理后台权限，且已开启的浏览器管理模式会立即失效；其普通工作空间权限不受影响。',
                        )}
                </DialogDescription>
              </DialogHeader>
              <form onSubmit={event => void submitAction(event)} className="space-y-4">
                <fieldset disabled={actionSaving} className="space-y-4">
                  <div className="grid gap-2">
                    <Label htmlFor="admin-action-reason">{t('Reason (optional)', '备注原因（可选）')}</Label>
                    <Input
                      id="admin-action-reason"
                      maxLength={240}
                      value={actionReason}
                      onChange={event => setActionReason(event.target.value)}
                      placeholder={t('Optional audit note', '可选审计备注')}
                    />
                  </div>
                  {data?.requires_password_confirmation && (
                    <div className="grid gap-2">
                      <Label htmlFor="admin-action-password">
                        {t('Your current password', '输入当前密码确认')}
                      </Label>
                      <Input
                        id="admin-action-password"
                        type="password"
                        autoComplete="current-password"
                        required
                        value={actionPassword}
                        onChange={event => {
                          setActionPassword(event.target.value);
                          setActionError('');
                        }}
                        placeholder={t('Enter your password to confirm', '请输入您的当前登录密码')}
                      />
                    </div>
                  )}
                </fieldset>
                {actionError && (
                  <p role="alert" className="text-sm text-destructive">
                    {actionError}
                  </p>
                )}
                <DialogFooter>
                  <Button
                    type="button"
                    variant="outline"
                    disabled={actionSaving}
                    onClick={() => setActionDialog(null)}
                  >
                    {t('Cancel', '取消')}
                  </Button>
                  <Button
                    type="submit"
                    variant={actionDialog.kind === 'revoke' ? 'destructive' : 'default'}
                    disabled={actionSaving}
                  >
                    {actionSaving
                      ? t('Updating…', '正在更新…')
                      : actionDialog.kind === 'promote'
                        ? t('Promote to root admin', '确认提升')
                        : actionDialog.kind === 'demote'
                          ? t('Change to platform admin', '确认降级')
                          : t('Revoke access', '确认撤销')}
                  </Button>
                </DialogFooter>
              </form>
            </>
          )}
        </DialogContent>
      </Dialog>
    </div>
  );
}
