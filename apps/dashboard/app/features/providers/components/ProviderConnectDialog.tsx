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
  const { probeCurrency, reviewFirst, reviewNotice, capLabel, connectionBudget, resetBudget } = useProbeBudget(base);
  const [key, setKey] = useState('');
  const [probeCapInput, setProbeCapInput] = useState('0.002');
  const [busy, setBusy] = useState(false);
  const [intent, setIntent] = useState<OnboardingActionMode>('discover_only');
  const action = reviewFirst ? 'discover_only' : intent;
  const choices = {
    discover_only: t('Connect and check prices', '接入并查价'),
    verify_only: t('Auto-select and verify', '自动选模并试通'),
    verify_and_publish: t('Auto-select, verify and publish', '自动选模、试通并补齐售价'),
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
    ? t('Paste the provider API key to get started.', '粘贴供应商的 API 密钥即可开始。')
    : result.deduplicated
      ? t('This key is already saved. No settings were changed.', '这把密钥已保存，原有设置保持不变。')
      : pollingActive
        ? progressLost
          ? t('Key saved. Progress is temporarily unavailable. Do not submit it again.', '密钥已保存，暂时无法读取进度，无需重复提交。')
          : discovery
            ? t('Key saved. Looking up models and prices without paid calls.', '密钥已保存，正在免费查询模型和报价。')
            : t('Key saved. Checking models and prices…', '密钥已保存，正在核价并验证模型…')
        : keyProblem
          ? t('Key saved. Check the credential and its permissions.', '密钥已保存，请检查密钥状态和上游权限。')
          : activeJob?.status === 'failed' || activeJob?.status === 'cancelled'
            ? t('Key saved. Open the model list to continue from the last confirmed result.', '密钥已保存，本次检查未完成。可从模型列表继续处理。')
            : !found
              ? t('Key saved. No models found. Refresh the catalog or enter an exact model ID.', '密钥已保存，未找到模型。可刷新目录或手动输入型号。')
              : discovery
                ? t('Key saved. Listing a model does not verify access. Choose a model to check its cost before testing.', '密钥已保存。查到型号不代表已试通。选择模型后可先核价、设置折扣，再决定是否验证。')
                : t('Review verified models and any costs that still need confirmation.', '查看已验证的模型和仍需确认的成本。');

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
              <div className="space-y-2">
                <Label htmlFor="preset-key">{t('Provider API key')}</Label>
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
                  placeholder={t('Paste your API key', '粘贴您的 API 密钥')}
                />
                <QwenTokenPlanKeyHint apiKey={key} apiBase={base} integrationOrPresetId={preset.id} />
              </div>

              <div className="space-y-1.5 text-sm text-muted-foreground">
                <p className="break-all">{t('Key destination', '密钥发送至')} · {base}</p>
              </div>
              <div className="space-y-2 border-y py-3 text-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium">{t('After connecting', '接入后')}</span>
                  {reviewFirst ? choices.discover_only : (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button type="button" variant="outline" size="sm" disabled={busy}>
                          {action === 'discover_only' ? t('Free price lookup','免费查价') : action === 'verify_only' ? t('Automatic checks','自动选模试通') : t('Automatic checks and publication','自动选模并发布')} <ChevronDown className="size-4" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        {(Object.keys(choices) as OnboardingActionMode[]).map(option => (
                          <DropdownMenuItem key={option} onSelect={() => {setIntent(option);setError('');}}>
                            {choices[option]}{option === action && <Check className="ml-auto size-4" />}
                          </DropdownMenuItem>
                        ))}
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </div>
                {action === 'discover_only' ? (
                  <p>{t('Free. See models and prices before choosing what to test. No prices will be published.', '免费查找模型和报价，之后可选模型试用。本次不发起付费调用，也不发布售价。')}</p>
                ) : <>
                  <p>{format('Platform pays verification cost, up to {0} this run.', [capDisplay])}</p>
                  <p>{t('Any eligible model on this key may be tested within the shared limit. To pick models yourself, use free lookup.', '系统可从这把密钥下的所有已核价型号中自动选择并试通，共用本次上限。要自己挑选型号，请用免费查价。')}</p>
                  <p>{action === 'verify_only'
                    ? t('No selling prices or customer access will change.', '不发布售价，不更改客户权限。')
                    : t('Add missing prices at verified cost. Existing prices and customer access stay unchanged.', '验证通过后，按核定成本补齐缺失的售价。已有售价和客户权限不变。')}</p>
                </>}
                {reviewFirst && <p className="text-muted-foreground">{reviewNotice}</p>}
              </div>

              <details>
                <summary className="cursor-pointer text-sm text-muted-foreground">
                  {t('Details & connection settings', '详细条件与连接设置')}
                </summary>
                <div className="mt-3 space-y-3">
                  <div className="space-y-2">
                    {action !== 'discover_only' && <>
                    {connectionBudget(busy, false)}
                    <Label htmlFor="preset-probe-cap">{t(`Verification cost cap (${probeCurrency}, max 0.10)`, `本次验证上限（${probeCurrency}，最高 0.10）`)}</Label>
                    <Input
                      id="preset-probe-cap"
                      inputMode="decimal"
                      value={probeCapInput}
                      onChange={event => { setProbeCapInput(event.target.value); setError(''); }}
                      disabled={busy}
                      placeholder="0.002"
                    />
                    </>}
                  </div>
                  <div className="space-y-2">
                    <Label htmlFor="preset-alias">{t('Key label (optional)', '密钥别名（可选）')}</Label>
                    <Input
                      id="preset-alias"
                      maxLength={100}
                      value={keyAlias}
                      onChange={event => setKeyAlias(event.target.value)}
                      disabled={busy}
                      placeholder={t('e.g. Primary billing key', '例如：主计费密钥')}
                    />
                  </div>
                  <div className="space-y-2">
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
                  <div className="space-y-2">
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
                  <div className="text-xs">
                    <a href={preset.website} target="_blank" rel="noreferrer" className="text-muted-foreground underline hover:text-foreground">
                      {t('Provider website')}
                    </a>
                  </div>
                </div>
              </details>
            </>
          )}

          {result && (
            <div className="space-y-3 rounded-[var(--radius-panel)] border border-border/70 p-3.5 text-sm" role="status">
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
                    ? t('No duplicate was created. You can continue with the existing models and prices.', '未创建重复密钥，可继续管理已有模型与报价。')
                    : t('This existing key is currently paused and was not automatically re-enabled.', '该已有密钥当前处于暂停状态，未自动恢复启用。')}
                </p>
              ) : activeJob ? (
                <div className="space-y-1.5">
                  <p className="font-medium tabular-nums">
                    {discovery
                      ? t(
                          `Found ${activeJob.discovered_count} · priced ${activeJob.priced_count}`,
                          `已发现 ${activeJob.discovered_count} 个 · 有报价 ${activeJob.priced_count} 个`,
                        )
                      : format('Discovered {0} · priced {1} · live-verified {2} · ready {3}', [
                          activeJob.discovered_count,
                          activeJob.priced_count,
                          activeJob.verified_count,
                          activeJob.ready_count,
                        ])}
                  </p>
                  {activeJob.probe_spent_nanos > 0 && (
                    <p className="text-xs text-muted-foreground">
                      {format('Platform verification spend: {0}', [`${activeJob.probe_budget_currency ?? probeCurrency} ${amountFromNanos(String(activeJob.probe_spent_nanos))}`])}
                    </p>
                  )}
                  {activeJob.error_message && (
                    <p className="text-xs text-destructive" role="alert">
                      {activeJob.error_category === 'auth' ? t('Check the API key and its permissions.', '请检查密钥及其模型权限。') : activeJob.error_code === 'verification_currency_mismatch' ? t('Select the purchase currency before retrying.', '请改为采购报价币种后重试。') : t('Review models and costs for the next step.', '请在模型与成本中核对未启用的原因。')}
                    </p>
                  )}
                  {heldReasons.has('below_cost_retail_conflict') && (
                    <p className="text-xs text-amber-700 dark:text-amber-400">
                      {t('One or more verified models were held because an existing selling price is below purchase cost. Review pricing before enabling.', '部分已验证模型因现行售价低于采购成本而暂未开放，请先核对售价。')}
                    </p>
                  )}
                  {(heldReasons.has('awaiting_platform_currency') || heldReasons.has('currency_mismatch')) && (
                    <p className="text-xs text-muted-foreground">
                      {t('Review the settlement currency and cost in Models & Costs before publishing.', '发布前，请在模型与成本中确认结算币种和成本。')}
                    </p>
                  )}
                  {heldReasons.has('manual_retail_pending') && (
                    <p className="text-xs text-muted-foreground">
                      {t('Select Publish price in Models and costs.', '请在模型与成本中选择“发布售价”。')}
                    </p>
                  )}
                  {chooseModel && reviewFirst && <p className="text-xs text-muted-foreground">{reviewNotice}</p>}
                  {pollingActive && (
                    <p className="text-xs text-muted-foreground">
                      {discovery
                        ? t('You can close this window. The lookup will continue.', '关闭窗口后，模型和报价查询会在后台继续。')
                        : t('Verification continues if you close this window.', '关闭窗口后，验证会在后台继续。')}
                    </p>
                  )}
                </div>
              ) : null}
            </div>
          )}

          {chooseModel && !!liveState?.models.length && (
            <div className="space-y-2">
              <Label htmlFor="connected-model">{t('Choose a model', '选择要使用的模型')}</Label>
              <Input id="connected-model" type="search" value={modelQuery}
                onChange={event => setModelQuery(event.target.value)}
                placeholder={t('Search by model name or ID', '搜索模型名称或 ID')} />
              <div className="max-h-[29dvh] divide-y overflow-y-auto overscroll-contain">
                {matches.map(row => (
                  <div key={row.model_alias} className="flex items-center justify-between gap-2 py-2">
                    <div className="min-w-0 text-sm">
                      <p className="break-all">{row.upstream_model}</p>
                      <p className="text-xs text-muted-foreground">{row.callable_ready ? t('Available', '可调用')
                        : row.operator_disabled ? t('Disabled', '已停用')
                        : row.health_isolated ? t('Check connection', '待检查连接')
                        : ['verified_contract','verified_free','verified_official'].includes(row.pricing_status)
                          ? t('Price found', '已有报价') : t('Check purchase price', '待核价')}</p>
                    </div>
                    <Button asChild variant="outline" size="sm">
                      <Link onClick={onClose} to={`${nextHref}&model=${encodeURIComponent(row.model_alias)}`}>
                        {row.callable_ready ? t('Try', '试用') : t('Review cost', '核对成本')}
                      </Link>
                    </Button>
                  </div>
                ))}
                {!matches.length && <p className="py-2 text-sm">{t('No match here. Open the model list to search the upstream catalog.', '本次结果没有匹配项，可前往模型列表查找上游型号。')}</p>}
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
                  {keyProblem ? t('Check API keys', '检查密钥') : chooseModel
                    ? t('All models and costs', '查看全部模型与成本')
                    : jobDone ? t('Review models and costs', '查看模型与成本') : t('View progress', '查看进度')}
                </Link>
              </Button>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
