import { AlertTriangle, CreditCard, Settings2 } from 'lucide-react';
import { Link } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { canManagePlatform, useDashboardContext } from '@/shell/dashboard-context';
import { usePaymentReadiness } from '@/shell/payment-readiness';
import { useLocale } from '@/shell/ui-locale';

type WorkspaceFundingBannerProps = {
  organizationId?: string | null;
  /** Override billing destination (e.g. selected workspace's billing page on /connect). */
  billingHref?: string;
  /** Open recovery links in a new tab (used on standalone flows like /connect so form progress is preserved). */
  openInNewTab?: boolean;
  className?: string;
};

/**
 * Surfaces an unmistakable account-funding or currency blocker whenever a Resale
 * organization lacks online checkout and has no balance/grant/credit arrangement.
 * Non-spending setup stays usable; live model calls remain gated until funded.
 */
export function WorkspaceFundingBanner({
  organizationId,
  billingHref,
  openInNewTab = false,
  className,
}: WorkspaceFundingBannerProps) {
  const context = useDashboardContext();
  const { t } = useLocale();
  const resolvedOrgId = organizationId ?? context?.workspace?.organization_id ?? null;
  const resolvedBillingHref = billingHref || '/settings/billing';
  const isPlatformAdmin = canManagePlatform(context?.session);
  const authorityKey = context?.session
    ? `${context.session.kind}:${isPlatformAdmin ? 'p' : 'c'}:${context.session.profile?.email ?? ''}`
    : '';
  const readiness = usePaymentReadiness(context?.token ?? '', resolvedOrgId, authorityKey);

  if (readiness.status !== 'blocked') return null;

  const isCurrencyMissing = readiness.reason === 'currency_required';
  const targetProps = openInNewTab
    ? { target: '_blank' as const, rel: 'noopener noreferrer' }
    : {};

  return (
    <Alert variant="destructive" className={className} data-testid="workspace-funding-banner">
      <AlertTriangle className="size-4" aria-hidden="true" />
      <AlertTitle>
        {isCurrencyMissing
          ? t('Platform currency is not configured yet', '平台计费币种尚未配置')
          : t('Model calls are paused until this account has funding', '当前账户尚未入账或授信，暂无法调用模型')}
      </AlertTitle>
      <AlertDescription className="space-y-3">
        <p>
          {isCurrencyMissing
            ? t(
                'You can still create API keys and configure this workspace, but model requests cannot run until a platform administrator sets the platform currency.',
                '您仍可创建 API 密钥和配置工作空间，但在平台管理员设置计费币种之前，模型调用请求会被拒绝。',
              )
            : isPlatformAdmin
              ? t(
                  'Online checkout is not enabled and this customer account has no balance, grant, or credit limit yet. Workspace setup works, while model calls will return 402 until funding is arranged or online payments are configured.',
                  '当前未启用在线充值，且此客户账户尚无余额、赠金或信用额度。工作空间配置仍可进行，但在为该客户入账/授信或配置在线支付前，模型调用会返回 402。',
                )
              : <>
                  {t(
                    'You can still create API keys and configure this workspace, but live model calls require funds or credit first. Check ',
                    '您仍可创建 API 密钥、查看费率并配置工作空间，但发起真实模型调用前需先完成入账或授信。请前往 ',
                  )}
                  <Link
                    to={resolvedBillingHref}
                    {...targetProps}
                    className="font-semibold underline decoration-current/80 underline-offset-4 hover:opacity-85"
                  >
                    {billingHref ? t('Workspace billing', '工作空间账单') : t('Credits', '账户额度')}
                  </Link>
                  {t(
                    ' for available top-up methods, or ask your service administrator to credit or grant balance to this organization.',
                    ' 查看可用充值方式；若未开通在线充值，请联系平台管理员为当前组织入账、发放赠金或设置信用额度。',
                  )}
                </>}
        </p>
        <div className="flex flex-wrap gap-2">
          {!isCurrencyMissing && (
            <Button asChild size="sm" variant="outline" className="bg-background/90 text-foreground hover:bg-background">
              <Link to={resolvedBillingHref} {...targetProps}>
                <CreditCard className="size-3.5" aria-hidden="true" />
                {t('Open Billing', billingHref ? '打开工作空间账单' : '打开账户额度')}
              </Link>
            </Button>
          )}
          {isPlatformAdmin && resolvedOrgId && !isCurrencyMissing && (
            <Button asChild size="sm" variant="default">
              <Link to={`/admin/customers/${resolvedOrgId}`} {...targetProps}>
                {t('Arrange customer funding', '去为该客户入账 / 授信')}
              </Link>
            </Button>
          )}
          {isPlatformAdmin && (
            <Button asChild size="sm" variant="outline" className="bg-background/90 text-foreground hover:bg-background">
              <Link to="/admin/settings?tab=payments" {...targetProps}>
                <Settings2 className="size-3.5" aria-hidden="true" />
                {isCurrencyMissing
                  ? t('Configure platform currency', '配置平台币种')
                  : t('Payment settings', '配置在线支付')}
              </Link>
            </Button>
          )}
        </div>
      </AlertDescription>
    </Alert>
  );
}
