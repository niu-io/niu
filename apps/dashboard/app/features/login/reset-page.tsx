import ThemeMenu from '@/shell/ThemeMenu';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation } from 'react-router';
import { IconChevronDown, IconEye, IconEyeOff, IconLanguage } from '@tabler/icons-react';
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
import { useBranding } from '@/shell/branding';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale, useLocale as useUILocale, type Locale } from '@/shell/ui-locale';

const UTF8 = new TextEncoder();

/** The reset secret rides in the URL fragment, so it never reaches server logs or Referer headers. */
function tokenFromHash(hash: string) {
  const value = new URLSearchParams(hash.replace(/^#/, '')).get('token') ?? '';
  return /^niu_reset_[0-9a-f]{64}$/.test(value) ? value : '';
}

export default function ResetPasswordRoute() {
  const { t: uiT, format: uiF } = useUILocale();
  const { locale, setLocale, t } = useLocale();
  const { settings: branding, logo } = useBranding();
  const context = useDashboardContext();
  const location = useLocation();
  // Keep the secret only in memory and drop it from the address bar and history entry.
  const [token, setToken] = useState(() => tokenFromHash(location.hash));
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [done, setDone] = useState(false);
  const [invalidField, setInvalidField] = useState('');
  const [errorMessage, setErrorMessage] = useState('');
  const activeRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    const consumeHash = (rawHash: string) => {
      if (!rawHash) return;
      const next = tokenFromHash(rawHash);
      if (next) {
        setToken(next);
        setDone(false);
        setErrorMessage('');
        setInvalidField('');
      }
      window.history.replaceState(window.history.state, '', `${location.pathname}${location.search}`);
    };
    consumeHash(location.hash || window.location.hash);
    const onHashChange = () => consumeHash(window.location.hash);
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, [location.hash, location.pathname, location.search]);
  useEffect(() => () => activeRequest.current?.abort(), []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitting || !token) return;
    const reject = (id: string, message: string) => {
      setInvalidField(id);
      setErrorMessage(message);
      event.currentTarget.querySelector<HTMLElement>(`#${id}`)?.focus();
    };
    if ([...password].length < 8 || UTF8.encode(password).length > 1024) {
      reject('reset-password',
        t('Choose a password with at least 8 characters and at most 1024 bytes.', '密码需至少包含 8 个字符，且不超过 1024 字节。'));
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
          setErrorMessage(body?.error?.message
            ? uiT(body.error.message)
            : t('This reset link is invalid or has expired. Ask your administrator for a new one.', '该重置链接无效或已过期，请联系管理员重新生成。'));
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
    : done ? t('Password updated', '密码已更新') : t('Forgot your password?', '忘记密码？');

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
                <span>{locale === 'zh-CN' ? '简体中文' : 'English'}</span>
                <IconChevronDown size={14} aria-hidden="true" />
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
        <section className="dashboard-login-card sm:w-[400px]" aria-label={title}>
          <div className="dashboard-login-header space-y-2">
            <h1>{title}</h1>
          </div>
          {done ? (
            <div className="space-y-4">
              <p className="dashboard-login-status" role="status">
                {t('Your password was changed and every existing session was signed out. Sign in with the new password.',
                  '密码已修改，所有已有会话均已登出。请使用新密码登录。')}
              </p>
              <Button asChild className="w-full"><Link to="/login">{t('Sign in', '登录')}</Link></Button>
            </div>
          ) : token ? (
            <form className="dashboard-login-form space-y-4" onSubmit={event => void submit(event)} noValidate>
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
          ) : (
            <div className="space-y-4">
              <p className="dashboard-login-intro">
                {t('Niu does not email password resets. Ask your organization owner or administrator for a one-time reset link, then open it on this device.',
                  'Niu 不会通过邮件发送密码重置。请向您的组织所有者或管理员索取一次性重置链接，并在此设备上打开。')}
              </p>
              <ol className="list-decimal space-y-1.5 pl-5 text-sm text-muted-foreground">
                <li>{t('An owner or administrator opens Members, selects your name and chooses Reset password.', '所有者或管理员打开“成员”，选择您的姓名并点击“重置密码”。')}</li>
                <li>{t('They send you the link. It works once and expires after one hour.', '他们将链接发给您。链接仅可使用一次，一小时后过期。')}</li>
                <li>{t('You choose a new password and sign in again.', '您设置新密码并重新登录。')}</li>
              </ol>
              <p className="text-sm text-muted-foreground">
                {t('Installation administrators can also sign in with the administrator token and change their password in account settings.',
                  '实例管理员也可使用管理员令牌登录，并在账户设置中修改密码。')}
              </p>
              <Button asChild variant="outline" className="w-full"><Link to="/login">{t('Back to sign in', '返回登录')}</Link></Button>
            </div>
          )}
        </section>
      </div>
    </main>
  );
}
