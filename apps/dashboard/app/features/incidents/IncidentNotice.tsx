import { useEffect, useRef, useState } from 'react';
import { Link, useLocation } from 'react-router';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { fetchQuery, peekQuery } from '@/lib/query-cache';
import { readLocale, useLocale } from '@/shell/ui-locale';
import { loadIncidents } from './api';

type CachedIncidentState = {
  active: boolean;
  activeModels: number;
  checkedAtMs: number;
};

export default function IncidentNotice({ token }: { token: string }) {
  const path = useLocation().pathname.replace(/\/+$/, '') || '/';
  // A model's connection state is shown per key on its own provider page.
  if (/^\/admin\/(providers|suppliers)\/[^/]+$/.test(path)) return null;
  const connectionSections = ['providers', 'suppliers', 'routing', 'pools', 'model-pools', 'route-pools'];
  // Admin Overview renders the single unified live monitoring & incident block directly.
  const visible = path === '/' ||
    connectionSections.some(section => path === `/admin/${section}` || path.startsWith(`/admin/${section}/`));
  return visible ? <ConnectionNotice token={token} /> : null;
}

function ConnectionNotice({ token }: { token: string }) {
  const { t, format } = useLocale();
  const cacheKey = '/api/v1/admin/incidents?status=active';
  const cached = peekQuery<CachedIncidentState>(token, cacheKey);
  const [active, setActive] = useState(() => cached?.active ?? false);
  const [activeModels, setActiveModels] = useState(() => cached?.activeModels ?? 0);
  const [lastCheckedAt, setLastCheckedAt] = useState<number | null>(() => cached?.checkedAtMs ?? null);
  const [error, setError] = useState(false);
  const [checked, setChecked] = useState(() => cached !== undefined);
  const stateRef = useRef({ active, activeModels, lastCheckedAt });
  stateRef.current = { active, activeModels, lastCheckedAt };

  useEffect(() => {
    const controller = new AbortController();
    let pending = false;
    let retryTimer: number | undefined;
    let errored = false;

    function scheduleNext(delayMs: number) {
      window.clearTimeout(retryTimer);
      if (!controller.signal.aborted) {
        retryTimer = window.setTimeout(() => void refresh(), delayMs);
      }
    }

    async function refresh() {
      if (pending || controller.signal.aborted) return;
      pending = true;
      try {
        const snapshot = await fetchQuery<CachedIncidentState>(
          token,
          cacheKey,
          async signal => {
            const page = await loadIncidents(token, 'active', signal);
            // Count each affected model once regardless of duplicate connection rows.
            const uniqueModels = new Set(page.data.map(item => item.model)).size;
            return {
              active: page.data.length > 0,
              activeModels: uniqueModels,
              checkedAtMs: Date.now(),
            };
          },
          { freshMs: 0, awaitRevalidate: true, background: true, signal: controller.signal },
        );
        if (!controller.signal.aborted) {
          errored = false;
          setActive(snapshot.active);
          setActiveModels(snapshot.activeModels);
          setLastCheckedAt(snapshot.checkedAtMs);
          setError(false);
          window.dispatchEvent(
            new CustomEvent('niu:incidents-updated', { detail: { ...snapshot, error: false } }),
          );
          scheduleNext(30_000);
        }
      } catch {
        if (!controller.signal.aborted) {
          errored = true;
          setError(true);
          window.dispatchEvent(
            new CustomEvent('niu:incidents-updated', {
              detail: {
                active: stateRef.current.active,
                activeModels: stateRef.current.activeModels,
                checkedAtMs: stateRef.current.lastCheckedAt,
                error: true,
              },
            }),
          );
          // Retry automatically every 5s while monitoring is interrupted; also wake on online/focus/visible.
          scheduleNext(5_000);
        }
      } finally {
        if (!controller.signal.aborted) setChecked(true);
        pending = false;
      }
    }

    function handleWake() {
      if (document.visibilityState === 'hidden') return;
      if (errored || !pending) void refresh();
    }

    void refresh();
    window.addEventListener('online', handleWake);
    window.addEventListener('focus', handleWake);
    document.addEventListener('visibilitychange', handleWake);
    return () => {
      controller.abort();
      window.clearTimeout(retryTimer);
      window.removeEventListener('online', handleWake);
      window.removeEventListener('focus', handleWake);
      document.removeEventListener('visibilitychange', handleWake);
    };
  }, [token]);

  if (!checked) return <p role="status" className="sr-only">{t('Checking connection incidents…', '正在检查连接事故…')}</p>;
  if (!active && !error) return null;

  const lastCheckedLabel = lastCheckedAt
    ? new Intl.DateTimeFormat(readLocale(), { timeStyle: 'medium' }).format(new Date(lastCheckedAt))
    : null;

  return (
    <Alert variant={active ? 'destructive' : 'default'} className="mb-6" data-testid="incident-notice-alert">
      <AlertTitle>
        {active
          ? t('Upstream connections need attention', '上游连接需要处理')
          : t('Connection monitoring unavailable', '连接监控暂时不可用')}
      </AlertTitle>
      <AlertDescription className="flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-1">
          <p>
            {error
              ? t(
                  'Could not refresh incident evidence. Review the last known state before assuming recovery.',
                  '暂时无法读取运行异常记录，请在恢复确认前参考上次已核对状态。',
                )
              : activeModels > 0
                ? format(
                    '{0} affected model(s). Review affected models and the action needed to restore access.',
                    [activeModels],
                  )
                : t('Review affected models and the action needed to restore access.', '查看受影响的模型及恢复访问所需的操作。')}
          </p>
          {error && lastCheckedLabel && (
            <p className="text-xs text-muted-foreground">
              {format(
                'Showing last verified state from {0}. Niu will refresh automatically once connectivity returns.',
                [lastCheckedLabel],
              )}
            </p>
          )}
        </div>
        <Button asChild variant="outline" size="sm">
          <Link to="/admin/incidents">{t('View incidents', '查看事故')}</Link>
        </Button>
      </AlertDescription>
    </Alert>
  );
}
