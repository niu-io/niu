import { useCallback, useEffect, useState } from 'react';
import {
  IconCheck,
  IconChevronDown,
  IconPlus,
  IconRefresh,
  IconShieldCheck,
  IconTrash,
} from '@tabler/icons-react';
import PageHeader from '@/components/PageHeader';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useDashboardContext } from '@/shell/dashboard-context';
import { useLocale as useUILocale } from '@/shell/ui-locale';

type BasicMode = 'observe' | 'redact' | 'redact_restore' | 'block';
type FilterMode = 'shadow' | 'filter';
type FailureMode = 'fail_open' | 'fail_closed';
type ProviderKind = 'openguardrails' | 'http_evaluate';

type ExternalFilterRow = {
  id: string;
  display_name: string;
  provider_kind: ProviderKind;
  endpoint: string;
  api_key_env: string | null;
  default_mode: FilterMode;
  failure_mode: FailureMode;
  enabled: boolean;
  timeout_ms: number;
  max_concurrency: number;
  max_request_bytes: number;
  max_response_bytes: number;
  configuration_fingerprint: string;
  circuit_status?: {
    state?: string;
    requests?: number;
    errors?: number;
    circuit_open_skips?: number;
  } | null;
};

type FiltersPayload = {
  basic_default_mode: BasicMode;
  metrics: {
    observed_events: number;
    shadow_dropped: number;
    filter_denials: number;
    filter_redactions: number;
    active_sidecars: number;
  };
  filters: ExternalFilterRow[];
};

const BASIC_MODE_LABELS: Record<BasicMode, { en: string; zh: string }> = {
  observe: { en: 'Observe only (default)', zh: '仅观测（默认）' },
  redact: { en: 'Redact secrets', zh: '脱敏密钥' },
  redact_restore: { en: 'Redact + restore stream', zh: '脱敏并流式回填' },
  block: { en: 'Block on secret leak', zh: '拦截密钥泄露' },
};

const DEFAULT_FORM = {
  id: 'openguardrails',
  display_name: 'OpenGuardrails',
  provider_kind: 'openguardrails' as ProviderKind,
  endpoint: 'http://127.0.0.1:8080/api/guardrails/evaluate',
  api_key_env: 'NIU_OGR_API_KEY',
  default_mode: 'shadow' as FilterMode,
  failure_mode: 'fail_open' as FailureMode,
  enabled: true,
  timeout_ms: 250,
  max_concurrency: 16,
  max_request_bytes: 262144,
  max_response_bytes: 262144,
};

export default function AdminFiltersPage() {
  const { token } = useDashboardContext();
  const { t } = useUILocale();

  const [data, setData] = useState<FiltersPayload | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [form, setForm] = useState(DEFAULT_FORM);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const resp = await fetch('/api/v1/admin/filters', {
        headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      });
      if (!resp.ok) {
        throw new Error(t('Could not load filter settings.', '无法加载过滤器设置。'));
      }
      const json = (await resp.json()) as { data?: FiltersPayload };
      setData(json.data ?? null);
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Could not load filter settings.', '无法加载过滤器设置。'));
    } finally {
      setLoading(false);
    }
  }, [token, t]);

  useEffect(() => {
    void load();
  }, [load]);

  const updateBasicMode = async (mode: BasicMode) => {
    setSaving(true);
    setError(null);
    try {
      const resp = await fetch('/api/v1/admin/filters/basic', {
        method: 'PUT',
        headers: {
          'content-type': 'application/json',
          ...(token ? { Authorization: `Bearer ${token}` } : {}),
        },
        body: JSON.stringify({ mode }),
      });
      if (!resp.ok) {
        throw new Error(t('Could not update built-in guardrails mode.', '无法更新内置护栏模式。'));
      }
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Update failed.', '更新失败。'));
    } finally {
      setSaving(false);
    }
  };

  const openCreate = () => {
    setEditing(false);
    setForm(DEFAULT_FORM);
    setDialogOpen(true);
  };

  const openEdit = (row: ExternalFilterRow) => {
    setEditing(true);
    setForm({
      id: row.id,
      display_name: row.display_name,
      provider_kind: row.provider_kind,
      endpoint: row.endpoint,
      api_key_env: row.api_key_env ?? '',
      default_mode: row.default_mode,
      failure_mode: row.failure_mode,
      enabled: row.enabled,
      timeout_ms: row.timeout_ms,
      max_concurrency: row.max_concurrency,
      max_request_bytes: row.max_request_bytes,
      max_response_bytes: row.max_response_bytes,
    });
    setDialogOpen(true);
  };

  const saveSidecar = async () => {
    setSaving(true);
    setError(null);
    try {
      const resp = await fetch('/api/v1/admin/filters', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          ...(token ? { Authorization: `Bearer ${token}` } : {}),
        },
        body: JSON.stringify({
          ...form,
          api_key_env: form.api_key_env.trim() ? form.api_key_env.trim() : null,
        }),
      });
      if (!resp.ok) {
        throw new Error(
          t(
            'Could not save sidecar. Check URL scheme (https or loopback http) and bounds.',
            '无法保存外部过滤器。请检查协议（https 或本机 loopback http）及参数范围。',
          ),
        );
      }
      setDialogOpen(false);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Save failed.', '保存失败。'));
    } finally {
      setSaving(false);
    }
  };

  const removeSidecar = async (id: string) => {
    setSaving(true);
    setError(null);
    try {
      const resp = await fetch(`/api/v1/admin/filters/${encodeURIComponent(id)}`, {
        method: 'DELETE',
        headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      });
      if (!resp.ok) {
        throw new Error(t('Could not remove sidecar.', '无法移除外部过滤器。'));
      }
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Remove failed.', '移除失败。'));
    } finally {
      setSaving(false);
    }
  };

  const basicMode: BasicMode = data?.basic_default_mode ?? 'observe';

  return (
    <div className="space-y-6">
      <PageHeader
        title={t('Filters', '过滤器')}
        action={
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => void load()} disabled={loading}>
              <IconRefresh className="size-4" />
              {t('Refresh', '刷新')}
            </Button>
            <Button size="sm" onClick={openCreate}>
              <IconPlus className="size-4" />
              {t('Add sidecar', '添加 sidecar')}
            </Button>
          </div>
        }
      />
      <p className="-mt-4 text-sm leading-5 text-muted-foreground">
        {t(
          'Manage the built-in non-mutating guardrails default and optional external sidecars such as OpenGuardrails.',
          '管理内置非破坏性默认护栏及可选外部 sidecar 插件（如 OpenGuardrails）。',
        )}
      </p>

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-5">
        <MetricCard label={t('Observed events', '已观测事件')} value={data?.metrics.observed_events ?? 0} />
        <MetricCard label={t('Shadow dropped', '旁路丢弃')} value={data?.metrics.shadow_dropped ?? 0} />
        <MetricCard label={t('Redactions', '脱敏次数')} value={data?.metrics.filter_redactions ?? 0} />
        <MetricCard label={t('Denials', '拦截次数')} value={data?.metrics.filter_denials ?? 0} />
        <MetricCard label={t('Active sidecars', '活跃 sidecar')} value={data?.metrics.active_sidecars ?? 0} />
      </div>

      <section className="rounded-lg border border-border bg-card p-5">
        <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <h2 className="text-sm font-medium leading-5 text-foreground">
                {t('Built-in Guardrails (niu-guardrails-basic)', '内置护栏（niu-guardrails-basic）')}
              </h2>
              <Badge variant="secondary">{t('Default provider', '默认实现')}</Badge>
            </div>
            <p className="text-sm leading-5 text-muted-foreground">
              {t(
                'Runs keyword pre-filtered secret detection locally. Observe mode records safe metadata only without mutating prompts or adding latency.',
                '本地运行基于关键词预过滤与香农熵阈值的密钥检测。默认仅观测模式只记录脱敏元数据，不修改请求原文、不增加延迟。',
              )}
            </p>
          </div>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="outline" size="sm" disabled={saving} className="justify-between gap-2 min-w-44">
                <span>{t(BASIC_MODE_LABELS[basicMode].en, BASIC_MODE_LABELS[basicMode].zh)}</span>
                <IconChevronDown className="size-4 opacity-60" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-52">
              {(Object.keys(BASIC_MODE_LABELS) as BasicMode[]).map((mode) => (
                <DropdownMenuItem
                  key={mode}
                  onSelect={() => void updateBasicMode(mode)}
                  className="flex items-center justify-between gap-3"
                >
                  <span>{t(BASIC_MODE_LABELS[mode].en, BASIC_MODE_LABELS[mode].zh)}</span>
                  {basicMode === mode && <IconCheck className="size-4 text-primary" />}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </section>

      <section className="space-y-3">
        <h2 className="text-sm font-medium leading-5 text-foreground">
          {t('External Sidecars', '外部 Sidecar')}
        </h2>
        {!loading && (data?.filters.length ?? 0) === 0 ? (
          <Empty className="bg-transparent py-10">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <IconShieldCheck className="size-5" />
              </EmptyMedia>
              <EmptyTitle>{t('No external sidecars configured', '尚未配置外部 sidecar')}</EmptyTitle>
              <EmptyDescription>
                {t(
                  'Connect an external OpenGuardrails instance in shadow mode first, then enable workspace opt-in with explicit processing consent.',
                  '建议先以旁路 shadow 模式接入独立部署的 OpenGuardrails，再按工作空间显式授权开启。',
                )}
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button variant="outline" size="sm" onClick={openCreate}>
                <IconPlus className="size-4" />
                {t('Add sidecar', '添加 sidecar')}
              </Button>
            </EmptyContent>
          </Empty>
        ) : (
          <div className="overflow-x-auto rounded-lg border border-border">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t('Name', '名称')}</TableHead>
                  <TableHead>{t('Kind', '类型')}</TableHead>
                  <TableHead>{t('Default mode', '默认模式')}</TableHead>
                  <TableHead>{t('Status', '状态')}</TableHead>
                  <TableHead>{t('Fingerprint', '指纹')}</TableHead>
                  <TableHead className="text-right">{t('Actions', '操作')}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {(data?.filters ?? []).map((row) => (
                  <TableRow key={row.id}>
                    <TableCell className="font-medium">
                      <div>{row.display_name}</div>
                      <div className="text-xs text-muted-foreground">{row.id}</div>
                    </TableCell>
                    <TableCell>{row.provider_kind === 'openguardrails' ? t('OpenGuardrails', 'OpenGuardrails') : t('HTTP Evaluate', 'HTTP 评估')}</TableCell>
                    <TableCell>
                      <Badge variant="outline">{row.default_mode === 'shadow' ? t('Shadow', '旁路') : t('Filter', '同步')}</Badge>
                    </TableCell>
                    <TableCell>
                      <Badge variant={row.enabled ? 'default' : 'secondary'}>
                        {row.enabled ? t('Enabled', '已启用') : t('Disabled', '已停用')}
                      </Badge>
                    </TableCell>
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      {row.configuration_fingerprint.slice(0, 12)}…
                    </TableCell>
                    <TableCell className="text-right">
                      <div className="flex justify-end gap-2">
                        <Button variant="ghost" size="sm" onClick={() => openEdit(row)}>
                          {t('Edit', '编辑')}
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={saving}
                          onClick={() => void removeSidecar(row.id)}
                          aria-label={t('Remove sidecar', '移除 sidecar')}
                        >
                          <IconTrash className="size-4" />
                        </Button>
                      </div>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        )}
      </section>

      <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>
              {editing ? t('Edit external sidecar', '编辑外部 sidecar') : t('Add external sidecar', '添加外部 sidecar')}
            </DialogTitle>
            <DialogDescription>
              {t(
                'Credentials are read from server environment variable names only. Workspaces still require explicit consent before any text leaves Niu.',
                '凭据仅通过服务端环境变量名引用。工作空间仍需显式同意后才会发送请求文本。',
              )}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-4 py-2">
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="filter-id" className="leading-5">
                  {t('Identifier', '标识符')}
                </Label>
                <Input
                  id="filter-id"
                  value={form.id}
                  disabled={editing}
                  onChange={(e) => setForm((f) => ({ ...f, id: e.target.value }))}
                  placeholder={t('e.g. openguardrails', '例如 openguardrails')}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="filter-name" className="leading-5">
                  {t('Display name', '显示名称')}
                </Label>
                <Input
                  id="filter-name"
                  value={form.display_name}
                  onChange={(e) => setForm((f) => ({ ...f, display_name: e.target.value }))}
                  placeholder={t('e.g. OpenGuardrails', '例如 OpenGuardrails')}
                />
              </div>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="filter-endpoint" className="leading-5">
                {t('Endpoint URL (https or loopback http)', '接口地址（https 或本机 loopback http）')}
              </Label>
              <Input
                id="filter-endpoint"
                value={form.endpoint}
                onChange={(e) => setForm((f) => ({ ...f, endpoint: e.target.value }))}
                placeholder="http://127.0.0.1:8080/api/guardrails/evaluate"
              />
            </div>
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="filter-env" className="leading-5">
                  {t('Bearer token env var', '密钥环境变量名')}
                </Label>
                <Input
                  id="filter-env"
                  value={form.api_key_env}
                  onChange={(e) => setForm((f) => ({ ...f, api_key_env: e.target.value }))}
                  placeholder={t('e.g. NIU_OGR_API_KEY', '例如 NIU_OGR_API_KEY')}
                />
              </div>
              <div className="space-y-1.5">
                <Label className="leading-5">{t('Default mode', '默认模式')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="outline" className="w-full justify-between">
                      <span>{form.default_mode === 'shadow' ? t('Shadow (async)', '旁路 shadow（异步）') : t('Filter (inline)', '同步 filter')}</span>
                      <IconChevronDown className="size-4 opacity-60" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent className="min-w-44">
                    {(['shadow', 'filter'] as FilterMode[]).map((mode) => (
                      <DropdownMenuItem
                        key={mode}
                        onSelect={() => setForm((f) => ({ ...f, default_mode: mode }))}
                        className="flex items-center justify-between gap-2"
                      >
                        <span>{mode === 'shadow' ? t('Shadow (async)', '旁路 shadow（异步）') : t('Filter (inline)', '同步 filter')}</span>
                        {form.default_mode === mode && <IconCheck className="size-4 text-primary" />}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setDialogOpen(false)}>
              {t('Cancel', '取消')}
            </Button>
            <Button onClick={() => void saveSidecar()} disabled={saving}>
              {t('Save sidecar', '保存 sidecar')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function MetricCard({ label, value }: { label: string; value: number }) {
  return (
    <div className="rounded-lg border border-border bg-card p-4">
      <div className="text-xs leading-5 text-muted-foreground">{label}</div>
      <div className="mt-1 text-2xl font-semibold tabular-nums text-foreground">{value}</div>
    </div>
  );
}
