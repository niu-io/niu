import { PolicyLinks } from '@/features/policies/policies';
import ThemeMenu from '@/shell/ThemeMenu';
import { TooltipProvider } from '@/components/ui/tooltip';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useLocation, useNavigate } from 'react-router';
import { IconBrandGithub, IconBrandGoogle, IconChevronDown, IconLanguage, IconSparkles, IconUserPlus } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { loadAuthConfig, peekAuthConfig, type AuthConfig, type OAuthProvider, type RegistrationModeConfig } from '@/lib/auth-config';
import { loadPublicCatalogModels } from '@/features/models/public-catalog';
import { useDashboardContext } from '@/shell/dashboard-context';
import { authJourneyHref, safeLoginReturn } from '@/shell/login-return';
import { useBranding } from '@/shell/branding';
import NiuBrand from '@/components/NiuBrand';
import { useLocale, type Locale } from '@/shell/ui-locale';

export default function LoginRoute() {
  const { t: uiT, format: uiF } = useUILocale();
  const { locale, setLocale, t } = useLocale();
  const {settings:branding,logo} = useBranding();
  const context = useDashboardContext();
  const navigate = useNavigate();
  const location = useLocation();
  const searchParams = new URLSearchParams(location.search);
  const registrationIntent =
    location.pathname.replace(/\/+$/, '') === '/register' || searchParams.get('intent') === 'register';
  const requestedReturn = (location.state as { from?: unknown } | null)?.from;
  const explicitReturn = safeLoginReturn(requestedReturn)
    ?? safeLoginReturn(searchParams.get('returnTo'));
  const returnTo = explicitReturn ?? '/workspaces/default/';
  const cachedConfig = peekAuthConfig();
  const initialUsableConfig =
    cachedConfig &&
    typeof cachedConfig.password_login === 'boolean' &&
    !(cachedConfig.password_login === true && cachedConfig.setup_required === true)
      ? cachedConfig
      : null;
  const navigateRef = useRef(navigate);
  navigateRef.current = navigate;
  const [memberLogin, setMemberLogin] = useState(() => initialUsableConfig?.password_login === true);
  const [demoLogin, setDemoLogin] = useState(() => initialUsableConfig?.demo_login === true);
  const [registrationMode, setRegistrationMode] = useState<RegistrationModeConfig>(() =>
    initialUsableConfig?.password_login === true &&
    (initialUsableConfig.registration_mode === 'approval_required' || initialUsableConfig.registration_mode === 'open')
      ? initialUsableConfig.registration_mode
      : 'disabled',
  );
  const [oauthProviders, setOauthProviders] = useState<OAuthProvider[]>(() =>
    initialUsableConfig?.password_login === true && Array.isArray(initialUsableConfig.oauth_providers)
      ? initialUsableConfig.oauth_providers.filter((provider): provider is OAuthProvider => provider === 'github' || provider === 'google')
      : [],
  );
  const registrationOpen = registrationMode === 'approval_required' || registrationMode === 'open';
  const oauthError = searchParams.get('oauth_error') ?? '';
  const demoAttempted = useRef(false);
  const directDemo = new URLSearchParams(location.search).get('demo') === '1';
  const request = useRef<AbortController|null>(null);
  const inFlight = useRef(false);
  const [username, setUsername] = useState(() => searchParams.get('email') ?? '');
  const [password, setPassword] = useState('');
  const [invalidField, setInvalidField] = useState<'local-username' | 'local-password' | null>(null);
  const [credentialMismatch, setCredentialMismatch] = useState(false);
  const [localError, setLocalError] = useState('');
  const [pendingApprovalNotice, setPendingApprovalNotice] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [checking, setChecking] = useState(() => initialUsableConfig === null);
  const [configurationFailed, setConfigurationFailed] = useState(() => initialUsableConfig !== null && initialUsableConfig.password_login !== true);
  const [signInNotConfigured, setSignInNotConfigured] = useState(() => initialUsableConfig?.password_login === false);
  const [configurationAttempt, setConfigurationAttempt] = useState(0);
  const [hasPublicModels, setHasPublicModels] = useState(false);

  // Installation credentials live in memory. Carry only the intended
  // dashboard destination through a full reload, never the credential.
  useEffect(() => {
    if (!context.token && signInNotConfigured && explicitReturn && /^\/admin(?:\/|$)/.test(explicitReturn)) {
      navigate('/setup', { replace: true, state: { from: explicitReturn } });
    }
  }, [context.token, signInNotConfigured, explicitReturn, navigate]);

  const applyAuthConfig = useCallback((value: AuthConfig): boolean => {
    const passwordEnabled = value.password_login === true;
    if (passwordEnabled && value.setup_required === true) {
      navigateRef.current('/setup', { replace: true });
      return true;
    }
    setMemberLogin(passwordEnabled);
    setDemoLogin(value.demo_login === true);
    setRegistrationMode(
      passwordEnabled && (value.registration_mode === 'approval_required' || value.registration_mode === 'open')
        ? value.registration_mode
        : 'disabled',
    );
    setOauthProviders(
      passwordEnabled && Array.isArray(value.oauth_providers)
        ? value.oauth_providers.filter((provider): provider is OAuthProvider => provider === 'github' || provider === 'google')
        : [],
    );
    setSignInNotConfigured(value.password_login === false);
    setConfigurationFailed(!passwordEnabled);
    return false;
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void loadPublicCatalogModels({ signal: controller.signal })
      .then(result => {
        if (!controller.signal.aborted) {
          setHasPublicModels(result.models.length > 0);
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          setHasPublicModels(false);
        }
      });
    return () => controller.abort();
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    let redirected = false;
    void loadAuthConfig({ signal: controller.signal, force: configurationAttempt > 0 })
      .then(value => {
        if (controller.signal.aborted) return;
        redirected = applyAuthConfig(value);
      })
      .catch(() => { if (!controller.signal.aborted) { setSignInNotConfigured(false); setConfigurationFailed(true); } })
      .finally(() => { if (!controller.signal.aborted && !redirected) setChecking(false); });
    return () => controller.abort();
  }, [configurationAttempt, applyAuthConfig]);

  useEffect(() => {
    if (!context.token) return;
    if (!explicitReturn && !context.session && !context.sessionChecked) return;
    const effectiveReturn = explicitReturn
      ?? (context.session?.permissions?.root_admin === true
        ? '/admin'
        : '/workspaces/default/');
    // Public pages are served as static artifacts; leave the dashboard router after login.
    const destination = new URL(effectiveReturn, window.location.origin);
    const publicPath = destination.pathname;
    if (publicPath === '/' || /^\/(?:docs|blog|compare)(?:\/|$)/.test(publicPath)) window.location.replace(effectiveReturn);
    else navigate(effectiveReturn, { replace: true });
  }, [context.token, context.session, context.sessionChecked, explicitReturn, navigate]);

  useEffect(() => () => request.current?.abort(), []);

  const signIn = useCallback(async (kind: 'password' | 'demo') => {
    if (inFlight.current || configurationFailed) return;
    if (!checking && !(kind === 'demo' ? demoLogin : memberLogin)) return;
    const controller = new AbortController();
    request.current = controller;
    inFlight.current = true;
    setInvalidField(null);
    setCredentialMismatch(false);
    setLocalError('');
    setPendingApprovalNotice(false);
    setSubmitting(true);
    try {
      if (checking) {
        const config = await loadAuthConfig({ signal: controller.signal });
        if (controller.signal.aborted) return;
        const redirected = applyAuthConfig(config);
        setChecking(false);
        if (redirected) return;
        const allowed = kind === 'demo' ? config.demo_login === true : config.password_login === true;
        if (!allowed) return;
      }
      const response = await fetch(kind === 'demo' ? '/api/v1/auth/browser/demo' : '/api/v1/auth/browser/login', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(kind === 'demo' ? {} : { email: username, password }),
        cache: 'no-store',
        signal: controller.signal,
      });
      if (controller.signal.aborted) return;
      if (!response.ok) {
        const payload = await response.json().catch(() => null);
        if (response.status === 403 && payload?.error?.type === 'registration_pending_approval') {
          setPendingApprovalNotice(true);
          return;
        }
        setCredentialMismatch(response.status === 401 && kind === 'password');
        setLocalError(response.status === 401
          ? kind === 'demo'
            ? t('Demo sign-in is unavailable. Try again later.', '演示登录暂不可用，请稍后再试。')
            : t('That email or password did not match.', '邮箱或密码不匹配。')
          : response.status === 429
            ? t('Too many sign-in attempts. Try again in a minute.', '登录尝试次数过多，请一分钟后再试。')
            : t('Sign-in failed. Try again.', '登录失败，请重试。'));
        return;
      }
      // The original durable session is held only in the HttpOnly cookie.
      // Browser state stores the disposable sentinel, never the supplied credential.
      setPassword('');
      await context.connectWithToken('niu-browser-member-session');
    } catch {
      if (!controller.signal.aborted) setLocalError(t('Could not reach the sign-in service. Try again.', '无法连接登录服务，请重试。'));
    } finally {
      if (request.current === controller) {
        inFlight.current = false;
        if (!controller.signal.aborted) setSubmitting(false);
      }
    }
  }, [applyAuthConfig, checking, configurationFailed, demoLogin, memberLogin, username, password, context.connectWithToken, t]);

  useEffect(() => {
    if (!directDemo || !context.sessionChecked || checking || configurationFailed || context.token || demoAttempted.current) return;
    demoAttempted.current = true;
    if (demoLogin) void signIn('demo');
    else setLocalError(t('Demo sign-in is not available on this installation.', '当前实例未开启演示登录。'));
  }, [directDemo, context.sessionChecked, checking, configurationFailed, context.token, demoLogin, signIn, t]);

  function clearCredentialFeedback(field: 'local-username' | 'local-password') {
    setPendingApprovalNotice(false);
    if (invalidField === field || credentialMismatch) {
      setInvalidField(null);
      setCredentialMismatch(false);
      setLocalError('');
    }
  }

  function rejectField(field: 'local-username' | 'local-password', message: string) {
    setInvalidField(field);
    setCredentialMismatch(false);
    setLocalError(message);
    document.getElementById(field)?.focus();
  }

  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setPendingApprovalNotice(false);
    const email = username.trim();
    if (!email) { rejectField('local-username', t('Enter your email address.', '请输入邮箱地址。')); return; }
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) { rejectField('local-username', t('Enter a valid email address.', '请输入有效的邮箱地址。')); return; }
    if (!password) { rejectField('local-password', t('Enter your password.', '请输入密码。')); return; }
    void signIn('password');
  };

  const registerHref = authJourneyHref('/register', returnTo);
  const recoveryHref = authJourneyHref('/reset-password', returnTo, username);
  const oauthStartHref = (provider: OAuthProvider) =>
    `/api/v1/auth/oauth/${provider}/start?return_to=${encodeURIComponent(returnTo)}`;
  const oauthErrorMessage =
    oauthError === ''
      ? ''
      : oauthError === 'access_denied'
        ? t('Sign-in was canceled at the provider.', '您已在第三方登录页取消授权。')
        : oauthError === 'registration_closed'
          ? t(
              'No existing account matches this email, and open self-registration is not enabled on this deployment.',
              '未找到与该邮箱匹配的账号，且此部署未开放自助注册。',
            )
          : oauthError === 'email_unverified'
            ? t(
                'Your provider account must have a verified email address to sign in.',
                '第三方账号必须包含已验证的邮箱地址才能登录。',
              )
            : oauthError === 'account_disabled'
              ? t('This account has been disabled. Contact your administrator.', '该账号已停用，请联系管理员。')
              : oauthError === 'invalid_state' || oauthError === 'expired_state'
                ? t('Your sign-in session expired. Please try again.', '本次登录状态已过期，请重试。')
                : t('Could not complete third-party sign-in. Please try again.', '无法完成第三方登录，请重试。');

  return <main className="dashboard-login">
    <header className="dashboard-login-topbar">
      <Link className="dashboard-login-brand" to="/" aria-label={uiF("{0} home", [branding.display_name])}>
        {branding.display_name === 'Niu' && !branding.logo_data_url ? <NiuBrand locale={locale} /> : <><img src={logo} alt="" /><span>{branding.display_name === 'Niu' ? t('Niu', 'Niu') : branding.display_name}</span></>}
      </Link>
      <nav aria-label={uiT("Public resources")} className="dashboard-login-nav">
        {hasPublicModels && <Button asChild variant="ghost" size="sm"><Link to="/models">{t('Models', '模型')}</Link></Button>}
        <Button asChild variant="ghost" size="sm"><Link to="/pricing">{t('Pricing', '定价')}</Link></Button>
        <Button asChild variant="ghost" size="sm"><a href="/docs/">{t('Docs', '文档')}</a></Button>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button type="button" variant="ghost" size="sm" aria-label={uiT("Language")}>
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
      <section className="dashboard-login-card" aria-label={uiT("Sign in")}>
        <div className="dashboard-login-header">
          <h1>{t('Sign in', '登录')}</h1>
          <p className="dashboard-login-intro">{t('Sign in to connect your agent and manage your workspaces.', '登录后即可连接 Agent 并管理工作空间。')}</p>
        </div>
        {oauthErrorMessage && (
          <p className="dashboard-login-error" role="alert">
            {oauthErrorMessage}
          </p>
        )}
        {!signInNotConfigured && !configurationFailed && oauthProviders.length > 0 && (
          <div className="dashboard-login-oauth">
            <div className="grid gap-2">
              {oauthProviders.includes('github') && (
                <Button asChild variant="outline" className="w-full justify-center gap-2">
                  <a href={oauthStartHref('github')}>
                    <IconBrandGithub size={16} aria-hidden="true" />
                    <span>{t('Continue with GitHub', '使用 GitHub 继续')}</span>
                  </a>
                </Button>
              )}
              {oauthProviders.includes('google') && (
                <Button asChild variant="outline" className="w-full justify-center gap-2">
                  <a href={oauthStartHref('google')}>
                    <IconBrandGoogle size={16} aria-hidden="true" />
                    <span>{t('Continue with Google', '使用 Google 继续')}</span>
                  </a>
                </Button>
              )}
            </div>
            <div className="flex items-center gap-3 text-xs text-muted-foreground">
              <span className="h-px flex-1 bg-border" aria-hidden="true" />
              <span className="shrink-0">{t('or continue with email', '或使用邮箱登录')}</span>
              <span className="h-px flex-1 bg-border" aria-hidden="true" />
            </div>
          </div>
        )}
        <form className="dashboard-login-form" onSubmit={submit} noValidate>
          {registrationIntent && !checking && !registrationOpen && (
            <p className="dashboard-login-status" role="status">
              {t('Self-registration is not enabled on this deployment. Ask your organization owner for an invitation link or contact your installation administrator for an account, then sign in below.', '此部署未开放自助注册。请向组织所有者索取邀请链接，或联系实例管理员开通账号后再登录。')}
            </p>
          )}
          {pendingApprovalNotice && (
            <p className="dashboard-login-status" role="status">
              {t('Your Limited Preview registration is awaiting administrator approval. Sign in again once an administrator approves your account.', '您的有限预览注册申请正在等待管理员审批。管理员批准后即可使用此邮箱和密码登录。')}
            </p>
          )}
          {returnTo.startsWith('/connect') && (
            <p className="dashboard-login-status" role="status">
              {t('Sign in to review and authorize your coding agent connection.', '请先登录以审核并授权您的 Coding Agent 连接。')}
            </p>
          )}
          {returnTo.startsWith('/invite/') && (
            <p className="dashboard-login-status" role="status">
              {t('Sign in with the email this invitation was issued to. You will review the organization, workspace scope and role before accepting.', '请使用收到邀请的邮箱登录。接受前您将查看组织、工作空间范围与角色。')}
            </p>
          )}
          {(returnTo === '/models' || returnTo.startsWith('/models?') || returnTo.startsWith('/models/') || /^\/workspaces\/[^/]+\/models([/?#]|$)/.test(returnTo)) && (
            <p className="dashboard-login-status" role="status">
              {t('Model availability and pricing depend on your workspace. Sign in to browse your workspace model catalog.', '可用模型与价格取决于所属工作空间，请登录后查看对应工作空间的模型目录。')}
            </p>
          )}
          {(location.state as {passwordChanged?: boolean} | null)?.passwordChanged === true && (
            <p className="dashboard-login-status" role="status">{t('Password changed. Sign in again.', '密码已修改，请重新登录。')}</p>
          )}
          {!signInNotConfigured && (
            <>
              <div className="dashboard-login-field">
                <Label htmlFor="local-username">{t('Email', '邮箱')}</Label>
                <Input
                  key="email"
                  id="local-username"
                  type="email"
                  placeholder="name@company.com"
                  autoComplete="username"
                  disabled={submitting}
                  autoFocus
                  onChange={event => { setUsername(event.target.value); clearCredentialFeedback('local-username'); }}
                  value={username}
                  required
                  aria-invalid={invalidField === 'local-username' || undefined}
                  aria-describedby={invalidField === 'local-username' ? 'login-field-error' : undefined}
                />
                {invalidField === 'local-username' && <p id="login-field-error" className="dashboard-login-error" role="alert">{localError}</p>}
              </div>
              <div className="dashboard-login-field">
                <div className="flex items-baseline justify-between gap-3">
                  <Label htmlFor="local-password">{t('Password', '密码')}</Label>
                  <Link
                    className="text-sm text-muted-foreground underline underline-offset-2 hover:text-foreground"
                    to={recoveryHref}
                    tabIndex={submitting ? -1 : undefined}
                  >
                    {t('Forgot password?', '忘记密码？')}
                  </Link>
                </div>
                <Input
                  id="local-password"
                  placeholder={t('Enter your password', '输入密码')}
                  autoComplete="current-password"
                  disabled={submitting}
                  onChange={event => { setPassword(event.target.value); clearCredentialFeedback('local-password'); }}
                  type="password"
                  value={password}
                  required
                  aria-invalid={invalidField === 'local-password' || undefined}
                  aria-describedby={invalidField === 'local-password' ? 'login-field-error' : undefined}
                />
                {invalidField === 'local-password' && <p id="login-field-error" className="dashboard-login-error" role="alert">{localError}</p>}
              </div>
            </>
          )}
          {!invalidField && (localError || context.error) && (
            <div id="login-error" className="space-y-1.5" role="alert">
              <p className="dashboard-login-error">{t(localError || context.error)}</p>
            </div>
          )}
          {configurationFailed && (
            <div className="dashboard-login-unavailable">
              <p className="dashboard-login-error" role="alert">{signInNotConfigured ? t('Account sign-in is not configured. Contact your installation administrator.', '此实例尚未配置账户登录，请联系实例管理员。') : t('Sign-in is temporarily unavailable.', '登录服务暂不可用。')}</p>
              {signInNotConfigured && <p className="dashboard-login-hint">{t('Installation administrators can sign in with their administrator token.', '实例管理员可使用管理员令牌登录。')} <Link className="underline underline-offset-2" to="/setup">{t('Open installation administration', '打开实例管理')}</Link></p>}
              <Button
                type="button"
                variant="outline"
                disabled={checking}
                onClick={() => {
                  setChecking(true);
                  setConfigurationFailed(false);
                  setSignInNotConfigured(false);
                  setLocalError('');
                  setConfigurationAttempt(value => value + 1);
                }}
              >
                {t('Try again', '重试')}
              </Button>
            </div>
          )}
          <PolicyLinks />
          {!signInNotConfigured && <Button
            type="submit"
            className="dashboard-login-submit"
            disabled={submitting || configurationFailed || (!checking && !memberLogin)}
          >
            {submitting ? t('Signing in…', '正在登录…') : t('Sign in', '登录')}
          </Button>}
        </form>
        {!configurationFailed && !signInNotConfigured && !registrationOpen && (
          <p className="dashboard-login-hint dashboard-login-access-help">
            {t('Need an account? Ask your organization owner for an invitation or contact your installation administrator.', '需要账号或邀请？请联系组织所有者获取邀请，或联系平台管理员。')}
          </p>
        )}
        {(demoLogin || registrationOpen) && (
          <div className="dashboard-login-secondary">
            {registrationOpen && (
              <Button
                asChild
                variant="outline"
                size="sm"
                className="dashboard-login-switch"
              >
                <Link to={registerHref}>
                  <IconUserPlus size={15} aria-hidden="true" />
                  <span>
                    {registrationMode === 'open'
                      ? t('Create account', '创建账号')
                      : t('Limited Preview · Request account', '有限预览 · 申请注册账号')}
                  </span>
                </Link>
              </Button>
            )}
            {demoLogin && (
              <div className="dashboard-login-demo">
                <Button
                  type="button"
                  variant="outline"
                  className="dashboard-login-demo-button"
                  disabled={submitting || checking}
                  onClick={() => void signIn('demo')}
                >
                  <IconSparkles size={15} aria-hidden="true" />
                  <span>{t('Try the demo', '体验演示环境')}</span>
                </Button>
                <p className="dashboard-login-demo-caption">{t('Explore Niu in a shared demo workspace.', '在共享演示工作空间中探索 Niu。')}</p>
              </div>
            )}
          </div>
        )}
      </section>
    </div>
  </main>;
}
