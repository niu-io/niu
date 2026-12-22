import { useCallback, useEffect, useState } from 'react';
import { IconCheck, IconChevronDown } from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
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
import { Label } from '@/components/ui/label';
import { useLocale as useUILocale } from '@/shell/ui-locale';

type BasicMode = 'observe' | 'redact' | 'redact_restore' | 'block';
type FilterMode = 'shadow' | 'filter';

type WorkspaceFilterItem = {
  id: string;
  display_name: string;
  provider_kind: string;
  default_mode: FilterMode;
  configuration_fingerprint: string;
  enabled: boolean;
  mode: FilterMode;
  consent_to_external_processing: boolean;
  stale_fingerprint: boolean;
};

type WorkspaceFiltersData = {
  basic_mode: BasicMode;
  filters: WorkspaceFilterItem[];
};

const MODE_LABELS: Record<BasicMode, { en: string; zh: string }> = {
  observe: { en: 'Observe only (default)', zh: '仅观测（默认）' },
  redact: { en: 'Redact secrets', zh: '脱敏密钥' },
  redact_restore: { en: 'Redact + restore stream', zh: '脱敏并流式回填' },
  block: { en: 'Block on secret leak', zh: '拦截密钥泄露' },
};

export default function WorkspaceFiltersCard({
  token,
  workspaceId,
  canWrite,
}: {
  token: string;
  workspaceId: string;
  canWrite: boolean;
}) {
  const { t } = useUILocale();
  const [data, setData] = useState<WorkspaceFiltersData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [consentTarget, setConsentTarget] = useState<WorkspaceFilterItem | null>(null);
  const [consentMode, setConsentMode] = useState<FilterMode>('shadow');
  const [consentChecked, setConsentChecked] = useState(false);

  const load = useCallback(async () => {
    if (!workspaceId) return;
    try {
      const resp = await fetch(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/filters`, {
        headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      });
      if (!resp.ok) return;
      const json = (await resp.json()) as { data?: WorkspaceFiltersData };
      setData(json.data ?? null);
    } catch {
      // Optional section: main Guardrails status remains authoritative on transient failure.
    }
  }, [token, workspaceId]);

  useEffect(() => {
    void load();
  }, [load]);

  const updateBasic = async (mode: BasicMode) => {
    setSaving(true);
    setError(null);
    try {
      const resp = await fetch(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/filters/basic`, {
        method: 'PUT',
        headers: {
          'content-type': 'application/json',
          ...(token ? { Authorization: `Bearer ${token}` } : {}),
        },
        body: JSON.stringify({ mode }),
      });
      if (!resp.ok) throw new Error(t('Could not update basic guardrails mode.', '无法更新内置护栏模式。'));
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Update failed.', '更新失败。'));
    } finally {
      setSaving(false);
    }
  };

  const submitConsent = async () => {
    if (!consentTarget || !consentChecked) return;
    setSaving(true);
    setError(null);
    try {
      const resp = await fetch(
        `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/filters/${encodeURIComponent(consentTarget.id)}`,
        {
          method: 'PUT',
          headers: {
            'content-type': 'application/json',
            ...(token ? { Authorization: `Bearer ${token}` } : {}),
          },
          body: JSON.stringify({
            mode: consentMode,
            configuration_fingerprint: consentTarget.configuration_fingerprint,
            consent_to_external_processing: true,
          }),
        },
      );
      if (!resp.ok) {
        throw new Error(
          t(
            'Consent failed. Refresh and verify the latest sidecar fingerprint.',
            '授权失败，请刷新并确认最新的 sidecar 指纹。',
          ),
        );
      }
      setConsentTarget(null);
      setConsentChecked(false);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Consent failed.', '授权失败。'));
    } finally {
      setSaving(false);
    }
  };

  const disableFilter = async (id: string) => {
    setSaving(true);
    setError(null);
    try {
      await fetch(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/filters/${encodeURIComponent(id)}`, {
        method: 'DELETE',
        headers: token ? { Authorization: `Bearer ${token}` } : undefined,
      });
      await load();
    } finally {
      setSaving(false);
    }
  };

  if (!data) return null;

  return (
    <section className="rounded-lg border border-border bg-card p-5 space-y-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="space-y-1">
          <div className="flex items-center gap-2">
            <h3 className="text-sm font-medium leading-5 text-foreground">
              {t('Built-in Guardrails (niu-guardrails-basic)', '内置护栏（niu-guardrails-basic）')}
            </h3>
            <Badge variant="secondary">{MODE_LABELS[data.basic_mode]?.en ? t(MODE_LABELS[data.basic_mode].en, MODE_LABELS[data.basic_mode].zh) : data.basic_mode}</Badge>
          </div>
          <p className="text-xs leading-5 text-muted-foreground">
            {t(
              'Local high-confidence secret detection. Observe mode does not alter prompts or block requests.',
              '本地高置信度密钥检测。默认仅观测模式不会改写请求或阻断调用。',
            )}
          </p>
        </div>
        {canWrite && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="outline" size="sm" disabled={saving} className="justify-between gap-2 min-w-44">
                <span>{t(MODE_LABELS[data.basic_mode].en, MODE_LABELS[data.basic_mode].zh)}</span>
                <IconChevronDown className="size-4 opacity-60" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="min-w-52">
              {(Object.keys(MODE_LABELS) as BasicMode[]).map((mode) => (
                <DropdownMenuItem
                  key={mode}
                  onSelect={() => void updateBasic(mode)}
                  className="flex items-center justify-between gap-3"
                >
                  <span>{t(MODE_LABELS[mode].en, MODE_LABELS[mode].zh)}</span>
                  {data.basic_mode === mode && <IconCheck className="size-4 text-primary" />}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      {data.filters.length > 0 && (
        <div className="space-y-2 border-t border-border pt-4">
          <div className="text-xs font-medium leading-5 text-muted-foreground">
            {t('Optional External Sidecars', '可选外部 Sidecar')}
          </div>
          <div className="divide-y divide-border rounded-md border border-border">
            {data.filters.map((item) => (
              <div key={item.id} className="flex flex-col gap-2 p-3 sm:flex-row sm:items-center sm:justify-between">
                <div className="space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="text-sm font-medium text-foreground">{item.display_name}</span>
                    <Badge variant={item.enabled ? 'default' : 'secondary'}>
                      {item.stale_fingerprint
                        ? t('Review required', '需重新确认')
                        : item.enabled
                          ? item.mode
                          : t('Off', '未开启')}
                    </Badge>
                  </div>
                  <div className="font-mono text-xs text-muted-foreground">
                    {t('Fingerprint:', '指纹：')} {item.configuration_fingerprint.slice(0, 12)}…
                  </div>
                </div>
                {canWrite && (
                  <div className="flex items-center gap-2">
                    {item.enabled && (
                      <Button variant="ghost" size="sm" disabled={saving} onClick={() => void disableFilter(item.id)}>
                        {t('Disable', '停用')}
                      </Button>
                    )}
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={saving}
                      onClick={() => {
                        setConsentTarget(item);
                        setConsentMode(item.mode);
                        setConsentChecked(false);
                      }}
                    >
                      {item.enabled && !item.stale_fingerprint
                        ? t('Change mode', '切换模式')
                        : t('Review & enable', '审阅并启用')}
                    </Button>
                  </div>
                )}
              </div>
            ))}
          </div>
        </div>
      )}

      <Dialog open={consentTarget !== null} onOpenChange={(open) => !open && setConsentTarget(null)}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t('Approve external processing', '确认外部处理授权')}</DialogTitle>
            <DialogDescription>
              {t(
                'Confirm sending this workspace’s textual request content to the selected sidecar for this exact configuration fingerprint.',
                '确认将本工作空间的请求文本发送至该外部 sidecar（绑定当前配置指纹）。',
              )}
            </DialogDescription>
          </DialogHeader>
          {consentTarget && (
            <div className="space-y-4 py-2">
              <div className="space-y-1">
                <div className="text-sm font-medium text-foreground">{consentTarget.display_name}</div>
                <div className="break-all rounded bg-muted px-2 py-1 font-mono text-xs text-muted-foreground">
                  {consentTarget.configuration_fingerprint}
                </div>
              </div>
              <div className="space-y-1.5">
                <Label className="leading-5">{t('Mode', '运行模式')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="outline" className="w-full justify-between">
                      <span>{consentMode === 'shadow' ? t('Shadow (async, zero latency impact)', '旁路 shadow（异步无感）') : t('Filter (inline)', '同步 filter')}</span>
                      <IconChevronDown className="size-4 opacity-60" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent className="min-w-52">
                    {(['shadow', 'filter'] as FilterMode[]).map((mode) => (
                      <DropdownMenuItem
                        key={mode}
                        onSelect={() => setConsentMode(mode)}
                        className="flex items-center justify-between gap-2"
                      >
                        <span>{mode === 'shadow' ? t('Shadow (async, zero latency impact)', '旁路 shadow（异步无感）') : t('Filter (inline)', '同步 filter')}</span>
                        {consentMode === mode && <IconCheck className="size-4 text-primary" />}
                      </DropdownMenuItem>
                    ))}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              <label className="flex items-start gap-2.5 text-sm leading-5 text-foreground">
                <Checkbox
                  checked={consentChecked}
                  onCheckedChange={(checked) => setConsentChecked(checked === true)}
                  className="mt-0.5"
                />
                <span>
                  {t(
                    'I approve sending this workspace’s request text under this configuration fingerprint.',
                    '我同意在当前配置指纹下将该工作空间的请求文本发送至该 sidecar 处理。',
                  )}
                </span>
              </label>
            </div>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setConsentTarget(null)}>
              {t('Cancel', '取消')}
            </Button>
            <Button disabled={!consentChecked || saving} onClick={() => void submitConsent()}>
              {t('Approve & save', '同意并保存')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
