import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { IconCheck, IconChevronDown, IconCopy } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { request } from '@/features/providers/api';
import { blockInputEnterSubmit } from '@/features/retail-pricing/text-diff';
import { amountToNanos, money } from '@/lib/money';
import { notifyFundingChanged } from '@/shell/payment-readiness';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import type { CompanyMetadata, NiuAdminClient } from '@niu-io/sdk/admin';
import { type Company, isPersonalCustomer, customerDisplayName, memberRoleLabel } from './customer-shared';

const TRIAL_CREDIT_PRESETS = ['5', '10', '20'] as const;

type CustomerAccountMode = 'personal' | 'organization' | 'existing';
type MemberRoleOption = 'owner' | 'admin' | 'viewer';

function fallbackNameFromEmail(email: string): string {
  const local = email.trim().split('@')[0]?.trim() ?? '';
  return local || email.trim();
}

type CreatedCustomerHandoff = {
  company: CompanyMetadata;
  mode: CustomerAccountMode;
  workspaceName: string;
  personName: string;
  email: string;
  oneTimeLinkUrl: string;
  oneTimeLinkKind: 'password_setup' | 'member_invite' | 'none';
  emailSent: boolean;
  trialCreditFormatted: string;
};

type CreatedInvitationResponse = {
  invitation: { id: string; recipient_email: string; role: string; expires_at: string };
  token: string;
  accept_path: string;
  delivery: { state: 'not_configured' | 'sent' | 'failed'; email_sent: boolean };
};

export function CreateCompany({
  open,
  onOpenChange,
  client,
  token,
  existingCompanies = [],
  onCreated,
  onRestoreFocus,
}: {
  onRestoreFocus: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  client: NiuAdminClient;
  token?: string;
  existingCompanies?: Company[];
  onCreated: (
    company: CompanyMetadata,
    options?: {
      completedSetup?: boolean;
      workspaceCreated?: boolean;
      ownerName?: string;
      ownerEmail?: string;
      accountKind?: 'personal' | 'organization';
      joinedExisting?: boolean;
    },
  ) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const { currency, ready, error: currencyError } = usePlatformCurrency();
  const idempotencyKeyRef = useRef<string | null>(null);
  const [mode, setMode] = useState<CustomerAccountMode>('personal');
  const [organizationName, setOrganizationName] = useState('');
  const [personName, setPersonName] = useState('');
  const [email, setEmail] = useState('');
  const [emailAvailability, setEmailAvailability] = useState<'idle' | 'checking' | 'available' | 'taken'>('idle');
  const [trialAmount, setTrialAmount] = useState('');
  const [targetCompanyId, setTargetCompanyId] = useState('');
  const [companyFilter, setCompanyFilter] = useState('');
  const [memberRole, setMemberRole] = useState<MemberRoleOption>('admin');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [handoff, setHandoff] = useState<CreatedCustomerHandoff | null>(null);
  const [copiedHandoff, setCopiedHandoff] = useState(false);

  const selectedExistingCompany = useMemo(
    () => existingCompanies.find(item => item.organization_id === targetCompanyId) ?? null,
    [existingCompanies, targetCompanyId],
  );
  const filteredExistingCompanies = useMemo(() => {
    const term = companyFilter.trim().toLocaleLowerCase();
    if (!term) return existingCompanies;
    return existingCompanies.filter(item =>
      [item.organization_name, item.owner?.name ?? '', item.owner?.email ?? '']
        .join(' ')
        .toLocaleLowerCase()
        .includes(term),
    );
  }, [companyFilter, existingCompanies]);

  const effectiveAccountName =
    mode === 'organization'
      ? organizationName.trim()
      : personName.trim() || fallbackNameFromEmail(email);

  const wantsLogin = mode !== 'organization' || Boolean(email.trim());
  const wantsTrialCredit = mode !== 'existing' && Boolean(trialAmount.trim());

  // Debounced pre-submit email availability check for new customers so duplicate
  // emails are caught immediately before submitting the atomic onboarding transaction.
  useEffect(() => {
    if (!open || mode === 'existing') {
      setEmailAvailability('idle');
      return;
    }
    const normalized = email.trim().toLowerCase();
    if (!normalized || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalized)) {
      setEmailAvailability('idle');
      return;
    }
    let cancelled = false;
    const controller = new AbortController();
    setEmailAvailability('checking');
    const timer = window.setTimeout(() => {
      void client
        .checkCustomerEmailAvailability(normalized, { signal: controller.signal })
        .then(res => {
          if (!cancelled && !controller.signal.aborted) {
            setEmailAvailability(res.data.available ? 'available' : 'taken');
          }
        })
        .catch(() => {
          if (!cancelled && !controller.signal.aborted) {
            setEmailAvailability('idle');
          }
        });
    }, 260);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [client, email, mode, open]);

  function resetDialogState() {
    idempotencyKeyRef.current = null;
    setMode('personal');
    setOrganizationName('');
    setPersonName('');
    setEmail('');
    setEmailAvailability('idle');
    setTrialAmount('');
    setTargetCompanyId('');
    setCompanyFilter('');
    setMemberRole('admin');
    setError('');
    setHandoff(null);
    setCopiedHandoff(false);
  }

  function closeDialog() {
    if (busy) return;
    if (handoff) resetDialogState();
    onOpenChange(false);
  }

  function switchMode(nextMode: CustomerAccountMode) {
    if (busy) return;
    idempotencyKeyRef.current = null;
    setMode(nextMode);
    setError('');
    setEmailAvailability('idle');
    if (nextMode === 'existing' && !targetCompanyId && existingCompanies.length > 0) {
      const preferred =
        existingCompanies.find(item => !isPersonalCustomer(item)) ?? existingCompanies[0];
      setTargetCompanyId(preferred.organization_id);
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    const normalizedEmail = email.trim().toLowerCase();

    if (mode === 'existing') {
      if (!selectedExistingCompany) {
        setError(uiT('Select an existing organization first.', '请先选择要加入的已有组织。'));
        return;
      }
      if (!normalizedEmail || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalizedEmail)) {
        setError(uiT('Enter a valid email address to issue a one-time invitation.', '请填写有效邮箱以生成一次性邀请链接。'));
        return;
      }
      if (!token) {
        setError(uiT('Administrator authentication is required.', '需要管理员凭据。'));
        return;
      }
      const memberDisplayName = personName.trim() || fallbackNameFromEmail(normalizedEmail);
      setBusy(true);
      setError('');
      try {
        const invited = await request<CreatedInvitationResponse>(
          token,
          `/api/v1/organizations/${encodeURIComponent(selectedExistingCompany.organization_id)}/invitations`,
          'POST',
          {
            email: normalizedEmail,
            name: memberDisplayName,
            role: memberRole,
            project_id: null,
          },
        );
        const companyMeta: CompanyMetadata = {
          id: selectedExistingCompany.organization_id,
          name: customerDisplayName(selectedExistingCompany, uiT),
        };
        const inviteUrl =
          typeof window !== 'undefined'
            ? new URL(invited.accept_path, window.location.origin).href
            : invited.accept_path;
        onCreated(companyMeta, {
          completedSetup: true,
          workspaceCreated: false,
          ownerName: memberDisplayName,
          ownerEmail: normalizedEmail,
          joinedExisting: true,
        });
        setHandoff({
          company: companyMeta,
          mode: 'existing',
          workspaceName: '',
          personName: memberDisplayName,
          email: normalizedEmail,
          oneTimeLinkUrl: inviteUrl,
          oneTimeLinkKind: 'member_invite',
          emailSent: invited.delivery?.email_sent === true,
          trialCreditFormatted: '',
        });
      } catch (reason) {
        setError(reason instanceof Error ? reason.message : uiT('Could not create invitation.', '无法创建一次性邀请。'));
      } finally {
        setBusy(false);
      }
      return;
    }

    if (!currency || !effectiveAccountName) return;
    if (wantsLogin) {
      if (!normalizedEmail || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalizedEmail)) {
        setError(uiT('Enter a valid owner email address.', '请填写有效的负责人邮箱地址。'));
        return;
      }
      if (emailAvailability === 'taken') {
        setError(
          uiT(
            'This email is already registered. Use another email or choose "Join organization" to invite this account.',
            '该邮箱已被注册。请更换邮箱，或选择「加入已有组织」向该账号发送邀请。',
          ),
        );
        return;
      }
    }

    let grantNanos: string | null = null;
    if (wantsTrialCredit) {
      try {
        const parsed = amountToNanos(trialAmount.trim());
        if (BigInt(parsed) <= 0n) throw new Error();
        grantNanos = parsed;
      } catch {
        setError(uiT('Enter a valid positive trial credit amount.', '请输入大于 0 的有效试用赠金金额。'));
        return;
      }
    }

    const accountKind: 'personal' | 'organization' = mode === 'personal' ? 'personal' : 'organization';
    const ownerDisplayName =
      mode === 'personal' ? effectiveAccountName : personName.trim() || fallbackNameFromEmail(normalizedEmail);
    idempotencyKeyRef.current ??= crypto.randomUUID();

    setBusy(true);
    setError('');
    try {
      // Single atomic PostgreSQL transaction: organization + Default workspace +
      // owner (with one-time self-set-password link, zero plaintext password) + optional trial credit.
      const res = await client.onboardPlatformCustomer(
        {
          name: effectiveAccountName,
          account_kind: accountKind,
          create_default_workspace: true,
          owner: wantsLogin
            ? {
                name: ownerDisplayName,
                email: normalizedEmail,
                password: null,
              }
            : null,
          trial_credit_nanos: grantNanos,
        },
        { idempotencyKey: idempotencyKeyRef.current },
      );
      const created = res.data;
      if (!created?.id || !created.name) {
        throw new Error('Creation could not be confirmed.');
      }
      idempotencyKeyRef.current = null;
      const companyMeta: CompanyMetadata = { id: created.id, name: created.name };
      const trialCreditFormatted = created.trial_credit_nanos ? money(created.trial_credit_nanos, created.currency || currency) : '';
      if (created.trial_credit_nanos) {
        notifyFundingChanged(created.id);
      }

      onCreated(companyMeta, {
        completedSetup: true,
        workspaceCreated: Boolean(created.workspace_id),
        ownerName: created.owner_name ?? undefined,
        ownerEmail: created.owner_email ?? undefined,
        accountKind,
      });

      const setupUrl =
        created.password_setup_path && typeof window !== 'undefined'
          ? new URL(created.password_setup_path, window.location.origin).href
          : created.password_setup_path ?? '';

      setHandoff({
        company: companyMeta,
        mode,
        workspaceName: created.workspace_name ?? 'Default',
        personName: created.owner_name ?? '',
        email: created.owner_email ?? '',
        oneTimeLinkUrl: setupUrl,
        oneTimeLinkKind: setupUrl ? 'password_setup' : 'none',
        emailSent: created.password_setup_email_sent === true,
        trialCreditFormatted,
      });
    } catch (reason) {
      const status = (reason as { status?: number })?.status;
      if (status === 409) {
        setEmailAvailability('taken');
        idempotencyKeyRef.current = null;
        setError(
          uiT(
            'This email is already registered. No customer, workspace, or member was created.',
            '该邮箱已被注册。未创建任何客户、工作空间或成员。',
          ),
        );
      } else if (status === 400 || status === 422) {
        idempotencyKeyRef.current = null;
        setError(reason instanceof Error ? reason.message : uiT('Check the customer details.', '请核对客户信息。'));
      } else {
        setError(
          uiT(
            'Creation could not be confirmed. Retrying reuses the same request key and cannot create a duplicate customer.',
            '未能确认创建结果。点击重试将复用原幂等请求键，不会重复创建客户。',
          ),
        );
      }
    } finally {
      setBusy(false);
    }
  }

  const handoffCopyText = handoff
    ? [
        handoff.email ? `${uiT('Email', '邮箱')}: ${handoff.email}` : '',
        handoff.oneTimeLinkUrl
          ? `${
              handoff.oneTimeLinkKind === 'member_invite'
                ? uiT('One-time invitation link', '一次性邀请链接')
                : uiT('One-time password setup link (valid 24 hours)', '一次性自助设密链接（24 小时内有效）')
            }: ${handoff.oneTimeLinkUrl}`
          : '',
        handoff.trialCreditFormatted ? `${uiT('Trial credit', '试用赠金')}: ${handoff.trialCreditFormatted}` : '',
      ]
        .filter(Boolean)
        .join('\n')
    : '';

  const canSubmit =
    mode === 'existing'
      ? Boolean(!busy && selectedExistingCompany && email.trim())
      : Boolean(
          !busy &&
            ready &&
            currency &&
            effectiveAccountName &&
            (mode === 'organization' || Boolean(email.trim())) &&
            emailAvailability !== 'taken',
        );

  return (
    <Dialog open={open} onOpenChange={value => { if (!value) closeDialog(); else onOpenChange(true); }}>
      <DialogContent className="sm:max-w-lg" onCloseAutoFocus={event => { event.preventDefault(); onRestoreFocus(); }}>
        {handoff ? (
          <>
            <DialogHeader className="text-left">
              <DialogTitle>{uiT('Customer ready', '客户账号已就绪')}</DialogTitle>
              <DialogDescription>
                {handoff.oneTimeLinkUrl
                  ? handoff.oneTimeLinkKind === 'member_invite'
                    ? uiT(
                        'Share this single-use invitation link with the recipient. No plaintext password was created.',
                        '请将此一次性邀请链接发送给对方，管理员全程不接触明文密码。',
                      )
                    : uiT(
                        'Share this single-use setup link so the customer sets their own password directly. No plaintext password was created or stored.',
                        '请将此一次性设密链接发给客户，由其本人设置密码；系统未生成或展示明文密码。',
                      )
                  : uiT('Customer account and Default workspace are ready.', '客户与默认工作空间已创建完成。')}
              </DialogDescription>
            </DialogHeader>
            <div className="space-y-3 rounded-xl bg-muted/50 p-4 text-sm">
              <div className="flex items-center justify-between gap-3">
                <span className="text-muted-foreground">
                  {handoff.mode === 'personal' ? uiT('Customer', '客户') : uiT('Organization', '所属组织')}
                </span>
                <span className="font-medium">{handoff.company.name}</span>
              </div>
              {handoff.personName && handoff.mode !== 'personal' && (
                <div className="flex items-center justify-between gap-3">
                  <span className="text-muted-foreground">
                    {handoff.mode === 'existing' ? uiT('Member', '成员姓名') : uiT('Owner', '负责人')}
                  </span>
                  <span className="font-medium">{handoff.personName}</span>
                </div>
              )}
              {handoff.trialCreditFormatted && (
                <div className="flex items-center justify-between gap-3">
                  <span className="text-muted-foreground">{uiT('Trial credit', '试用赠金')}</span>
                  <span className="font-medium tabular-nums">{handoff.trialCreditFormatted}</span>
                </div>
              )}
              {handoff.email && (
                <div className="border-t border-border/60 pt-2.5 flex items-center justify-between gap-3">
                  <span className="text-muted-foreground shrink-0">{uiT('Email', '邮箱')}</span>
                  <code className="truncate font-mono text-xs select-all">{handoff.email}</code>
                </div>
              )}
              {handoff.oneTimeLinkUrl && (
                <div className="space-y-1.5 border-t border-border/60 pt-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-muted-foreground text-xs">
                      {handoff.oneTimeLinkKind === 'member_invite'
                        ? uiT('One-time invitation link', '一次性邀请链接')
                        : uiT('One-time password setup link (shown once)', '一次性设密链接（仅展示一次）')}
                    </span>
                    {handoff.emailSent && (
                      <span className="text-xs text-emerald-700 dark:text-emerald-400">
                        {uiT('Email sent', '已发邮件')}
                      </span>
                    )}
                  </div>
                  <code className="block break-all rounded bg-background/80 p-2 font-mono text-xs select-all">
                    {handoff.oneTimeLinkUrl}
                  </code>
                </div>
              )}
            </div>
            <DialogFooter>
              {handoff.oneTimeLinkUrl && (
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    void navigator.clipboard.writeText(handoffCopyText).then(() => {
                      setCopiedHandoff(true);
                      window.setTimeout(() => setCopiedHandoff(false), 1800);
                    }).catch(() => {
                      /* Clipboard may be unavailable; text remains selectable above. */
                    });
                  }}
                >
                  {copiedHandoff ? <IconCheck size={15} aria-hidden="true" /> : <IconCopy size={15} aria-hidden="true" />}
                  <span>{copiedHandoff ? uiT('Copied', '已复制') : uiT('Copy one-time link', '复制一次性链接')}</span>
                </Button>
              )}
              <Button type="button" onClick={closeDialog}>
                {uiT('Done', '完成')}
              </Button>
            </DialogFooter>
          </>
        ) : (
          <>
            <DialogHeader className="text-left">
              <DialogTitle>{uiT('New customer')}</DialogTitle>
              <DialogDescription>
                {mode === 'personal'
                  ? uiT(
                      'Creates a personal customer with a Default workspace and a single-use link so the customer sets their own password. Model calls remain blocked until funded or given trial credit.',
                      '创建个人客户与默认工作空间，并生成一次性设密链接由客户本人设密；入账或发放试用赠金后即可调用模型。',
                    )
                  : mode === 'existing'
                    ? uiT(
                        'Issues a single-use invitation link to join an existing organization. The recipient sets their own password and uses the organization’s existing funding.',
                        '向已有组织发放一次性邀请链接，由受邀人本人设密；加入后复用组织现有资金与调用权限。',
                      )
                    : uiT(
                        'Creates an organization and Default workspace. Add an owner email to send a single-use password setup link; model calls start once funded or given trial credit.',
                        '创建组织与默认工作空间；填写负责人邮箱后会生成一次性设密链接由其本人设密，入账或发放试用赠金后即可调用模型。',
                      )}
              </DialogDescription>
            </DialogHeader>
            <form onSubmit={submit} onKeyDown={blockInputEnterSubmit} className="space-y-4">
              <div className="grid gap-2">
                <Label>{uiT('Account type', '账号类型')}</Label>
                <fieldset
                  aria-label={uiT('Account type', '账号类型')}
                  className={`grid grid-cols-1 gap-2 border-0 p-0 m-0 ${existingCompanies.length > 0 ? 'sm:grid-cols-3' : 'sm:grid-cols-2'}`}
                >
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    aria-pressed={mode === 'personal'}
                    disabled={busy}
                    onClick={() => switchMode('personal')}
                  >
                    {uiT('Personal account', '个人账户')}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    aria-pressed={mode === 'organization'}
                    disabled={busy}
                    onClick={() => switchMode('organization')}
                  >
                    {uiT('New organization', '新建组织')}
                  </Button>
                  {existingCompanies.length > 0 && (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      aria-pressed={mode === 'existing'}
                      disabled={busy}
                      onClick={() => switchMode('existing')}
                    >
                      {uiT('Join organization', '加入已有组织')}
                    </Button>
                  )}
                </fieldset>
              </div>

              {mode === 'organization' && (
                <div className="grid gap-2">
                  <Label htmlFor="customer-organization-name">{uiT('Organization name', '组织名称')}</Label>
                  <Input
                    id="customer-organization-name"
                    required
                    maxLength={200}
                    placeholder={uiT('e.g. Acme Corp', '例如：Acme Corp')}
                    value={organizationName}
                    disabled={busy}
                    onChange={event => { idempotencyKeyRef.current = null; setOrganizationName(event.target.value); setError(''); }}
                  />
                </div>
              )}

              {mode === 'existing' && (
                <div className="grid gap-3 sm:grid-cols-2">
                  <div className="grid gap-2">
                    <Label>{uiT('Target organization', '所属组织')}</Label>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="outline"
                          disabled={busy}
                          aria-label={uiT('Target organization', '所属组织')}
                          className="justify-between font-normal"
                        >
                          <span className="truncate">
                            {selectedExistingCompany
                              ? customerDisplayName(selectedExistingCompany, uiT)
                              : uiT('Select organization', '选择组织')}
                          </span>
                          <IconChevronDown size={16} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start" className="max-h-72 w-72 overflow-y-auto p-1.5">
                        <Input
                          value={companyFilter}
                          placeholder={uiT('Filter organizations…', '搜索组织或邮箱…')}
                          aria-label={uiT('Filter organizations', '筛选组织')}
                          className="mb-1.5 h-8 text-xs"
                          onChange={event => setCompanyFilter(event.target.value)}
                          onKeyDown={event => {
                            if (event.key.length === 1 || event.key === 'Backspace' || event.key === 'Delete') {
                              event.stopPropagation();
                            }
                          }}
                        />
                        <DropdownMenuRadioGroup value={targetCompanyId} onValueChange={setTargetCompanyId}>
                          {filteredExistingCompanies.map(item => (
                            <DropdownMenuRadioItem key={item.organization_id} value={item.organization_id}>
                              <span className="min-w-0">
                                <span className="block truncate">{customerDisplayName(item, uiT)}</span>
                                {item.owner?.email && (
                                  <span className="block truncate text-xs text-muted-foreground">{item.owner.email}</span>
                                )}
                              </span>
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                  <div className="grid gap-2">
                    <Label>{uiT('Role')}</Label>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          variant="outline"
                          disabled={busy}
                          aria-label={uiT('Member role', '成员角色')}
                          className="justify-between font-normal"
                        >
                          <span>{memberRoleLabel(memberRole, uiT)}</span>
                          <IconChevronDown size={16} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start">
                        <DropdownMenuRadioGroup
                          value={memberRole}
                          onValueChange={value => setMemberRole(value as MemberRoleOption)}
                        >
                          <DropdownMenuRadioItem value="owner">{memberRoleLabel('owner', uiT)}</DropdownMenuRadioItem>
                          <DropdownMenuRadioItem value="admin">{memberRoleLabel('admin', uiT)}</DropdownMenuRadioItem>
                          <DropdownMenuRadioItem value="viewer">{memberRoleLabel('viewer', uiT)}</DropdownMenuRadioItem>
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                </div>
              )}

              <div className="grid gap-2">
                <Label htmlFor="customer-login-email">
                  {mode === 'organization' ? uiT('Owner email (optional)', '负责人邮箱（选填）') : uiT('Recipient email', '登录 / 邀请邮箱')}
                </Label>
                <Input
                  id="customer-login-email"
                  type="email"
                  required={mode !== 'organization'}
                  maxLength={254}
                  autoComplete="off"
                  placeholder="name@example.com"
                  aria-invalid={emailAvailability === 'taken' || undefined}
                  value={email}
                  disabled={busy}
                  onChange={event => { idempotencyKeyRef.current = null; setEmail(event.target.value); setError(''); }}
                />
                {mode !== 'existing' && emailAvailability === 'taken' && (
                  <p role="alert" className="text-xs text-destructive">
                    {uiT(
                      'This email is already registered. Choose another email or switch to "Join organization".',
                      '该邮箱已被注册。请更换邮箱，或切换为「加入已有组织」。',
                    )}
                  </p>
                )}
                {mode !== 'existing' && emailAvailability === 'available' && (
                  <p className="text-xs text-muted-foreground">
                    {uiT(
                      'A single-use self-set-password link will be generated so the owner chooses their own password.',
                      '将自动生成一次性自助设密链接，由客户本人设置密码，管理员无明文密码。',
                    )}
                  </p>
                )}
              </div>

              <div className="grid gap-2">
                <Label htmlFor="customer-person-name">
                  {mode === 'organization' ? uiT('Owner name (optional)', '负责人姓名（选填）') : uiT('Name (optional)', '姓名 / 称呼（选填）')}
                </Label>
                <Input
                  id="customer-person-name"
                  maxLength={200}
                  placeholder={uiT('Defaults to email prefix', '留空自动取邮箱前缀')}
                  value={personName}
                  disabled={busy}
                  onChange={event => { idempotencyKeyRef.current = null; setPersonName(event.target.value); }}
                />
              </div>

              {mode !== 'existing' && token && currency && (() => {
                const trimmedTrial = trialAmount.trim();
                const isCustomTrial = Boolean(trimmedTrial) && !(TRIAL_CREDIT_PRESETS as readonly string[]).includes(trimmedTrial);
                return (
                  <div className="grid gap-2">
                    <Label htmlFor="customer-trial-credit">{uiF('Trial credit ({0}, optional)', [currency])}</Label>
                    <fieldset className="flex flex-wrap items-center gap-1.5" aria-label={uiF('Trial credit ({0}, optional)', [currency])}>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        aria-pressed={!trimmedTrial}
                        disabled={busy}
                        onClick={() => { idempotencyKeyRef.current = null; setTrialAmount(''); }}
                      >
                        {uiT('None', '不发')}
                      </Button>
                      {TRIAL_CREDIT_PRESETS.map(preset => (
                        <Button
                          key={preset}
                          type="button"
                          size="sm"
                          variant="outline"
                          aria-pressed={trimmedTrial === preset}
                          disabled={busy}
                          onClick={() => { idempotencyKeyRef.current = null; setTrialAmount(preset); }}
                        >
                          {currency === 'USD' ? `$${preset}` : `${preset} ${currency}`}
                        </Button>
                      ))}
                      <Input
                        id="customer-trial-credit"
                        inputMode="decimal"
                        placeholder={uiT('Custom', '自定义')}
                        className={`h-8 w-24 text-sm tabular-nums ${isCustomTrial ? 'border-[var(--choice-active-border)] bg-[var(--choice-active-bg)] dark:bg-[var(--choice-active-bg)] text-[var(--choice-active-fg)] font-semibold' : ''}`}
                        value={trialAmount}
                        disabled={busy}
                        onChange={event => { idempotencyKeyRef.current = null; setTrialAmount(event.target.value); }}
                      />
                    </fieldset>
                  </div>
                );
              })()}

              {mode !== 'existing' && currencyError && (
                <Alert>
                  <AlertDescription>
                    {uiT(currencyError)} <Link to="/admin/settings" className="underline">{uiT('Open Settings')}</Link>
                  </AlertDescription>
                </Alert>
              )}
              {error && <Alert variant="destructive"><AlertDescription>{uiT(error)}</AlertDescription></Alert>}
              <DialogFooter>
                <Button type="button" variant="outline" disabled={busy} onClick={closeDialog}>{uiT('Close')}</Button>
                <Button type="submit" disabled={!canSubmit}>
                  {busy
                    ? uiT('Creating…')
                    : idempotencyKeyRef.current
                      ? uiT('Retry creation')
                      : mode === 'existing'
                        ? uiT('Create invitation', '生成邀请链接')
                        : uiT('Create customer', '创建客户')}
                </Button>
              </DialogFooter>
            </form>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
