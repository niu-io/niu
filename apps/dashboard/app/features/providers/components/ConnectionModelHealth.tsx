import { useCallback, useEffect, useState } from 'react';
import { IconHeartbeat, IconRefresh, IconTrash } from '@tabler/icons-react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { request } from '../api';

export type VendorModelHealthEntry = {
  vendor_id: string;
  model_alias: string;
  status: 'healthy' | 'refused' | 'not_found' | 'region_unavailable';
  http_status: number | null;
  consecutive_failures: number;
  last_checked_at: string;
  unhealthy_until: string | null;
  active_unhealthy: boolean;
};

type ProbeSummary = {
  probed: number;
  healthy: number;
  unhealthy: number;
};

function healthBadge(
  entry: VendorModelHealthEntry,
  uiT: (en: string, zh?: string) => string,
) {
  if (entry.active_unhealthy) {
    if (entry.status === 'region_unavailable') {
      return (
        <Badge variant="destructive" className="font-normal">
          {uiT('Region blocked (403)', '区域受限 (403)')}
        </Badge>
      );
    }
    if (entry.status === 'not_found') {
      return (
        <Badge variant="destructive" className="font-normal">
          {uiT('Not found (404)', '上游不存在 (404)')}
        </Badge>
      );
    }
    return (
      <Badge variant="destructive" className="font-normal">
        {uiT('Refused (403)', '上游拒绝 (403)')}
      </Badge>
    );
  }
  if (entry.status === 'healthy') {
    return (
      <Badge variant="secondary" className="font-normal">
        {uiT('Healthy', '可用')}
      </Badge>
    );
  }
  return (
    <Badge variant="outline" className="font-normal text-muted-foreground">
      {uiT('Expired backoff', '退避已过期')}
    </Badge>
  );
}

export default function ConnectionModelHealth({
  token,
  vendorId,
  onChanged,
}: {
  token: string;
  vendorId: string;
  onChanged?: () => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const endpoint = `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/health`;
  const [entries, setEntries] = useState<VendorModelHealthEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [probing, setProbing] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [summary, setSummary] = useState<ProbeSummary | null>(null);
  const [error, setError] = useState('');

  const loadHealth = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setError('');
      try {
        const { data } = await request<{ data: VendorModelHealthEntry[] }>(
          token,
          endpoint,
          'GET',
          undefined,
          signal,
        );
        if (!signal?.aborted) {
          setEntries(Array.isArray(data) ? data : []);
        }
      } catch (cause) {
        if (!signal?.aborted) {
          setError(cause instanceof Error ? cause.message : 'Could not load model health.');
        }
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [token, endpoint],
  );

  useEffect(() => {
    const controller = new AbortController();
    void loadHealth(controller.signal);
    return () => controller.abort();
  }, [loadHealth]);

  const activeUnhealthyCount = entries.filter(entry => entry.active_unhealthy).length;

  async function probeModels() {
    if (probing || clearing) return;
    setProbing(true);
    setError('');
    setSummary(null);
    try {
      const { data } = await request<{ data: ProbeSummary }>(token, endpoint, 'POST', {});
      setSummary(data);
      await loadHealth();
      onChanged?.();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not probe model health.');
    } finally {
      setProbing(false);
    }
  }

  async function clearHealth(alias?: string) {
    if (probing || clearing) return;
    setClearing(true);
    setError('');
    try {
      const target = alias ? `${endpoint}?alias=${encodeURIComponent(alias)}` : endpoint;
      await request<{ data: { cleared: number } }>(token, target, 'DELETE');
      setSummary(null);
      await loadHealth();
      onChanged?.();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not clear health flags.');
    } finally {
      setClearing(false);
    }
  }

  return (
    <div className="mt-3 rounded-xl bg-muted/55 p-3.5" data-testid="connection-model-health">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h3 className="flex items-center gap-1.5 text-sm font-medium">
            <IconHeartbeat size={15} aria-hidden="true" className="text-muted-foreground" />
            <span>{uiT('Per-model upstream health', '模型级上游健康状态')}</span>
          </h3>
          <p className="mt-1 text-sm text-muted-foreground">
            {loading
              ? uiT('Loading…')
              : activeUnhealthyCount > 0
                ? uiF('{0} model(s) currently excluded from customer discovery due to upstream 403/404.', [activeUnhealthyCount])
                : entries.length > 0
                  ? uiF('{0} model(s) checked · all currently healthy.', [entries.length])
                  : uiT('No per-model failures recorded. Probe enabled models to verify live upstream access.', '暂无单模型异常记录。可主动探测已启用模型的真实上游可用性。')}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={loading || probing || clearing}
            onClick={() => void probeModels()}
          >
            <IconRefresh size={14} className={probing ? 'animate-spin' : undefined} aria-hidden="true" />
            <span>{probing ? uiT('Probing…', '探测中…') : uiT('Probe models', '探测模型可用性')}</span>
          </Button>
          {entries.length > 0 && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={loading || probing || clearing}
              onClick={() => void clearHealth()}
            >
              <IconTrash size={14} aria-hidden="true" />
              <span>{clearing ? uiT('Clearing…', '清除中…') : uiT('Clear flags', '清除标记')}</span>
            </Button>
          )}
        </div>
      </div>

      {summary && (
        <p role="status" className="mt-2 text-xs text-muted-foreground">
          {uiF('Probed {0} model(s): {1} healthy, {2} unhealthy.', [summary.probed, summary.healthy, summary.unhealthy])}
        </p>
      )}
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {uiT(error)}
        </p>
      )}

      {!loading && entries.length > 0 && (
        <div className="mt-3 max-h-56 overflow-y-auto rounded-md border bg-background/70">
          <Table aria-label={uiT('Per-model health status', '单模型健康状态')}>
            <TableHeader>
              <TableRow>
                <TableHead>{uiT('Model')}</TableHead>
                <TableHead>{uiT('Status')}</TableHead>
                <TableHead className="text-right">{uiT('Checked', '检测时间')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {entries.map(entry => (
                <TableRow key={entry.model_alias}>
                  <TableCell className="max-w-52 whitespace-normal break-words font-mono text-xs">
                    {entry.model_alias}
                  </TableCell>
                  <TableCell className="whitespace-nowrap">
                    {healthBadge(entry, uiT)}
                  </TableCell>
                  <TableCell className="text-right text-xs text-muted-foreground tabular-nums whitespace-nowrap">
                    {Number.isFinite(Date.parse(entry.last_checked_at))
                      ? new Intl.DateTimeFormat(readUILocale(), {
                          dateStyle: 'short',
                          timeStyle: 'short',
                        }).format(new Date(entry.last_checked_at))
                      : '—'}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
    </div>
  );
}
