import { authJourneyHref } from '@/shell/login-return';
import ThemeMenu from '@/shell/ThemeMenu';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation } from 'react-router';
import { IconChevronDown, IconEye, IconEyeOff, IconLanguage } from '@tabler/icons-react';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import NiuBrand from '@/components/NiuBrand';
import { loadAuthConfig } from '@/lib/auth-config';
import { useBranding } from '@/shell/branding';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale, useLocale as useUILocale, type Locale } from '@/shell/ui-locale';

const UTF8 = new TextEncoder();
const RESEND_COOLDOWN_SECONDS = 60;

function parseRetryAfterSeconds(header: string | null) {
  const parsed = Number.parseInt(header?.trim() ?? '', 10);
  return Number.isFinite(parsed) && parsed > 0 ? Math.min(parsed, 300) : RESEND_COOLDOWN_SECONDS;
}

/** The reset secret rides in the URL fragment so it never reaches server logs or Referer headers. */
function tokenFromLocation(hash: string, search: string) {
  const fromHash = new URLSearchParams(hash.replace(/^#/, '')).get('token') ?? '';
  const candidate = fromHash || (new URLSearchParams(search).get('token') ?? '');
  return /^niu_reset_[0-9a-f]{64}$/.test(candidate) ? candidate : '';
}

function initialEmailFromSearch(search: string) {
  const raw = new URLSearchParams(search).get('email')?.trim() ?? '';
  return raw && raw.length <= 254 && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(raw) ? raw : '';
}

function scrubLocationSecret(pathname: string, search: string) {
  const params = new URLSearchParams(search);
  params.delete('token');
  const nextSearch = params.size ? `?${params.toString()}` : '';
  window.history.replaceState(window.history.state, '', `${pathname}${nextSearch}`);
}

export default function ResetPasswordRoute() {
  const { t: uiT, format: uiF } = useUILocale();
  const { locale, setLocale, t } = useLocale();
  const { settings: branding, logo } = useBranding();
  const context = useDashboardContext();
  const location = useLocation();
  // Keep the secret only in memory and drop it from the address bar and history entry.
  const [token, setToken] = useState(() => tokenFromLocation(location.hash, location.search));
  const [email, setEmail] = useState(() => initialEmailFromSearch(location.search));
  const loginHref = authJourneyHref('/login', new URLSearchParams(location.search).get('returnTo'), initialEmailFromSearch(location.search));
  const [emailResetEnabled, setEmailResetEnabled] = useState<boolean | null>(null);
  const [configError, setConfigError] = useState(false);
  const [configRetry, setConfigRetry] = useState(0);
  const [requestSentTo, setRequestSentTo] = useState('');
  const [resendCount, setResendCount] = useState(0);
  const [resendCooldown, setResendCooldown] = useState(0);
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [done, setDone] = useState(false);
  const [invalidField, setInvalidField] = useState('');
  const [errorMessage, setErrorMessage] = useState('');
  const activeRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    const consumeLocation = (rawHash: string, rawSearch: string) => {
      const hasSecretParam = Boolean(rawHash) || new URLSearchParams(rawSearch).has('token');
      if (!hasSecretParam) return;
      const next = tokenFromLocation(rawHash, rawSearch);
      if (next) {
        setToken(next);
        setDone(false);
        setRequestSentTo('');
        setResendCount(0);
        setResendCooldown(0);
        setErrorMessage('');
        setInvalidField('');
      }
      scrubLocationSecret(location.pathname, rawSearch);
    };
    consumeLocation(location.hash || window.location.hash, location.search || window.location.search);
    const onHashChange = () => consumeLocation(window.location.hash, window.location.search);
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, [location.hash, location.pathname, location.search]);

  useEffect(() => {
    if (token) return;
    const controller = new AbortController();
    setConfigError(false);
    void loadAuthConfig({ signal: controller.signal })
      .then(config => {
        if (!controller.signal.aborted) {
          setEmailResetEnabled(Boolean(config.password_login && config.password_reset_email));
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          setConfigError(true);
        }
      });
    return () => controller.abort();
  }, [token, configRetry]);

  useEffect(() => {
    if (resendCooldown <= 0) return;
    const timer = window.setTimeout(() => {
      setResendCooldown(seconds => Math.max(0, seconds - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [resendCooldown]);

  useEffect(() => () => activeRequest.current?.abort(), []);

  async function sendForgotPasswordEmail(targetEmail: string, isResend: boolean) {
    setInvalidField('');
    setErrorMessage('');
    setSubmitting(true);
    activeRequest.current?.abort();
    const controller = new AbortController();
    activeRequest.current = controller;
    try {
      const response = await fetch('/api/v1/auth/password/forgot', {
        method: 'POST',
        headers: { accept: 'application/json', 'content-type': 'application/json' },
        body: JSON.stringify({ email: targetEmail }),
        signal: controller.signal,
      });
      if (!response.ok) {
        if (response.status === 429) {
          if (isResend) {
            setResendCooldown(parseRetryAfterSeconds(response.headers.get('retry-after')));
          }
          setErrorMessage(t('Too many requests. Wait a minute and try again.', '请求过于频繁，请稍等一分钟后重试。'));
        } else if (response.status === 400) {
          setRequestSentTo('');
          setResendCount(0);
          setResendCooldown(0);
          setInvalidField('forgot-email');
          setErrorMessage(t('Enter a valid email address.', '请输入有效的邮箱地址。'));
        } else if (response.status === 501) {
          setRequestSentTo('');
          setResendCount(0);
          setResendCooldown(0);
          setEmailResetEnabled(false);
        } else {
          setErrorMessage(
            t(
              'Could not send the reset email right now. Try again shortly, or ask your administrator for a reset link.',
              '暂时无法发送重置邮件。请稍后重试，或联系管理员获取重置链接。',
            ),
          );
        }
        return;
      }
      setRequestSentTo(targetEmail.toLowerCase());
      setResendCount(count => (isResend ? count + 1 : 0));
      setResendCooldown(RESEND_COOLDOWN_SECONDS);
    } catch {
      if (!controller.signal.aborted) {
        setErrorMessage(t('Could not reach the service. Try again.', '无法连接服务，请重试。'));
      }
    } finally {
      if (activeRequest.current === controller && !controller.signal.aborted) setSubmitting(false);
    }
  }

  async function submitEmailRequest(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting) return;
    const normalized = email.trim();
    if (
      !normalized ||
      UTF8.encode(normalized).length > 254 ||
      !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalized)
    ) {
      setInvalidField('forgot-email');
      setErrorMessage(t('Enter a valid email address.', '请输入有效的邮箱地址。'));
      event.currentTarget.querySelector<HTMLElement>('#forgot-email')?.focus();
      return;
    }
    await sendForgotPasswordEmail(normalized, false);
  }

  async function resendEmailRequest() {
    if (submitting || resendCooldown > 0 || !requestSentTo) return;
    await sendForgotPasswordEmail(requestSentTo, true);
  }

  async function submitNewPassword(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting || !token) return;
    const reject = (id: string, message: string) => {
      setInvalidField(id);
      setErrorMessage(message);
      event.currentTarget.querySelector<HTMLElement>(`#${id}`)?.focus();
    };
    if ([...password].length < 8 || UTF8.encode(password).length > 1024) {
      reject(
        'reset-password',
        t(
          'Choose a password with at least 8 characters and at most 1024 bytes.',
          '密码需至少包含 8 个字符，且不超过 1024 字节。',
        ),
      );
      return;
    }
    if (password !== confirm) {
      reject('reset-confirm', t('The two passwords do not match.', '两次输入的密码不一致。'));
      return;
    }
    setInvalidField('');
    setErrorMessage('');
    setSubmitting(true);
    activeRequest.current?.abort();
    const controller = new AbortController();
    activeRequest.current = controller;
    try {
      const response = await fetch('/api/v1/auth/password/reset', {
        method: 'POST',
        headers: { accept: 'application/json', 'content-type': 'application/json' },
        body: JSON.stringify({ token, password }),
        signal: controller.signal,
      });
      if (!response.ok) {
        if (response.status === 429) {
          setErrorMessage(t('Too many attempts. Wait a minute and try again.', '尝试次数过多，请稍等一分钟后重试。'));
        } else if (response.status === 400) {
          const body = await response.json().catch(() => null) as { error?: { message?: string } } | null;
          setErrorMessage(
            body?.error?.message
              ? uiT(body.error.message)
              : t(
                'This reset link is invalid or has expired. Request a new link or ask your administrator.',
                '该重置链接无效或已过期，请重新获取或联系管理员。',
              ),
          );
        } else {
          setErrorMessage(t('Could not reset the password. Try again.', '无法重置密码，请重试。'));
        }
        return;
      }
      setPassword('');
      setConfirm('');
      setDone(true);
    } catch {
      if (!controller.signal.aborted) {
        setErrorMessage(t('Could not reach the service. Try again.', '无法连接服务，请重试。'));
      }
    } finally {
      if (activeRequest.current === controller && !controller.signal.aborted) setSubmitting(false);
    }
  }

  const title = token && !done
    ? t('Set a new password', '设置新密码')
    : done
      ? t('Password updated', '密码已更新')
      : requestSentTo
        ? t('Check your email', '请查收邮件')
        : t('Forgot your password?', '忘记密码？');

  return (
    <main className="dashboard-login">
      <header className="dashboard-login-topbar">
        <Link className="dashboard-login-brand" to="/" aria-label={uiF('{0} home', [branding.display_name])}>
          {branding.display_name === 'Niu' && !branding.logo_data_url ? (
            <NiuBrand locale={locale} />
          ) : (
            <>
              <img src={logo} alt="" />
              <span>{branding.display_name === 'Niu' ? t('Niu', 'Niu') : branding.display_name}</span>
            </>
          )}
        </Link>
        <nav aria-label={uiT('Public resources')} className="dashboard-login-nav">
          <Button asChild variant="ghost" size="sm">
            <a href="/docs/">{t('Docs', '文档')}</a>
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="ghost" size="sm" aria-label={uiT('Language')}>
                <IconLanguage size={16} aria-hidden="true" />
                <span className="max-[380px]:sr-only">{locale === 'zh-CN' ? '简体中文' : 'English'}</span>
                <IconChevronDown size={14} className="max-[380px]:hidden" aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuRadioGroup value={locale} onValueChange={value => setLocale(value as Locale)}>
                <DropdownMenuRadioItem value="en">English</DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="zh-CN">简体中文</DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
          <TooltipProvider><ThemeMenu context={context} side="bottom" /></TooltipProvider>
        </nav>
      </header>
      <div className="dashboard-login-stage">
        <section className="dashboard-login-card" aria-label={title}>
          <div className="dashboard-login-header space-y-2">
            <h1>{title}</h1>
          </div>
          {done ? (
            <div className="space-y-4">
              <p className="dashboard-login-status" role="status">
                {t(
                  'Your password was changed and every existing session was signed out. Sign in with the new password.',
                  '密码已修改，所有已有会话均已登出。请使用新密码登录。',
                )}
              </p>
              <Button asChild className="w-full"><Link to={loginHref}>{t('Sign in', '登录')}</Link></Button>
            </div>
          ) : token ? (
            <form className="dashboard-login-form space-y-4" onSubmit={event => void submitNewPassword(event)} noValidate>
              <p className="dashboard-login-intro">
                {t('Choose a new password for your account. This link works once.', '为您的账户设置新密码。此链接仅可使用一次。')}
              </p>
              <div className="grid gap-2">
                <Label htmlFor="reset-password">{t('New password', '新密码')}</Label>
                <div className="relative">
                  <Input
                    id="reset-password"
                    type={showPassword ? 'text' : 'password'}
                    autoComplete="new-password"
                    autoFocus
                    required
                    value={password}
                    aria-invalid={invalidField === 'reset-password' || undefined}
                    onChange={event => { setPassword(event.target.value); setInvalidField(''); setErrorMessage(''); }}
                    className="pr-10"
                  />
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    className="absolute right-1 top-1/2 -translate-y-1/2"
                    aria-label={showPassword ? t('Hide password', '隐藏密码') : t('Show password', '显示密码')}
                    aria-pressed={showPassword}
                    onClick={() => setShowPassword(value => !value)}
                  >
                    {showPassword ? <IconEyeOff size={16} aria-hidden="true" /> : <IconEye size={16} aria-hidden="true" />}
                  </Button>
                </div>
              </div>
              <div className="grid gap-2">
                <Label htmlFor="reset-confirm">{t('Confirm new password', '确认新密码')}</Label>
                <Input
                  id="reset-confirm"
                  type={showPassword ? 'text' : 'password'}
                  autoComplete="new-password"
                  required
                  value={confirm}
                  aria-invalid={invalidField === 'reset-confirm' || undefined}
                  onChange={event => { setConfirm(event.target.value); setInvalidField(''); setErrorMessage(''); }}
                />
              </div>
              {errorMessage && <p className="dashboard-login-error" role="alert">{errorMessage}</p>}
              <Button type="submit" className="w-full" disabled={submitting}>
                {submitting ? t('Saving…', '保存中…') : t('Save new password', '保存新密码')}
              </Button>
            </form>
          ) : requestSentTo ? (
            <div className="space-y-4">
              <p className="dashboard-login-status" role="status">
                {(resendCount > 0
                  ? t(
                    'If an active account exists for {0}, we sent a new one-time password reset link. Use the newest email — earlier links are no longer valid.',
                    '如果 {0} 已注册且处于有效状态，我们已重新发送一次性密码重置链接。请使用最新一封邮件中的链接，旧链接已失效。',
                  )
                  : t(
                    'If an active account exists for {0}, we sent a one-time password reset link. Check your inbox and spam folder — the link expires in 1 hour.',
                    '如果 {0} 已注册且处于有效状态，我们已发送包含一次性密码重置链接的邮件。请检查收件箱及垃圾邮件，链接有效期为 1 小时。',
                  )
                ).replace('{0}', requestSentTo)}
              </p>
              {errorMessage && <p className="dashboard-login-error" role="alert">{errorMessage}</p>}
              <div className="flex flex-col gap-2">
                <Button
                  type="button"
                  variant="outline"
                  className="w-full"
                  disabled={submitting || resendCooldown > 0}
                  onClick={() => void resendEmailRequest()}
                >
                  {submitting
                    ? t('Sending…', '发送中…')
                    : resendCooldown > 0
                      ? t('Resend email in {0}s', '{0} 秒后可重新发送').replace('{0}', String(resendCooldown))
                      : t('Resend email', '重新发送邮件')}
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  className="w-full"
                  onClick={() => {
                    setRequestSentTo('');
                    setResendCount(0);
                    setResendCooldown(0);
                    setErrorMessage('');
                  }}
                >
                  {t('Use a different email', '使用其他邮箱')}
                </Button>
                <Button asChild variant="ghost" className="w-full">
                  <Link to={loginHref}>{t('Back to sign in', '返回登录')}</Link>
                </Button>
              </div>
            </div>
          ) : configError ? (
            <div className="space-y-4">
              <p className="dashboard-login-error" role="alert">
                {t('Could not check password recovery availability. Please try again.', '无法检查密码找回配置，请重试。')}
              </p>
              <Button type="button" variant="outline" className="w-full" onClick={() => setConfigRetry(v => v + 1)}>
                {t('Try again', '重试')}
              </Button>
              <Button asChild variant="ghost" className="w-full"><Link to={loginHref}>{t('Back to sign in', '返回登录')}</Link></Button>
            </div>
          ) : emailResetEnabled === null ? (
            <FormSectionSkeleton fields={1} label={t('Checking password recovery availability…', '正在检查密码找回配置…')} />
          ) : emailResetEnabled ? (
            <form className="dashboard-login-form space-y-4" onSubmit={event => void submitEmailRequest(event)} noValidate>
              <p className="dashboard-login-intro">
                {t(
                  'Enter your account email and we will send you a one-time link to reset your password.',
                  '输入您的账号邮箱，我们将发送一封包含一次性密码重置链接的邮件。',
                )}
              </p>
              <div className="grid gap-2">
                <Label htmlFor="forgot-email">{t('Email', '邮箱')}</Label>
                <Input
                  id="forgot-email"
                  type="email"
                  placeholder="name@company.com"
                  autoComplete="email"
                  autoFocus
                  required
                  disabled={submitting}
                  value={email}
                  aria-invalid={invalidField === 'forgot-email' || undefined}
                  onChange={event => { setEmail(event.target.value); setInvalidField(''); setErrorMessage(''); }}
                />
              </div>
              {errorMessage && <p className="dashboard-login-error" role="alert">{errorMessage}</p>}
              <Button type="submit" className="w-full" disabled={submitting}>
                {submitting ? t('Sending…', '发送中…') : t('Send reset link', '发送重置链接')}
              </Button>
              <Button asChild variant="outline" className="w-full">
                <Link to={loginHref}>{t('Back to sign in', '返回登录')}</Link>
              </Button>
            </form>
          ) : (
            <div className="space-y-4">
              <p className="dashboard-login-intro">
                {t(
                  'Email password recovery is not configured on this installation. Ask your organization owner or administrator for a one-time reset link, then open it on this device.',
                  '此实例尚未配置邮件找回密码。请向您的组织所有者或管理员索取一次性重置链接，并在此设备上打开。',
                )}
              </p>
              <ol className="list-decimal space-y-1.5 pl-5 text-sm text-muted-foreground">
                <li>{t('An owner or administrator opens Members, selects your name and chooses Reset password.', '所有者或管理员打开“成员”，选择您的姓名并点击“重置密码”。')}</li>
                <li>{t('They send you the link. It works once and expires after one hour.', '他们将链接发给您。链接仅可使用一次，一小时后过期。')}</li>
                <li>{t('You choose a new password and sign in again.', '您设置新密码并重新登录。')}</li>
              </ol>
              <p className="text-sm text-muted-foreground">
                {t(
                  'Installation administrators can also sign in with the administrator token and change their password in account settings.',
                  '实例管理员也可使用管理员令牌登录，并在账户设置中修改密码。',
                )}
              </p>
              <Button asChild variant="outline" className="w-full"><Link to={loginHref}>{t('Back to sign in', '返回登录')}</Link></Button>
            </div>
          )}
        </section>
      </div>
    </main>
  );
}
