import { useEffect, useState } from 'react';
import { Link, useLocation } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { useLocale } from '@/shell/ui-locale';
import { loadIncidents, type EnrichedConnectionIncident } from './api';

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
  // AQ1 309 (.115): Never project another provider's incident onto a healthy provider's
  // Keys or Usage & Settlement page. Fault and recovery notices belong only on the
  // affected source or top-level connection overview routes.
  const isProviderUsagePage = Boolean(
    providerDetailSlug && /^\/admin\/(?:providers|suppliers)\/[^/]+\/usage$/.test(path),
  );
  if (isProviderUsagePage) {
    return null;
  }
  const connectionSections = ['providers', 'suppliers', 'routing', 'pools', 'model-pools', 'route-pools'];
  const visible = path === '/' || path === '/admin' ||
    connectionSections.some(section => path === `/admin/${section}` || path.startsWith(`/admin/${section}/`));
  return visible ? <ConnectionNotice token={token} providerSlug={providerDetailSlug} /> : null;
}

function ConnectionNotice({ token, providerSlug }: { token: string; providerSlug: string | null }) {
  const { t } = useLocale();
  const cacheKey = '/api/v1/admin/incidents?status=active:list';
  const cachedItems = peekQuery<EnrichedConnectionIncident[]>(token, cacheKey);
  const [items, setItems] = useState<EnrichedConnectionIncident[]>(() => cachedItems ?? []);
  const [error, setError] = useState(false);
  const [checked, setChecked] = useState(() => cachedItems !== undefined);
  useEffect(() => {
    const controller = new AbortController();
    let pending = false;
    async function refresh() {
      if (pending) return;
      pending = true;
      try {
        const nextItems = await fetchQuery<EnrichedConnectionIncident[]>(
          token,
          cacheKey,
          async signal => {
            const page = await loadIncidents(token, 'active', signal);
            return page.data;
          },
          { freshMs: 0, awaitRevalidate: true, background: true, signal: controller.signal },
        );
        if (!controller.signal.aborted) {
          setItems(nextItems);
          setError(false);
        }
      } catch {
        if (!controller.signal.aborted) setError(true);
      } finally {
        if (!controller.signal.aborted) setChecked(true);
        pending = false;
      }
    }
    void refresh();
    const timer = window.setInterval(() => void refresh(), 30_000);
    return () => { controller.abort(); window.clearInterval(timer); };
  }, [token]);
  const scopedItems = providerSlug
    ? items.filter(item => item.provider?.slug === providerSlug)
    : items;
  const active = scopedItems.length > 0;
  if (!checked) return <p role="status" className="sr-only">{t('Checking connection incidents…', '正在检查连接事故…')}</p>;
  if (!active && !error) return null;
  if (error && providerSlug) return null;
  return <Alert variant={active ? 'destructive' : 'default'} className="mb-6">
    <AlertTitle>{active ? t('Upstream connections need attention', '上游连接需要处理') : t('Connection monitoring unavailable', '无法读取连接监控')}</AlertTitle>
    <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
      <p>{error ? t('Could not refresh incident evidence. Review the last known state before assuming recovery.', '无法刷新事故证据，请检查已有记录后再判断是否恢复。') : t('Review affected models and the action needed to restore access.', '查看受影响的模型及恢复访问所需的操作。')}</p>
      <Button asChild variant="outline" size="sm"><Link to="/admin/incidents">{t('View incidents', '查看事故')}</Link></Button>
    </AlertDescription>
  </Alert>;
}
