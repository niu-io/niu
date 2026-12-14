import { useEffect, useState } from 'react';
import { Link, useLocation } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { request } from '@/lib/api-client';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { catalogTitle } from '@/lib/providers';
import { useLocale } from '@/shell/ui-locale';

type WorkspaceNotifications = {
  state: 'none' | 'not_configured' | 'authority_inactive' | 'queued' | 'sending' | 'delivered' | 'failed';
  incidents: number; subscribers: number; authorized: number;
  delivered: number; failed: number; cancelled: number; queued: number; sending: number;
  not_configured: number; authority_inactive: number;
};
type WorkspaceIncidentItem = {
  model: string;
  owner_funded: boolean;
  incomplete_operations?: number;
  incident_reference?: string;
  incident_references?: string[];
  last_observed_at?: string;
  latest_success_after_at?: string | null;
};
type WorkspaceIncidents = { data: WorkspaceIncidentItem[]; more: boolean; notifications: WorkspaceNotifications };

export default function WorkspaceIncidentNotice({ token, workspaceId, workspaceSlug }: { token: string; workspaceId: string; workspaceSlug: string }) {
  const { t, format, locale } = useLocale();
  const location = useLocation();
  const endpoint = `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/incidents`;
  const cached = peekQuery<WorkspaceIncidents>(token, endpoint);
  const [models, setModels] = useState<WorkspaceIncidentItem[]>(() => cached?.data ?? []);
  const [expanded, setExpanded] = useState(false);
  const [pages, setPages] = useState(1);
  const [fetching, setFetching] = useState(false);
  const [more, setMore] = useState(() => cached?.more ?? false);
  const [error, setError] = useState(false);
  const [checked, setChecked] = useState(() => cached !== undefined);
  useEffect(() => {
    const controller = new AbortController();
    let pending = false;
    async function refresh(interactive = false) {
      if (pending) return;
      pending = true;
      if (interactive) setFetching(true);
      try {
        const result = await fetchQuery<WorkspaceIncidents>(
          token,
          endpoint,
          async signal => {
            const parsed = await request<WorkspaceIncidents>(token, endpoint, 'GET', undefined, signal);
            const note = parsed.notifications;
            if (!Array.isArray(parsed.data) || parsed.data.some(item => typeof item?.model !== 'string' || !item.model.trim() || typeof item.owner_funded !== 'boolean') || typeof parsed.more !== 'boolean'
              || !note || !['none', 'not_configured', 'authority_inactive', 'queued', 'sending', 'delivered', 'failed'].includes(note.state)
              || !['incidents', 'subscribers', 'authorized', 'delivered', 'failed', 'cancelled', 'queued', 'sending', 'not_configured', 'authority_inactive'].every(key => typeof (note as unknown as Record<string, unknown>)[key] === 'number')) throw new Error('Invalid incident response');
            return parsed;
          },
          { freshMs: 0, awaitRevalidate: true, background: true, signal: controller.signal },
        );
        let page = result;
        const allModels = [...page.data];
        for (let n = 1; n < pages && page.more; n++) {
          const last = page.data.at(-1);
          if (!last) throw new Error('Invalid incident cursor');
          const query = new URLSearchParams({ after_model: last.model, after_owner_funded: String(last.owner_funded) });
          page = await request<WorkspaceIncidents>(token, `${endpoint}?${query}`, 'GET', undefined, controller.signal);
          if (page.data.some(item => item.model === last.model && item.owner_funded === last.owner_funded)) throw new Error('Incident cursor did not advance');
          allModels.push(...page.data);
        }
        if (!controller.signal.aborted) {
          setModels(allModels); setMore(page.more); setError(false);
        }
      } catch { if (!controller.signal.aborted) setError(true); }
      finally { if (!controller.signal.aborted) { setChecked(true); setFetching(false); } pending = false; }
    }
    void refresh(true);
    const timer = window.setInterval(() => void refresh(), 30_000);
    return () => { controller.abort(); window.clearInterval(timer); };
  }, [token, endpoint, pages]);
  if (!checked) return <p role="status" className="sr-only">{t('Checking model incidents…', '正在检查模型事故…')}</p>;
  const path = location.pathname.replace(/\/+$/, '') || '/';
  const searchParams = new URLSearchParams(location.search);
  // AI1 266–268 / AA1 .87: Never render a global incident banner over an already-scoped
  // affected-requests view (?incident= or ?outcome=incomplete), which would create self-links
  // or contradict historical event counts on the same screen.
  if (searchParams.has('incident') || searchParams.get('outcome') === 'incomplete') return null;
  const isTrafficSurface = path === '/' || path === `/workspaces/${encodeURIComponent(workspaceSlug)}` || path.endsWith('/executions');
  if (!isTrafficSurface) return null;
  if (!models.length && !error) return null;

  const totalIncomplete = models.reduce((sum, item) => sum + (item.incomplete_operations ?? 0), 0);
  // AI1 .99: Collect the EXACT union of incident references across all summarized rows so the
  // displayed incomplete count always matches the filtered set opened by "View records" 1-to-1.
  const allIncidentRefs = Array.from(
    new Set(
      models.flatMap(item =>
        item.incident_references?.length
          ? item.incident_references
          : item.incident_reference
            ? item.incident_reference.split(',').map(s => s.trim()).filter(Boolean)
            : [],
      ),
    ),
  );
  const affectedHref = allIncidentRefs.length > 0 && allIncidentRefs.length <= 20
    ? `/workspaces/${encodeURIComponent(workspaceSlug)}/executions?incident=${encodeURIComponent(allIncidentRefs.join(','))}`
    : `/workspaces/${encodeURIComponent(workspaceSlug)}/executions?outcome=incomplete`;
  const latestRecovery = models
    .map(item => item.latest_success_after_at)
    .filter((ts): ts is string => Boolean(ts))
    .sort()
    .at(-1);
  const recoveryClock = latestRecovery
    ? new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(new Date(latestRecovery))
    : null;
  const visible = expanded ? models : models.slice(0, 3);

  return <Alert variant="default" className="mb-6">
    <AlertTitle>
      {models.length
        ? totalIncomplete > 0
          ? totalIncomplete === 1
            ? t('1 request did not complete · not charged', '1 次请求未完成，未扣款')
            : format('{0} requests did not complete · none charged', [totalIncomplete])
          : t('Some requests did not complete · not charged', '部分请求未完成，未扣款')
        : t('Model status unavailable', '暂时无法读取模型状态')}
    </AlertTitle>
    <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
      <div className="min-w-0 space-y-1">
        {models.length > 0 && (
          <p className="break-words text-sm text-muted-foreground">
            {visible.map((item, index) => {
              const itemRefs = item.incident_references?.length
                ? item.incident_references
                : item.incident_reference
                  ? item.incident_reference.split(',').map(s => s.trim()).filter(Boolean)
                  : [];
              const itemHref = itemRefs.length > 0 && itemRefs.length <= 20
                ? `/workspaces/${encodeURIComponent(workspaceSlug)}/executions?incident=${encodeURIComponent(itemRefs.join(','))}`
                : `/workspaces/${encodeURIComponent(workspaceSlug)}/executions?modelAlias=${encodeURIComponent(item.model)}&outcome=incomplete`;
              return (
                <span key={`${item.model}:${item.owner_funded}`}>
                  {index > 0 && ', '}
                  <Link className="underline text-foreground" title={item.model} to={itemHref}>
                    {expanded ? item.model : catalogTitle(item.model)}
                  </Link>
                </span>
              );
            })}
            {visible.length < models.length && '…'}
            {recoveryClock ? ` · ${format('New requests succeeded after {0}.', [recoveryClock])}` : ''}
          </p>
        )}
        {(more || models.length > 3) && (
          <Button
            type="button"
            variant="link"
            className="h-auto p-0"
            aria-expanded={expanded}
            onClick={() => {
              setExpanded(value => !value);
              if (expanded) setPages(1);
            }}
          >
            {expanded ? t('Show less') : t('Show affected models', '查看受影响模型')}
          </Button>
        )}
        {expanded && more && (
          <Button size="sm" variant="outline" disabled={fetching} onClick={() => setPages(current => current + 1)}>
            {t('Load more')}
          </Button>
        )}
        {error && <p className="text-sm text-muted-foreground">{t('Could not refresh status. Try again shortly.', '暂时无法刷新状态，请稍后重试。')}</p>}
      </div>
      <Button asChild variant="outline" size="sm">
        <Link to={affectedHref}>{t('View records', '查看记录')}</Link>
      </Button>
    </AlertDescription>
  </Alert>;
}
