import { Link, useLocation } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { useLocale } from '@/shell/ui-locale';
import { useActiveIncidents } from './useActiveIncidents';

function extractProviderDetailSlug(pathname: string): string | null {
  const match = /^\/admin\/(?:providers|suppliers)\/([^/]+)/.exec(pathname);
  if (!match) return null;
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return match[1];
  }
}

export default function IncidentNotice({ token }: { token: string }) {
  const path = useLocation().pathname.replace(/\/+$/, '') || '/';
  const providerDetailSlug = extractProviderDetailSlug(path);
  // BT1 (.160, 442): Admin Overview (`/admin`) owns its own single unified incident
  // status line so `/admin` never displays conflicting status banners.
  if (path === '/admin' || path === '/') {
    return null;
  }
  // AQ1 309 (.115) + BX1 (.165, 452): Provider detail pages (`/admin/providers/:slug`
  // and `/admin/providers/:slug/usage`) own their own single provider-scoped outcome
  // card (or hide unrelated incidents on healthy usage views) so a provider page never
  // shows conflicting global alert + recovery cards simultaneously.
  if (providerDetailSlug) {
    return null;
  }
  const connectionSections = ['providers', 'suppliers', 'routing', 'pools', 'model-pools', 'route-pools'];
  const visible = connectionSections.some(
    section => path === `/admin/${section}` || path.startsWith(`/admin/${section}/`),
  );
  return visible ? <ConnectionNotice token={token} /> : null;
}

function ConnectionNotice({ token }: { token: string }) {
  const { t } = useLocale();
  const { items, checked, error, retrying } = useActiveIncidents(token, true);

  const active = items.length > 0;
  if (!checked) {
    return (
      <p role="status" className="sr-only">
        {t('Checking connection incidents…', '正在检查连接事故…')}
      </p>
    );
  }
  if (!active && !error) return null;

  // BX1 (452): Automatic takeover + automatic re-check does not call for manual intervention.
  const allAutoHandled =
    active &&
    items.every(item => {
      const hasBackup =
        (item.operation_impact?.switched_succeeded ?? 0) > 0 ||
        (item.active_healthy_siblings?.length ?? 0) > 0;
      const rechecking =
        item.revalidation?.state === 'scheduled' || item.revalidation?.state === 'checking';
      return hasBackup && rechecking;
    });

  return (
    <Alert variant={active && !allAutoHandled ? 'destructive' : 'default'} className="mb-6">
      <AlertTitle>
        {active
          ? allAutoHandled
            ? t('Another source took over', '其他来源已接手')
            : t('Upstream connections need attention', '上游连接需要处理')
          : retrying
            ? t('Incident log not updated yet, retrying.', '运行记录暂未更新，正在重试。')
            : t('Incident log temporarily unavailable.', '运行记录暂未更新。')}
      </AlertTitle>
      <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
        <p>
          {active
            ? allAutoHandled
              ? t(
                  'Traffic is handled by an available equivalent source while the affected key re-checks automatically.',
                  '请求已由其他可用来源承接，系统正在自动复查异常密钥。',
                )
              : t(
                  'Review affected models and the action needed to restore access.',
                  '查看受影响的模型及恢复访问所需的操作。',
                )
            : retrying
              ? t(
                  'Existing verified status remains intact while retrying automatically.',
                  '已有核实状态保持不变，系统正在后台自动重试。',
                )
              : t(
                  'Existing verified status remains intact. Open Incidents or refresh to check again.',
                  '已有核实状态保持不变，可刷新页面或前往运行记录查看。',
                )}
        </p>
        {active && (
          <Button asChild variant="outline" size="sm">
            <Link to="/admin/incidents">
              {allAutoHandled ? t('View record', '查看记录') : t('View incidents', '查看事故')}
            </Link>
          </Button>
        )}
      </AlertDescription>
    </Alert>
  );
}
