import { Check, ChevronDown } from 'lucide-react';
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger, DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { useProbeBudget } from '@/features/providers/use-probe-budget';
import ProviderMark from './ProviderMark';
import { QwenTokenPlanKeyHint } from './QwenTokenPlanKeyHint';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { useLocale } from '@/shell/ui-locale';
import { useDashboardContext } from '@/shell/dashboard-context';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription, DialogFooter } from '@/components/ui/dialog';
import { amountFromNanos, amountToNanos } from '@/lib/money';
import {
  formatCredentialBadge,
  request,
  writeMayHaveCommitted,
  type OnboardProviderCredentialResult,
  type ProviderCredentialOnboardingState,
  type VendorOnboardingJob,
} from '../api';
import type { ProviderPreset } from '../provider-presets';

const DEFAULT_PROBE_CAP_NANOS = 2_000_000; // $0.002 USD default single-run verification cap

type OnboardingActionMode = 'verify_and_publish' | 'verify_only' | 'discover_only';

function isTerminalJob(job: VendorOnboardingJob | null | undefined): boolean {
  if (!job) return true;
  return ['succeeded', 'failed', 'cancelled', 'waiting_pricing', 'waiting_verification', 'waiting_confirmation'].includes(job.status);
}

function parseCapNanos(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return DEFAULT_PROBE_CAP_NANOS;
  try {
    const nanos = Number(amountToNanos(trimmed, true));
    if (!Number.isFinite(nanos) || nanos <= 0 || nanos > 100_000_000) {
      return null;
    }
    return Math.trunc(nanos);
  } catch {
    return null;
  }
}

// Connect for free by default. Catalog-wide verification needs a separate
// affirmative selection before submission, never an implicit retry.
export default function ProviderConnectDialog({
  preset,
  initialResult,
  onClose,
  onCloseAutoFocus,
  onSaved,
}: {
  preset?: ProviderPreset;
  initialResult?: OnboardProviderCredentialResult;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onSaved: () => void;
}) {
  const { t, format } = useLocale();

  const { token, organization, refreshWorkspace, refreshModels } = useDashboardContext();
  const [name, setName] = useState(preset?.name ?? initialResult?.provider_name ?? '');
  const [keyAlias, setKeyAlias] = useState('');
  const [base, setBase] = useState(preset?.apiBase ?? initialResult?.vendor.api_base ?? '');
  const { probeCurrency, missingCurrency, reviewFirst, reviewNotice, capLabel, connectionBudget, resetBudget } = useProbeBudget(base);
  const [key, setKey] = useState('');
  const [probeCapInput, setProbeCapInput] = useState('0.002');
  const [busy, setBusy] = useState(false);
  const [intent, setIntent] = useState<OnboardingActionMode>('discover_only');
  const action = reviewFirst ? 'discover_only' : intent;
  const choices = {
    discover_only: t('Connect & check prices', '连接并查价'),
    verify_only: t('Connect & verify', '连接并试通'),
    verify_and_publish: t('Verify & publish at cost', '试通并按成本发布'),
  };
  const [modelQuery, setModelQuery] = useState('');
  const [progressLost, setProgressLost] = useState(false);
  const [error, setError] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const [result, setResult] = useState<OnboardProviderCredentialResult | null>(initialResult ?? null);
  const [liveState, setLiveState] = useState<ProviderCredentialOnboardingState | null>(null);

  const idempotencyKeyRef = useRef<string>(
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`,
  );

  const activeJob = liveState?.latest_job ?? result?.job ?? null;
  const vendorId = result?.vendor?.id ?? null;
  const pollingActive = Boolean(vendorId && !result?.deduplicated && !isTerminalJob(activeJob));
  const resolvedCapNanos = parseCapNanos(probeCapInput);
  const capDisplay = resolvedCapNanos != null ? `${probeCurrency} ${amountFromNanos(String(resolvedCapNanos))}` : capLabel;

  const onComplete = useRef(onSaved);
  useEffect(() => { onComplete.current = onSaved; }, [onSaved]);
  const jobId = activeJob?.id;
  useEffect(() => {
    if (!pollingActive || !vendorId || !token) return;
    let cancelled = false;
    let timer: number;
    let attempts=0;
    let misses=0;
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/onboarding`,
        );
        if (cancelled) return;
        const current = [res.data.latest_job, ...res.data.recent_jobs].find(job => job?.id === jobId);
        if (!current) {
          if (++misses >= 3) setProgressLost(true);
          return;
        }
        misses=0;
        setProgressLost(false);
        setLiveState({...res.data,latest_job:current});
        if (isTerminalJob(current)) {
          cancelled=true;
          onComplete.current();
          void refreshModels(true).catch(() => { /* Workspace catalog errors are surfaced by the catalog. */ });
          void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
        }
      } catch {
        if (!cancelled && ++misses >= 3) setProgressLost(true);
      } finally {
        if (!cancelled) timer = window.setTimeout(() => void poll(), Math.min(6500, 1000 + 350 * ++attempts));
      }
    };
    timer = window.setTimeout(() => void poll(), 800);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [pollingActive, vendorId, token, jobId, refreshWorkspace, refreshModels]);

  async function submitOnboarding(mode: OnboardingActionMode) {
    if (!preset || busy || result || !organization || uncertain) return;
    const trimmedKey = key.trim();
    if (!trimmedKey || !name.trim() || !base.trim()) return;
    const probeAuthorized = !reviewFirst && mode !== 'discover_only';
    const autoPublish = probeAuthorized && mode === 'verify_and_publish';
    if (probeAuthorized && resolvedCapNanos === null) {
      setError(t(`Verification cap must be greater than 0 and at most ${probeCurrency} 0.10.`, `验证上限需大于 0 且不超过 ${probeCurrency} 0.10。`));
      return;
    }
    setBusy(true);
    setError('');
    try {
      const payload: Record<string, unknown> = {
        preset_id: preset.id,
        api_key: trimmedKey,
        probe_budget_authorized: probeAuthorized,
        probe_budget_currency: probeCurrency,
        probe_budget_cap_nanos: probeAuthorized ? (resolvedCapNanos ?? DEFAULT_PROBE_CAP_NANOS) : 0,
        auto_publish_standard_price: autoPublish,
        retail_publication_consent: autoPublish,
        idempotency_key: idempotencyKeyRef.current,
      };
      if (name.trim() && name.trim() !== preset.name) payload.name = name.trim();
      if (keyAlias.trim()) payload.key_alias = keyAlias.trim();
      if (base.trim() && base.trim() !== preset.apiBase) payload.api_base = base.trim();

      const res = await request<{ data: OnboardProviderCredentialResult }>(
        token,
        '/api/v1/admin/providers/connections/onboard',
        'POST',
        payload,
      );
      if (!res?.data?.vendor?.id) {
        throw new Error('Invalid onboarding response.');
      }
      setKey('');
      setResult(res.data);
      onSaved();
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    } catch (reason) {
      if (writeMayHaveCommitted(reason)) {
        setUncertain(true);
        setKey('');
        setError(t('Connection creation could not be confirmed. Close this dialog and refresh Providers before trying again.'));
      } else {
        setError(reason instanceof Error ? reason.message : t('Could not connect Provider.'));
      }
    } finally {
      setBusy(false);
    }
  }

  function handleFormSubmit(event: FormEvent) {
    event.preventDefault();
    void submitOnboarding(action);
  }

  const providerSegment = result?.provider_slug || '';
  const keyScope = liveState?.identity?.short_label ?? result?.identity?.short_label;
  const keyProblem = result?.vendor.enabled === false || (!result?.deduplicated && activeJob?.error_category === 'auth');
  const keyHref = providerSegment ? `/admin/providers/${encodeURIComponent(providerSegment)}/keys` : '/admin/providers';
  const nextHref = providerSegment
    ? `/admin/providers/${encodeURIComponent(providerSegment)}/models${keyScope ? `?scope=1&key=${encodeURIComponent(keyScope)}` : ''}`
    : '/admin/providers';
  const identityBadge = formatCredentialBadge(liveState?.identity ?? result?.identity ?? null);
  const jobDone = isTerminalJob(activeJob);

  const heldReasons = new Set<string>();
  for (const m of liveState?.models ?? []) {
    const held = m.pricing_details?.activation_held_reason;
    if (typeof held === 'string' && held) heldReasons.add(held);
  }

  const discovery = activeJob?.probe_budget_authorized === false;
  const found = activeJob?.discovered_count ?? 0;
  const matches = (liveState?.models ?? []).filter(row =>
    row.vendor_id === vendorId && [row.upstream_model, row.model_alias].some(value =>
      value.toLowerCase().replace(/[-_/]+/g, ' ').includes(modelQuery.trim().toLowerCase().replace(/[-_/]+/g, ' '))));
  const chooseModel = !!result && !result.deduplicated && jobDone && activeJob?.status !== 'failed' && activeJob?.status !== 'cancelled' && !keyProblem && found > 0 && !!keyScope && !!providerSegment;
  const descriptionText = !result
    ? t('Free catalog and price lookup. Nothing is charged or published.', '连接后免费查目录和报价，不扣费、不发布售价。')
    : result.deduplicated
      ? t('Already saved. Existing settings were kept.', '此密钥已保存，原有设置保持不变。')
      : pollingActive
        ? progressLost
          ? t('Key saved. Progress paused; no need to resubmit.', '密钥已保存，暂时无法读取进度，无需重复提交。')
          : discovery
            ? t('Key saved. Finding models and prices…', '密钥已保存，正在免费查目录和报价…')
            : t('Key saved. Verifying models…', '密钥已保存，正在核价并验证…')
        : keyProblem
          ? t('Key saved. Check the key and permissions.', '密钥已保存，请检查密钥权限。')
          : activeJob?.status === 'failed' || activeJob?.status === 'cancelled'
            ? t('Key saved. Open models to retry or finish setup.', '密钥已保存，可在模型列表中继续处理。')
            : !found
              ? t('Key saved. No models returned yet.', '密钥已保存，暂未发现模型。')
              : discovery
                ? t('Key saved. Pick a model to review cost and test.', '密钥已保存，选模型核价后再试通。')
                : t('Connection complete. Review any pending prices below.', '连接完成，可继续处理下方待确认项。');

  const canSubmitKey = !busy && !uncertain && Boolean(organization) && Boolean(key.trim()) && Boolean(name.trim()) && Boolean(base.trim());

  return (
    <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}>
      <DialogContent
        className="max-h-[92dvh] overflow-y-auto"
        onCloseAutoFocus={onCloseAutoFocus}
        onInteractOutside={event => { if (busy) event.preventDefault(); }}
        onEscapeKeyDown={event => { if (busy) event.preventDefault(); }}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-3">
            <ProviderMark preset={preset} />
            <span>{result ? name || t('Connection status','接入进度') : format('Connect {0}', [name])}</span>
          </DialogTitle>
          <DialogDescription>{descriptionText}</DialogDescription>
        </DialogHeader>

        <form onSubmit={handleFormSubmit} className="space-y-4">
          {preset && !result && !uncertain && (
            <>
              <div className="grid gap-2">
                <div className="flex items-center justify-between gap-2">
                  <Label htmlFor="preset-key">{t('API key', 'API 密钥')}</Label>
                  {preset.website && (
                    <a
                      href={preset.website}
                      target="_blank"
                      rel="noreferrer"
                      className="text-xs text-muted-foreground underline underline-offset-4 hover:text-foreground"
                    >
                      {t('Get key', '获取密钥')}
                    </a>
                  )}
                </div>
                <Input
                  id="preset-key"
                  type="password"
                  autoComplete="new-password"
                  autoFocus
                  required
                  value={key}
                  maxLength={8192}
                  onChange={event => { setKey(event.target.value); setIntent('discover_only'); }}
                  disabled={busy}
                  placeholder={t('Paste your API key', '粘贴 API 密钥')}
                />
                <QwenTokenPlanKeyHint apiKey={key} apiBase={base} integrationOrPresetId={preset.id} />
                <p className="break-all text-xs text-muted-foreground">{base}</p>
              </div>

              {action !== 'discover_only' && !reviewFirst && (
                <p className="text-xs text-muted-foreground">
                  {action === 'verify_only'
                    ? t(`Auto-tests eligible models up to ${capDisplay}. Prices stay unchanged.`, `自动试通已核价模型（上限 ${capDisplay}），不发布售价。`)
                    : t(`Auto-tests eligible models up to ${capDisplay} and fills missing selling prices at cost.`, `自动试通已核价模型（上限 ${capDisplay}），并按成本补齐缺失售价。`)}
                </p>
              )}
              {reviewFirst && (
                <p className="text-xs text-muted-foreground">
                  {reviewNotice}{' '}
                  {missingCurrency && (
                    <Link to="/admin/settings" onClick={onClose} className="underline underline-offset-4 hover:text-foreground">
                      {t('Set currency', '前往设置币种')}
                    </Link>
                  )}
                </p>
              )}

              <details className="text-sm">
                <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                  {t('Advanced options', '高级选项')}
                </summary>
                <div className="mt-3 space-y-3 border-t border-border/60 pt-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-xs font-medium">{t('After connecting', '连接后动作')}</span>
                    {reviewFirst ? (
                      <span className="text-xs text-muted-foreground">{choices.discover_only}</span>
                    ) : (
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button type="button" variant="outline" size="sm" disabled={busy}>
                            {choices[action]} <ChevronDown className="size-4" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          {(Object.keys(choices) as OnboardingActionMode[]).map(option => (
                            <DropdownMenuItem key={option} onSelect={() => { setIntent(option); setError(''); }}>
                              {choices[option]}{option === action && <Check className="ml-auto size-4" />}
                            </DropdownMenuItem>
                          ))}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    )}
                  </div>
                  {action !== 'discover_only' && (
                    <div className="space-y-2">
                      {connectionBudget(busy, false)}
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="text-xs font-medium">{t('Verification budget cap', '验证预算上限')}</span>
                        <DropdownMenu>
                          <DropdownMenuTrigger asChild>
                            <Button id="preset-probe-cap" type="button" variant="outline" size="sm" disabled={busy}>
                              {capDisplay} <ChevronDown className="size-4" />
                            </Button>
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="end">
                            {(['0.002', '0.01', '0.05', '0.1'] as const).map(amount => (
                              <DropdownMenuItem key={amount} onSelect={() => { setProbeCapInput(amount); setError(''); }}>
                                {probeCurrency} {amount}
                                {probeCapInput === amount && <Check className="ml-auto size-4" />}
                              </DropdownMenuItem>
                            ))}
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </div>
                    </div>
                  )}
                  <div className="grid gap-2">
                    <Label htmlFor="preset-alias">{t('Key label (optional)', '密钥别名（可选）')}</Label>
                    <Input
                      id="preset-alias"
                      maxLength={100}
                      value={keyAlias}
                      onChange={event => setKeyAlias(event.target.value)}
                      disabled={busy}
                      placeholder={t('e.g. Primary key', '例如：主密钥')}
                    />
                  </div>
                  <div className="grid gap-2">
                    <Label htmlFor="preset-name">{t('Connection name')}</Label>
                    <Input
                      id="preset-name"
                      required
                      maxLength={100}
                      value={name}
                      onChange={event => setName(event.target.value)}
                      disabled={busy}
                    />
                  </div>
                  <div className="grid gap-2">
                    <Label htmlFor="preset-base">{t('API base URL')}</Label>
                    <Input
                      id="preset-base"
                      type="url"
                      required
                      maxLength={2048}
                      value={base}
                      onChange={event => { setBase(event.target.value); setIntent('discover_only'); resetBudget(); }}
                      disabled={busy}
                    />
                  </div>
                </div>
              </details>
            </>
          )}

          {result && (
            <div className="space-y-2.5 text-sm" role="status">
              <div className="flex flex-wrap items-center gap-2">
                {identityBadge.shortLabel && <Badge variant="secondary">{identityBadge.shortLabel}</Badge>}
                {identityBadge.maskedLast4 && <span className="font-mono text-xs text-muted-foreground">{identityBadge.maskedLast4}</span>}
                {identityBadge.disambiguator && <Badge variant="outline">{identityBadge.disambiguator}</Badge>}
                {result.deduplicated && (
                  <Badge variant="outline">
                    {result.vendor.enabled ? t('Already connected', '已接入') : t('Paused', '已暂停')}
                  </Badge>
                )}
              </div>

              {result.deduplicated ? (
                <p className="text-muted-foreground">
                  {result.vendor.enabled
                    ? t('No duplicate created.', '未创建重复密钥。')
                    : t('Existing key stays paused.', '已有密钥保持暂停。')}
                </p>
              ) : activeJob ? (
                <div className="space-y-1">
                  <p className="font-medium tabular-nums">
                    {discovery
                      ? t(
                          `Found ${activeJob.discovered_count} · priced ${activeJob.priced_count}`,
                          `已发现 ${activeJob.discovered_count} 个 · 有报价 ${activeJob.priced_count} 个`,
                        )
                      : t(
                          `Found ${activeJob.discovered_count} · priced ${activeJob.priced_count} · verified ${activeJob.verified_count} · ready ${activeJob.ready_count}`,
                          `已发现 ${activeJob.discovered_count} 个 · 有报价 ${activeJob.priced_count} 个 · 已验证 ${activeJob.verified_count} 个 · 可用 ${activeJob.ready_count} 个`,
                        )}
                  </p>
                  {activeJob.probe_spent_nanos > 0 && (
                    <p className="text-xs text-muted-foreground tabular-nums">
                      {t(
                        `Verification spend: ${activeJob.probe_budget_currency ?? probeCurrency} ${amountFromNanos(String(activeJob.probe_spent_nanos))}`,
                        `本次验证花费：${activeJob.probe_budget_currency ?? probeCurrency} ${amountFromNanos(String(activeJob.probe_spent_nanos))}`,
                      )}
                    </p>
                  )}
                  {activeJob.error_message && (
                    <p className="text-xs text-destructive" role="alert">
                      {activeJob.error_category === 'auth' ? t('Check the API key and its permissions.', '请检查密钥权限。') : activeJob.error_code === 'verification_currency_mismatch' ? t('Switch to the quote currency and retry.', '请改为报价币种后重试。') : t('Review pending models in Models & costs.', '请在模型与成本中核对原因。')}
                    </p>
                  )}
                  {!activeJob.error_message && heldReasons.has('below_cost_retail_conflict') && (
                    <p className="text-xs text-amber-700 dark:text-amber-400">
                      {t('Some models were held because current selling price is below cost.', '部分模型因售价低于成本暂未开放。')}
                    </p>
                  )}
                  {!activeJob.error_message && !heldReasons.has('below_cost_retail_conflict') && (heldReasons.has('awaiting_platform_currency') || heldReasons.has('currency_mismatch')) && (
                    <p className="text-xs text-muted-foreground">
                      {t('Confirm settlement currency in Models & costs before publishing.', '发布前请在模型与成本中确认结算币种。')}
                    </p>
                  )}
                  {!activeJob.error_message && !heldReasons.has('below_cost_retail_conflict') && heldReasons.has('manual_retail_pending') && (
                    <p className="text-xs text-muted-foreground">
                      {t('Some verified models still need a selling price.', '部分已验证模型待发布售价。')}
                    </p>
                  )}
                  {pollingActive && (
                    <p className="text-xs text-muted-foreground">
                      {t('Safe to close; runs in background.', '可关闭窗口，后台会继续。')}
                    </p>
                  )}
                </div>
              ) : null}
            </div>
          )}

          {chooseModel && !!liveState?.models.length && (
            <div className="space-y-2 border-t border-border/60 pt-3">
              {liveState.models.length > 5 && (
                <Input id="connected-model" type="search" value={modelQuery}
                  onChange={event => setModelQuery(event.target.value)}
                  placeholder={t('Filter models…', '搜索模型…')} />
              )}
              <div className="divide-y divide-border/60">
                {matches.slice(0, 5).map(row => (
                  <div key={row.model_alias} className="flex items-center justify-between gap-2 py-2">
                    <div className="min-w-0 text-sm">
                      <p className="truncate">{row.upstream_model}</p>
                      <p className="text-xs text-muted-foreground">{row.callable_ready ? t('Ready', '可调用')
                        : row.operator_disabled ? t('Disabled', '已停用')
                        : row.health_isolated ? t('Check connection', '待检查')
                        : ['verified_contract','verified_free','verified_official'].includes(row.pricing_status)
                          ? t('Priced', '有报价') : t('Unpriced', '待核价')}</p>
                    </div>
                    <Button asChild variant="outline" size="sm">
                      <Link onClick={onClose} to={`${nextHref}&model=${encodeURIComponent(row.model_alias)}`}>
                        {row.callable_ready ? t('Try', '试用') : t('Review', '核对')}
                      </Link>
                    </Button>
                  </div>
                ))}
                {matches.length > 5 && (
                  <p className="pt-2 text-xs text-muted-foreground">
                    {t(`Showing 5 of ${matches.length} models.`, `显示前 5 个，共 ${matches.length} 个模型。`)}
                  </p>
                )}
                {!matches.length && <p className="py-2 text-xs text-muted-foreground">{t('No match.', '没有匹配项。')}</p>}
              </div>
            </div>
          )}

          {error && <p role="alert" className="text-sm text-destructive">{t(error)}</p>}

          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={onClose}>
              {result || uncertain ? t('Close') : t('Cancel')}
            </Button>
            {!result ? (
              <Button type="submit" disabled={!canSubmitKey}>
                {busy
                  ? t('Connecting…')
                  : choices[action]}
              </Button>
            ) : (
              <Button asChild>
                <Link to={keyProblem ? keyHref : nextHref} onClick={onClose}>
                  {keyProblem ? t('Check API keys', '检查密钥') : jobDone ? t('View models & costs', '查看模型与成本') : t('View progress', '查看进度')}
                </Link>
              </Button>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
