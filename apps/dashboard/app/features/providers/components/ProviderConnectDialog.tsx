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

/**
 * One-step administrator Provider onboarding:
 * Primary action explicitly authorizes verification (platform-paid, up to $0.002)
 * and publishing initial standard selling prices at verified purchase cost for
 * newly verified unpriced models. Independent secondary actions support verify-only
 * and free discovery-only modes.
 */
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
    verify_only: t('Connect and verify', '接入并试通'),
    verify_and_publish: t('Verify and publish missing prices', '试通并补齐售价'),
  };
  const [pendingMode, setPendingMode] = useState<OnboardingActionMode | null>(null);
  const [error, setError] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const [result, setResult] = useState<OnboardProviderCredentialResult | null>(initialResult ?? null);
  const [liveState, setLiveState] = useState<ProviderCredentialOnboardingState | null>(null);
  const [activeJobOverride, setActiveJobOverride] = useState<VendorOnboardingJob | null>(null);
  const idempotencyKeyRef = useRef<string>(
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`,
  );

  const activeJob = (() => {
    if (liveState?.latest_job) {
      if (activeJobOverride && liveState.latest_job.id !== activeJobOverride.id) {
        return activeJobOverride;
      }
      return liveState.latest_job;
    }
    return activeJobOverride ?? result?.job ?? null;
  })();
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
    const poll = async () => {
      try {
        const res = await request<{ data: ProviderCredentialOnboardingState }>(
          token,
          `/api/v1/admin/providers/connections/${encodeURIComponent(vendorId)}/onboarding`,
        );
        if (cancelled) return;
        const current = [res.data.latest_job, ...res.data.recent_jobs].find(job => job?.id === jobId);
        if (!current) return;
        setLiveState({...res.data,latest_job:current});
        if (isTerminalJob(current)) {
          cancelled=true;
          onComplete.current();
          void refreshModels(true).catch(() => { /* Workspace catalog errors are surfaced by the catalog. */ });
          void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
        }
      } catch {
        // Keep the last confirmed state during transient network failures.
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
    setPendingMode(mode);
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
      setActiveJobOverride(null);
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
      setPendingMode(null);
    }
  }

  function handleFormSubmit(event: FormEvent) {
    event.preventDefault();
    void submitOnboarding(action);
  }

  async function continueVerification(publishAtCost: boolean) {
    if (busy || reviewFirst || !result?.vendor?.id || !token) return;
    if (resolvedCapNanos === null) {
      setError(t(`Verification cap must be greater than 0 and at most ${probeCurrency} 0.10.`, `验证上限需大于 0 且不超过 ${probeCurrency} 0.10。`));
      return;
    }
    setBusy(true);
    setPendingMode(publishAtCost ? 'verify_and_publish' : 'verify_only');
    setError('');
    try {
      const expectedRevision = liveState?.vendor?.revision ?? result.vendor.revision;
      const res = await request<{ data: VendorOnboardingJob }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(result.vendor.id)}/verify`,
        'POST',
        {
          expected_revision: expectedRevision,
          probe_budget_authorized: true,
          probe_budget_currency: probeCurrency,
          probe_budget_cap_nanos: resolvedCapNanos,
          auto_publish_standard_price: publishAtCost,
          retail_publication_consent: publishAtCost,
          idempotency_key: typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
            ? crypto.randomUUID()
            : `${Date.now()}-${Math.random().toString(16).slice(2)}`,
        },
      );
      if (!res?.data?.id) {
        throw new Error('Invalid verification response.');
      }
      setActiveJobOverride(res.data);
      onSaved();
      void refreshWorkspace().catch(() => { /* workspace catalog refresh is non-blocking */ });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t('Could not start verification.', '无法启动验证。'));
    } finally {
      setBusy(false);
      setPendingMode(null);
    }
  }

  const providerSegment = result?.provider_slug || '';
  const keyScope = result?.identity?.short_label;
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
  const descriptionText = result?.deduplicated
    ? t('This API key is already saved. Showing its current state without changing it.', '此 API 密钥已存在，以下为其当前真实状态（不会自动修改或复活暂停项）。')
    : result
      ? pollingActive
        ? discovery
          ? t('Key saved. Looking up models and prices without paid calls.', '密钥已保存，正在查询模型与报价。本次不发起付费调用。')
          : t('Key saved. Checking models, official pricing, and availability…', '密钥已保存，正在后台检查模型、官方报价与可用性…')
        : reviewFirst && (activeJob?.status === 'waiting_pricing' || activeJob?.status === 'waiting_verification')
          ? t('Open Models & Costs, choose a model and confirm its settlement cost before verification.', '进入模型与成本，选择要启用的模型，确认结算成本后再验证。')
        : activeJob?.status === 'waiting_pricing'
          ? t('Review models and costs. Confirm missing purchase prices before enabling.', '已发现模型。请查看模型与成本，补充缺失的采购价后再启用。')
          : activeJob?.status === 'waiting_verification'
            ? t('Free check complete. Choose below when you are ready to verify models.', '免费检查已完成，可在下方继续验证模型。')
            : activeJob?.status === 'failed'
              ? discovery
                ? t('Key saved. The catalog lookup did not finish.', '密钥已保存，目录查询未完成。')
                : t('Key saved, but initial verification did not complete.', '密钥已保存，但首次验证未能完成。')
              : format('Discovered {0} models · {1} ready', [activeJob?.discovered_count ?? 0, activeJob?.ready_count ?? 0])
      : t('Paste your API key to connect.', '粘贴 API 密钥即可接入。');

  const canSubmitKey = !busy && !uncertain && Boolean(organization) && Boolean(key.trim()) && Boolean(name.trim()) && Boolean(base.trim());

  return (
    <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}>
      <DialogContent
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
                  onChange={event => setKey(event.target.value)}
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
                          {action === 'discover_only' ? t('Free price lookup','免费查价') : action === 'verify_only' ? t('Verify only','仅试通') : t('Verify and publish','试通并发布')} <ChevronDown className="size-4" />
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
                  <p>{t('Only models with verified costs and bounded usage are tested. To pick specific models, connect and check prices first.', '只试测已核价且用量可控的模型。想指定模型，请先选“接入并查价”。')}</p>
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
                  <ul className="list-disc space-y-1 pl-4 text-xs leading-relaxed text-muted-foreground">
                    <li>
                      {t(
                        'Checks official pricing first; only models with verified rates and verifiable upstream token limits are tested.',
                        '先核对官方报价，仅对有核实价格且可约束用量的模型执行验证。',
                      )}
                    </li>
                    <li>
                      {t(
                        'Initial selling prices apply only to verified models in the matching platform currency with no existing selling price (0% markup by default), block below-cost conflicts, never grant access to all customers, and record an audit trail.',
                        '标准售价仅适用于本次验证通过、币种与平台一致且尚无现行售价的模型（默认按核定采购价发布），自动阻断低于成本冲突，不向全体客户自动授权，并保留审计记录。',
                      )}
                    </li>
                  </ul>
                  <div className="space-y-2">
                    {connectionBudget(busy, false)}
                    {action !== 'discover_only' && <>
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
                      onChange={event => { setBase(event.target.value); resetBudget(); }}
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
                    ? t('No duplicate key was created. Open the Provider page to review models and status.', '未创建重复密钥。请前往供应商页面查看模型与状态。')
                    : t('This existing key is currently paused and was not automatically re-enabled.', '该已有密钥当前处于暂停状态，未自动恢复启用。')}
                </p>
              ) : activeJob ? (
                <div className="space-y-1.5">
                  <p className="font-medium">
                    {format('Discovered {0} · priced {1} · live-verified {2} · ready {3}', [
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
                  {reviewFirst && (activeJob.status === 'waiting_verification' || activeJob.status === 'failed') && connectionBudget(busy, false)}
                  {!reviewFirst && (activeJob.status === 'waiting_verification' || activeJob.status === 'failed') && (
                    <div className="space-y-2.5 border-t border-border/60 pt-2.5">
                      <div className="space-y-1 text-xs leading-relaxed text-muted-foreground">
                        {connectionBudget(busy, false)}
                        <Label htmlFor="retry-cap">{t('Verification limit (max 0.10)', '本次验证上限（最高 0.10）')}</Label>
                        <Input id="retry-cap" disabled={busy} inputMode="decimal" value={probeCapInput} onChange={event=>setProbeCapInput(event.target.value)}/>
                        <p>{format('Platform pays verification cost, up to {0} this run.', [capDisplay])}</p>
                        <p>
                          {t(
                            'Use direct provider rates or the OpenRouter reference for other channels. New prices start at cost. Existing prices and access stay unchanged. Review models without a reliable quote separately.',
                            '直连按厂商报价，其他渠道参考 OpenRouter。初始售价等于成本。已有售价和客户权限不变。没有可靠报价的模型等你确认。',
                          )}
                        </p>
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <Button
                          type="button"
                          size="sm"
                          disabled={busy}
                          onClick={() => void continueVerification(true)}
                        >
                          {busy && pendingMode === 'verify_and_publish'
                            ? t('Starting verification…', '正在启动验证…')
                            : activeJob.status === 'failed'
                              ? t('Retry & publish prices', '重试并发布售价')
                              : t('Verify & publish prices', '验证并发布售价')}
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          disabled={busy}
                          onClick={() => void continueVerification(false)}
                        >
                          {busy && pendingMode === 'verify_only'
                            ? t('Starting verification…', '正在启动验证…')
                            : t('Verify only', '仅验证，不发布售价')}
                        </Button>
                      </div>
                    </div>
                  )}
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
              <Button variant={!reviewFirst && !result.deduplicated && (activeJob?.status === 'waiting_verification' || activeJob?.status === 'failed') ? 'outline' : 'default'} asChild>
                <Link to={nextHref} onClick={onClose}>
                  {jobDone ? t('Review models and costs', '查看模型与成本') : t('Open Provider', '查看供应商')}
                </Link>
              </Button>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
