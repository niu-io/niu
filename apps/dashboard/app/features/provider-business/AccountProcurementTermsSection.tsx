import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { IconCheck, IconFileText } from '@tabler/icons-react';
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
import { useLocale as useUILocale, type Locale } from '@/shell/ui-locale';
import { formatCreatedStamp, formatKeyIdentity } from '@/features/providers/components/key-display';
import { formatDiscoveryTimestamp } from '@/features/providers/components/ProviderDiscoveryDialog';
import { useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import { formatFinancialMoney, money } from '@/lib/money';
import {
  listCommercialSellingPolicies,
  listProviderProcurementTerms,
  type CommercialSellingPolicyRecord,
  type ProviderCostReconciliation,
  type ProviderKeyAccount,
  type ProviderProcurementTermsListResponse,
  type ProviderProcurementTermsRecord,
} from '@/features/providers/api';
import {
  ProcurementTermsDialog,
  StandaloneSellingAuthorizationDialog,
} from './ProcurementTermsDialog';
import {
  hasCollidingKeySuffix,
  isAwaitingOfficialReferenceModel,
  isMissingProcurementAgreementModel,
} from './agreement-scope';
import { resolveKeyAgreementReadback } from './key-agreement-readback';

function formatMinimumAmount(
  nanos: number,
  currency: string,
  locale: Locale,
): string {
  const whole = nanos / 1_000_000_000;
  const formatted = Number.isInteger(whole)
    ? whole.toLocaleString(locale === 'zh-CN' ? 'zh-CN' : 'en-US')
    : whole.toLocaleString(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
        maximumFractionDigits: 2,
      });
  if (currency === 'USD') {
    return locale === 'zh-CN' ? `${formatted} 美元` : `$${formatted}`;
  }
  if (currency === 'CNY') {
    return locale === 'zh-CN' ? `${formatted} 元` : `CNY ${formatted}`;
  }
  if (currency === 'EUR') {
    return locale === 'zh-CN' ? `${formatted} 欧元` : `€${formatted}`;
  }
  return `${currency} ${formatted}`;
}

function formatContractDateInZone(
  isoString: string,
  timeZone: string | null | undefined,
  locale: Locale,
  options?: { inclusiveExclusiveEnd?: boolean },
): string | null {
  const rawMs = Date.parse(isoString);
  if (!Number.isFinite(rawMs)) return null;
  const tz = timeZone && timeZone.trim() ? timeZone.trim() : 'UTC';
  const target = new Date(options?.inclusiveExclusiveEnd ? rawMs - 1000 : rawMs);
  const partsOf = (dt: Date) => {
    try {
      const parts = new Intl.DateTimeFormat(locale, {
        timeZone: tz,
        numberingSystem: 'latn',
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        hour12: false,
      }).formatToParts(dt);
      const get = (type: string) => Number(parts.find(p => p.type === type)?.value ?? 0);
      return {
        year: get('year'),
        month: get('month'),
        day: get('day'),
        hour: get('hour') % 24,
        minute: get('minute'),
        second: get('second'),
      };
    } catch {
      return {
        year: dt.getUTCFullYear(),
        month: dt.getUTCMonth() + 1,
        day: dt.getUTCDate(),
        hour: dt.getUTCHours(),
        minute: dt.getUTCMinutes(),
        second: dt.getUTCSeconds(),
      };
    }
  };

  // AK1 .102 (273): Show whole calendar dates ONLY for complete day boundaries
  // (`00:00:00` in the contract timezone, or inclusive end `23:59:59`).
  // For partial-day boundaries, display exact adjacent instant in the SAME contract timezone.
  const rawParts = partsOf(new Date(rawMs));
  const isWholeDayBoundary =
    rawParts.hour === 0 && rawParts.minute === 0 && rawParts.second === 0;
  const displayParts = partsOf(target);

  if (isWholeDayBoundary) {
    if (locale === 'zh-CN') {
      return `${displayParts.year} 年 ${displayParts.month} 月 ${displayParts.day} 日`;
    }
    try {
      return new Intl.DateTimeFormat(locale, {
        timeZone: tz,
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      }).format(target);
    } catch {
      return `${displayParts.year}-${String(displayParts.month).padStart(2, '0')}-${String(displayParts.day).padStart(2, '0')}`;
    }
  }

  const hh = String(displayParts.hour).padStart(2, '0');
  const mm = String(displayParts.minute).padStart(2, '0');
  if (locale === 'zh-CN') {
    return `${displayParts.year} 年 ${displayParts.month} 月 ${displayParts.day} 日 ${hh}:${mm}`;
  }
  try {
    return new Intl.DateTimeFormat(locale, {
      timeZone: tz,
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(target);
  } catch {
    return `${displayParts.year}-${String(displayParts.month).padStart(2, '0')}-${String(displayParts.day).padStart(2, '0')} ${hh}:${mm}`;
  }
}

function formatBoundedFuturePeriod(term: ProviderProcurementTermsRecord, locale: Locale): string {
  const rb = term.parsed_summary?.readback as Record<string, unknown> | undefined;
  const pZh = typeof rb?.period_label_zh === 'string' ? rb.period_label_zh : null;
  const pEn = typeof rb?.period_label_en === 'string' ? rb.period_label_en : null;
  if (locale === 'zh-CN' && pZh) return pZh;
  if (locale !== 'zh-CN' && pEn) return pEn;
  const tz = term.source_timezone || 'UTC';
  const start = formatContractDateInZone(term.effective_from, tz, locale) || term.effective_from;
  if (term.effective_until) {
    const end = formatContractDateInZone(term.effective_until, tz, locale, {
      inclusiveExclusiveEnd: true,
    });
    if (end) return `${start} – ${end}`;
  }
  return start;
}

function describeSavedDraft(
  draft: ProviderProcurementTermsRecord,
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): { title: string; summary: string; actionLabel: string } {
  const summaryObj = (draft.parsed_summary ?? {}) as Record<string, unknown>;
  const rb = (summaryObj.readback ?? {}) as Record<string, unknown>;
  const mm = (rb.monthly_minimum ?? null) as Record<string, unknown> | null;
  const isThresholdMismatch = Boolean(mm?.threshold_charge_mismatch);
  const missingFacts = Array.isArray(summaryObj.missing_facts)
    ? (summaryObj.missing_facts as Array<Record<string, unknown>>)
    : [];
  const firstFact = missingFacts[0];
  const factText =
    locale === 'zh-CN'
      ? (typeof firstFact?.message_zh === 'string' ? firstFact.message_zh : null)
      : (typeof firstFact?.message_en === 'string' ? firstFact.message_en : null);

  if (isThresholdMismatch && mm) {
    const rateLabel =
      locale === 'zh-CN' && typeof rb.zhe_label_zh === 'string'
        ? `按${rb.zhe_label_zh}计算`
        : typeof rb.payable_percent === 'string'
          ? format('{0}% of official list', [rb.payable_percent])
          : t('Draft rate', '草稿费率');
    const thAmt = typeof mm.amount_display === 'string' ? mm.amount_display : '';
    const thCcy = typeof mm.currency === 'string' ? mm.currency : draft.currency;
    const chAmt = typeof mm.charge_amount_display === 'string' ? mm.charge_amount_display : '';
    const chCcy = typeof mm.charge_currency === 'string' ? mm.charge_currency : thCcy;
    const fmt = (amt: string, ccy: string) =>
      ccy === 'USD'
        ? locale === 'zh-CN'
          ? `${amt} 美元`
          : `$${amt}`
        : ccy === 'CNY'
          ? locale === 'zh-CN'
            ? `${amt} 元`
            : `CNY ${amt}`
          : `${ccy} ${amt}`;
    const summary =
      thAmt && chAmt
        ? locale === 'zh-CN'
          ? `${rateLabel}，每月不足 ${fmt(thAmt, thCcy)}收取 ${fmt(chAmt, chCcy)}。`
          : format('{0}; below {1}/mo charged {2}.', [
              rateLabel,
              fmt(thAmt, thCcy),
              fmt(chAmt, chCcy),
            ])
        : draft.clause_text;
    return {
      title: t('Draft saved', '草稿已保存'),
      summary,
      actionLabel: t('View draft', '查看草稿'),
    };
  }

  const dimRates = Array.isArray(rb.dimension_rates)
    ? (rb.dimension_rates as Array<Record<string, unknown>>)
    : [];
  if (dimRates.length > 0) {
    return {
      title: t('Draft saved', '草稿已保存'),
      summary: draft.clause_text,
      actionLabel: t('View draft', '查看草稿'),
    };
  }
  const rebate = (rb.rebate_hint ?? null) as Record<string, unknown> | null;
  if (rebate || typeof rb.non_binding_kind === 'string') {
    return {
      title: t('Draft saved', '草稿已保存'),
      summary: draft.clause_text,
      actionLabel: t('View draft', '查看草稿'),
    };
  }

  return {
    title: t('New agreement saved as draft', '新约定已存为草稿'),
    summary: factText || draft.clause_text,
    actionLabel: t('Continue editing', '继续填写'),
  };
}

function formatBpsZheZh(bps: number): string | null {
  if (bps < 100 || bps >= 10000) return null;
  const digits = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
  if (bps % 1000 === 0) {
    const d = bps / 1000;
    return d === 2 ? '两折' : `${digits[d]}折`;
  }
  if (bps % 100 === 0) {
    const tens = Math.floor(bps / 1000);
    const ones = Math.floor((bps % 1000) / 100);
    if (tens === 0) return `0.${ones}折`;
    return `${digits[tens]}${digits[ones]}折`;
  }
  const whole = Math.floor(bps / 1000);
  const rem = String(bps % 1000).padStart(3, '0').replace(/0+$/, '');
  return `${whole}.${rem}折`;
}

function formatTermBasis(
  term: ProviderProcurementTermsRecord,
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  if (term.basis_kind === 'discount_off_official' && term.discount_bps != null) {
    if (locale === 'zh-CN') {
      const zhe = formatBpsZheZh(term.discount_bps);
      if (zhe) return `官方价${zhe}`;
    }
    const pct = Number((term.discount_bps / 100).toFixed(2));
    return format('{0}% of official list', [pct]);
  }
  if (term.basis_kind === 'official_list') {
    return t('Official list price', '厂商官方价');
  }
  if (
    (term.basis_kind === 'fixed_net_rate' || term.basis_kind === 'internal_operating') &&
    term.fixed_prompt_rate != null &&
    term.fixed_completion_rate != null
  ) {
    if (term.fixed_prompt_rate === 0 && term.fixed_completion_rate === 0) {
      return t('Zero upstream fee', '免收上游费用');
    }
    // AQ1 313–315: Always label procurement unit rates with currency, direction (input/output), and unit (/ 1M tokens).
    const pText = money(String(term.fixed_prompt_rate), term.currency);
    const cText = money(String(term.fixed_completion_rate), term.currency);
    return format('Input {0} · Output {1} / 1M tokens', [pText, cText]);
  }
  return t('Agreed terms', '已约定条款');
}

function formatScopeLabel(
  scope: Record<string, unknown>,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): string {
  const kind = typeof scope.kind === 'string' ? scope.kind : '';
  if (kind === 'standard_text') return t('Standard text models', '标准文本模型');
  if (kind === 'models' && Array.isArray(scope.models)) {
    const models = scope.models.filter((m): m is string => typeof m === 'string');
    if (models.length === 1) return models[0];
    if (models.length > 1) return format('{0} models', [models.length]);
  }
  if (kind === 'family' && Array.isArray(scope.families)) {
    const fams = scope.families.filter((f): f is string => typeof f === 'string');
    if (fams.length > 0) return fams.join(', ');
  }
  return t('Covered account models', '当前账户覆盖模型');
}

function matchesKeyAccount(term: ProviderProcurementTermsRecord, key: ProviderKeyAccount): boolean {
  if (term.account_scope_key.startsWith('acct:')) {
    return true;
  }
  const exactPrefix = `vendor:${key.vendor_id}:`;
  return term.account_scope_key.startsWith(exactPrefix);
}

function formatKeyRowParts(
  key: ProviderKeyAccount,
  locale: Locale,
  t: (en: string, zh?: string) => string,
  format: (en: string, values: ReadonlyArray<string | number>) => string,
): { title: string; addedLine: string | null } {
  const title =
    typeof key.key_ordinal === 'number' && key.key_ordinal > 0
      ? formatKeyIdentity(
          {
            has_credential: true,
            key_ordinal: key.key_ordinal,
            credential_hint: key.credential_hint,
          },
          locale,
          key.key_ordinal,
        )
      : key.credential_hint || t('API key', 'API 密钥');
  const added = formatCreatedStamp(key.created_at ?? null, locale);
  return {
    title,
    addedLine: added ? format('Added {0}', [added]) : null,
  };
}

export default function AccountProcurementTermsSection({
  token,
  providerId,
  providerSlugOrId,
  providerName,
  costReconciliations = [],
  sectionPart = 'all',
  onReconcileQueued,
}: {
  token: string;
  providerId: string;
  providerSlugOrId: string;
  providerName: string;
  costReconciliations?: ProviderCostReconciliation[];
  sectionPart?: 'all' | 'alerts' | 'agreements';
  onReconcileQueued?: () => void;
}) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const [searchParams, setSearchParams] = useSearchParams();
  const [termsPayload, setTermsPayload] = useState<ProviderProcurementTermsListResponse | null>(null);
  const [policies, setPolicies] = useState<CommercialSellingPolicyRecord[]>([]);
  const [loadError, setLoadError] = useState('');
  const [banner, setBanner] = useState('');

  const [termsDialogOpen, setTermsDialogOpen] = useState(false);
  const [termsTargetKey, setTermsTargetKey] = useState<{
    key: ProviderKeyAccount;
    existingLabel: string | null;
    initialClauseText?: string | null;
  } | null>(null);
  const [inspectTerm, setInspectTerm] = useState<{
    title: string;
    term: ProviderProcurementTermsRecord;
  } | null>(null);
  const [reconcileDetailOpen, setReconcileDetailOpen] = useState(false);
  const termsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [sellingDialogOpen, setSellingDialogOpen] = useState(false);
  const sellingTriggerRef = useRef<HTMLButtonElement | null>(null);

  const loadData = useCallback(
    async (signal?: AbortSignal) => {
      if (!token || !providerId) return;
      try {
        const [termsRes, policiesRes] = await Promise.all([
          listProviderProcurementTerms(token, providerId, signal),
          listCommercialSellingPolicies(token, signal),
        ]);
        if (signal?.aborted) return;
        setTermsPayload(termsRes);
        const policyRows = Array.isArray(policiesRes?.data) ? policiesRes.data : [];
        setPolicies(
          policyRows.filter(
            p => p.status === 'active' && (!p.provider_id || p.provider_id === providerId),
          ),
        );
        setLoadError('');
      } catch (err) {
        if (signal?.aborted) return;
        setLoadError(
          err instanceof Error
            ? uiT(err.message)
            : uiT('Could not load procurement terms.', '暂时无法加载采购条款。'),
        );
      }
    },
    [providerId, token, uiT],
  );

  useEffect(() => {
    const controller = new AbortController();
    void loadData(controller.signal);
    return () => controller.abort();
  }, [loadData]);

  // .77: Honor `?open=terms` or `?open=selling` directly without requiring a second click.
  const openParam = searchParams.get('open');
  useEffect(() => {
    if (openParam === 'terms') {
      setTermsTargetKey(null);
      setTermsDialogOpen(true);
      const next = new URLSearchParams(searchParams);
      next.delete('open');
      setSearchParams(next, { replace: true });
    } else if (openParam === 'selling') {
      setSellingDialogOpen(true);
      const next = new URLSearchParams(searchParams);
      next.delete('open');
      setSearchParams(next, { replace: true });
    }
  }, [openParam, searchParams, setSearchParams]);

  const discovered = useMemo(
    () => (Array.isArray(termsPayload?.discovered_models) ? termsPayload.discovered_models : []),
    [termsPayload?.discovered_models],
  );
  const savedTerms = useMemo(
    () => (Array.isArray(termsPayload?.data) ? termsPayload.data : []),
    [termsPayload?.data],
  );
  const allKeys = useMemo(
    () =>
      Array.isArray(termsPayload?.keys)
        ? termsPayload.keys
        : Array.isArray(termsPayload?.enabled_keys)
          ? termsPayload.enabled_keys
          : [],
    [termsPayload?.enabled_keys, termsPayload?.keys],
  );
  const nowMs = Date.now();
  const activeAgreementVendorIds = useMemo(() => {
    const covered = new Set<string>();
    const activeCurrent = savedTerms.filter(t => {
      if (t.status !== 'active') return false;
      const fromMs = Date.parse(t.effective_from);
      const untilMs = t.effective_until ? Date.parse(t.effective_until) : null;
      return (
        (!Number.isFinite(fromMs) || fromMs <= nowMs) &&
        (untilMs == null || !Number.isFinite(untilMs) || untilMs > nowMs)
      );
    });
    for (const key of allKeys) {
      if (activeCurrent.some(t => matchesKeyAccount(t, key))) {
        covered.add(key.vendor_id);
      }
    }
    return covered;
  }, [allKeys, nowMs, savedTerms]);
  const awaitingOfficialRefModels = useMemo(
    () => discovered.filter(m => isAwaitingOfficialReferenceModel(m)),
    [discovered],
  );
  // BV1 (.163) + .85: Missing official quote is NEVER a missing purchase agreement!
  // Only prompt when a key genuinely lacks an active purchase agreement.
  const awaitingPricingModels = useMemo(
    () =>
      discovered.filter(
        m =>
          isMissingProcurementAgreementModel(m) &&
          !activeAgreementVendorIds.has(m.vendor_id),
      ),
    [activeAgreementVendorIds, discovered],
  );
  const pricingRequiredModels = useMemo(
    () => discovered.filter(m => m.stage === 'pricing_required'),
    [discovered],
  );
  const preparingModels = useMemo(
    () =>
      discovered.filter(
        m => m.stage === 'discovered' || m.stage === 'checking_pricing' || m.stage === 'verifying',
      ),
    [discovered],
  );
  const readyModels = useMemo(() => discovered.filter(m => m.stage === 'ready'), [discovered]);
  const pricingDueTimestamps = useMemo(
    () =>
      discovered
        .map(m => m.pricing_next_check_at)
        .filter((ts): ts is string => typeof ts === 'string' && ts.length > 0),
    [discovered],
  );

  // Q1 168–171 / O1 / BV1 (.163): keep status updated in place while newly authorized models
  // or scheduled official-price checks reconcile in the background.
  useScheduledDueRefresh({
    dueTimestamps: pricingDueTimestamps,
    hasActiveWork: preparingModels.length > 0 || awaitingOfficialRefModels.length > 0,
    enabled: Boolean(token && providerId),
    onRefresh: useCallback(() => {
      void loadData();
    }, [loadData]),
  });

  const awaitingNames = Array.from(
    new Set(awaitingPricingModels.map(m => m.display_name || m.canonical_model_id)),
  );
  const pricingReqNames = Array.from(
    new Set(pricingRequiredModels.map(m => m.display_name || m.canonical_model_id)),
  );
  const preparingNames = Array.from(
    new Set(preparingModels.map(m => m.display_name || m.canonical_model_id)),
  );
  const pendingReconciliationTotal = costReconciliations.reduce(
    (sum, item) => sum + (item.affected_requests || 0),
    0,
  );

  // Separate currently active terms vs scheduled future terms (AF1 254 / AH1 265),
  // ALWAYS ordered chronologically ascending (e.g. Jan–Mar before Apr resumption!).
  const scheduledFutureTerms = useMemo(
    () =>
      savedTerms
        .filter(t => t.status === 'active' && Date.parse(t.effective_from) > nowMs)
        .sort((a, b) => Date.parse(a.effective_from) - Date.parse(b.effective_from)),
    [nowMs, savedTerms],
  );
  const monthlyReconciliations = useMemo(
    () =>
      Array.isArray(termsPayload?.monthly_minimum_reconciliations)
        ? termsPayload.monthly_minimum_reconciliations
        : [],
    [termsPayload?.monthly_minimum_reconciliations],
  );

  const showAlerts = sectionPart === 'all' || sectionPart === 'alerts';
  const showAgreements = sectionPart === 'all' || sectionPart === 'agreements';

  const showSection =
    (showAlerts &&
      (awaitingPricingModels.length > 0 ||
        pricingRequiredModels.length > 0 ||
        preparingModels.length > 0 ||
        costReconciliations.length > 0)) ||
    (showAgreements && (savedTerms.length > 0 || allKeys.length > 0 || policies.length > 0)) ||
    termsDialogOpen ||
    sellingDialogOpen;

  if (!showSection && !loadError) return null;

  return (
    <section
      className="space-y-4"
      aria-label={
        sectionPart === 'alerts'
          ? uiT('Purchase cost status', '采购成本状态')
          : uiT('Account procurement terms', '账户采购条款')
      }
    >
      {banner && (
        <div role="status" className="flex items-center gap-2 text-sm text-foreground">
          <span
            className="flex size-5 shrink-0 items-center justify-center rounded-full border border-emerald-600/40 text-emerald-700 dark:border-emerald-400/40 dark:text-emerald-400"
            aria-hidden="true"
          >
            <IconCheck size={13} />
          </span>
          <span className="min-w-0 break-words">{banner}</span>
        </div>
      )}

      {loadError && showAlerts && (
        <Alert variant="destructive">
          <AlertDescription>{loadError}</AlertDescription>
        </Alert>
      )}

      {/* Z1 .86 / AD1 247–248: Historical cross-key cost reconciliation notice (read-only) */}
      {showAlerts && costReconciliations.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {uiF('{0} purchase costs pending review', [pendingReconciliationTotal])}
            </p>
            <p className="text-xs text-muted-foreground break-words">
              {uiT(
                'Excluded from confirmed payable totals and margin until reconciled. Customer bills remain unchanged.',
                '核对完成前暂不计入已确认应付和毛利，客户账单保持不变。',
              )}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start sm:self-center"
            onClick={event => {
              termsTriggerRef.current = event.currentTarget;
              setReconcileDetailOpen(true);
            }}
          >
            {uiT('View details', '查看明细')}
          </Button>
        </div>
      )}

      {/* W1 207 / N1 150 / AC1 .90 (246): Models needing purchase price agreement.
          When per-key agreement rows are already shown on this page (`showAgreements && allKeys.length > 0`),
          each awaiting key row already owns its exact single-target "Add purchase price" action — never
          duplicate the button at the group header or force picking a key when only one key lacks terms. */}
      {showAlerts && awaitingPricingModels.length > 0 && !(showAgreements && allKeys.length > 0) && (() => {
        const awaitingVendorIds = Array.from(
          new Set(awaitingPricingModels.map(m => m.vendor_id)),
        );
        const singleAwaitingKey =
          awaitingVendorIds.length === 1
            ? allKeys.find(k => k.vendor_id === awaitingVendorIds[0]) ?? null
            : null;
        return (
          <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
            <div className="min-w-0 flex-1 space-y-0.5">
              <p className="text-sm font-medium text-foreground">
                {readyModels.length > 0
                  ? uiT(
                      'Existing models remain available · Purchase price needed for new models',
                      '现有模型可正常使用 · 新增模型待补充采购价',
                    )
                  : uiT('Purchase price needed', '缺少采购价')}
              </p>
              <p className="text-xs text-muted-foreground break-words">
                {awaitingNames.length === 1
                  ? uiF('{0} is waiting for your account procurement terms before verification.', [
                      awaitingNames[0],
                    ])
                  : uiF('{0} models are waiting for account procurement terms: {1}', [
                      awaitingNames.length,
                      awaitingNames.slice(0, 3).join(', '),
                    ])}
              </p>
            </div>
            {singleAwaitingKey ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="self-start sm:self-center"
                onClick={event => {
                  termsTriggerRef.current = event.currentTarget;
                  setTermsTargetKey({ key: singleAwaitingKey, existingLabel: null });
                  setTermsDialogOpen(true);
                }}
              >
                {uiT('Add purchase price', '补充采购价')}
              </Button>
            ) : awaitingVendorIds.length === 0 ? null : (
              <Button asChild variant="outline" size="sm" className="self-start sm:self-center">
                <Link to={`/admin/providers/${encodeURIComponent(providerSlugOrId)}?tab=usage`}>
                  {uiT('Review keys', '查看密钥')}
                </Link>
              </Button>
            )}
          </div>
        );
      })()}

      {/* W1 212 / R1 172–179: Purchase price saved, selling authorization needed */}
      {showAlerts && pricingRequiredModels.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {uiT('Purchase price saved · Authorization needed', '采购价已保存 · 待授权使用')}
            </p>
            <p className="text-xs text-muted-foreground break-words">
              {pricingReqNames.length === 1
                ? uiF('{0} has verified procurement terms and needs one workspace or standard selling authorization.', [
                    pricingReqNames[0],
                  ])
                : uiF('{0} models have verified procurement terms and need selling authorization.', [
                    pricingReqNames.length,
                  ])}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start sm:self-center"
            onClick={event => {
              sellingTriggerRef.current = event.currentTarget;
              setSellingDialogOpen(true);
            }}
          >
            {uiT('Review proposal', '查看方案')}
          </Button>
        </div>
      )}

      {/* Q1 168–171: In-place reconciliation progress */}
      {showAlerts && preparingModels.length > 0 && (
        <div className="flex flex-col gap-3 rounded-xl border border-border bg-card px-4 py-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-sm font-medium text-foreground">
              {readyModels.length > 0
                ? uiF('{0} ready · verifying {1}', [
                    readyModels.length,
                    preparingNames.length === 1 ? preparingNames[0] : `${preparingNames.length}`,
                  ])
                : preparingNames.length === 1
                  ? uiF('Verifying {0}', [preparingNames[0]])
                  : uiF('Verifying {0} models', [preparingNames.length])}
            </p>
            <p className="text-xs text-muted-foreground">
              {uiT(
                'You can leave this page. Status updates automatically when verification finishes.',
                '您可以随时离开此页，后台完成核验后会自动更新状态。',
              )}
            </p>
          </div>
          <Button asChild variant="outline" size="sm" className="self-start sm:self-center">
            <Link to={`/admin/models?provider=${encodeURIComponent(providerSlugOrId)}`}>
              {uiT('View models', '查看模型')}
            </Link>
          </Button>
        </div>
      )}

      {/* AC1 .90/.94 (243–246) + AF1 254 + AK1 .102 (273–275): Per-key persisted-ordinal procurement agreements */}
      {showAgreements && allKeys.length > 0 && (
        <div className="space-y-2">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h3 className="text-sm font-semibold text-foreground">
              {uiT('Purchase agreements', '采购约定')}
            </h3>
            {savedTerms.some(t => t.status === 'active') && (
              <p className="text-xs text-muted-foreground">
                {uiF('Settled in contract time ({0})', [
                  savedTerms.find(t => t.status === 'active')?.source_timezone || 'UTC',
                ])}
              </p>
            )}
          </div>
          <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
            {(() => {
              // AK1 .102 (273): Group keys that share a verified account-level agreement (`acct:*`)
              // so account-level terms are shown ONCE while preserving related key cues.
              const groups: Array<{
                groupKey: string;
                primaryKey: ProviderKeyAccount;
                memberKeys: ProviderKeyAccount[];
                terms: ProviderProcurementTermsRecord[];
              }> = [];
              const sharedAcctMap = new Map<string, number>();
              for (const key of allKeys) {
                const keyTerms = savedTerms.filter(t => matchesKeyAccount(t, key));
                const sharedAcct = keyTerms.find(t => t.account_scope_key.startsWith('acct:'))?.account_scope_key;
                if (sharedAcct) {
                  const existingIdx = sharedAcctMap.get(sharedAcct);
                  if (existingIdx !== undefined) {
                    groups[existingIdx].memberKeys.push(key);
                    continue;
                  }
                  sharedAcctMap.set(sharedAcct, groups.length);
                  groups.push({
                    groupKey: sharedAcct,
                    primaryKey: key,
                    memberKeys: [key],
                    terms: savedTerms.filter(t => t.account_scope_key === sharedAcct),
                  });
                } else {
                  groups.push({
                    groupKey: key.vendor_id,
                    primaryKey: key,
                    memberKeys: [key],
                    terms: keyTerms.filter(t => t.account_scope_key.startsWith(`vendor:${key.vendor_id}:`)),
                  });
                }
              }
              return groups.map(({ groupKey, primaryKey: key, memberKeys, terms: keyTerms }) => {
              const currentTerm =
                keyTerms.find(
                  t => t.status === 'active' && Date.parse(t.effective_from) <= nowMs,
                ) ?? null;
              const futureTerms = keyTerms
                .filter(t => t.status === 'active' && Date.parse(t.effective_from) > nowMs)
                .sort((a, b) => Date.parse(a.effective_from) - Date.parse(b.effective_from));
              const draftTerm = keyTerms.find(t => t.status === 'draft') ?? null;
              const basisLabel = currentTerm ? formatTermBasis(currentTerm, locale, uiT, uiF) : null;
              const { title: singleRowTitle, addedLine } = formatKeyRowParts(key, locale, uiT, uiF);
              const rowTitle =
                memberKeys.length > 1
                  ? memberKeys.map(mk => formatKeyRowParts(mk, locale, uiT, uiF).title).join(' · ')
                  : singleRowTitle;
              const isPaused = memberKeys.every(mk => mk.enabled === false);
              const refStatus =
                typeof currentTerm?.parsed_summary?.reference_status === 'string'
                  ? currentTerm.parsed_summary.reference_status
                  : null;
              const currentEndLabel = currentTerm?.effective_until
                ? formatContractDateInZone(
                    currentTerm.effective_until,
                    currentTerm.source_timezone || 'UTC',
                    locale,
                    { inclusiveExclusiveEnd: true },
                  )
                : null;
              const currentMinLabel =
                currentTerm?.monthly_minimum_spend_nanos != null &&
                currentTerm.monthly_minimum_spend_nanos > 0
                  ? formatMinimumAmount(
                      currentTerm.monthly_minimum_spend_nanos,
                      currentTerm.monthly_minimum_currency || currentTerm.currency,
                      locale,
                    )
                  : null;
              const draftInfo = draftTerm
                ? describeSavedDraft(draftTerm, locale, uiT, uiF)
                : null;
              const keyMinReconciliations = monthlyReconciliations.filter(r =>
                groupKey.startsWith('acct:')
                  ? r.account_scope_key === groupKey
                  : r.account_scope_key.startsWith(`vendor:${key.vendor_id}:`),
              );
              const keyReadback = resolveKeyAgreementReadback({
                termsResponse: termsPayload,
                vendorId: key.vendor_id,
                credentialVersion: key.credential_version,
                locale,
                nowMs,
              });
              const showAddedForCollision = hasCollidingKeySuffix(key.credential_hint, allKeys);
              const liveAgreementProgressSuffix =
                !isPaused && currentTerm
                  ? keyReadback.readinessFact === 'awaiting_official_reference' ||
                    (refStatus === 'official_reference_pending_background' &&
                      keyReadback.readinessFact !== 'ready' &&
                      keyReadback.readinessFact !== 'checking_pricing' &&
                      keyReadback.readinessFact !== 'verifying')
                    ? uiT('Awaiting official list price', '等待官方报价')
                    : keyReadback.readinessFact === 'checking_pricing'
                      ? uiT('Checking pricing', '正在核对报价')
                      : keyReadback.readinessFact === 'verifying'
                        ? uiT('Verifying models', '正在验证模型')
                        : null
                  : null;
              return (
                <li
                  key={groupKey}
                  className="divide-y divide-border text-sm"
                >
                  <div className="flex flex-col gap-3 px-4 py-3.5 sm:flex-row sm:items-start sm:justify-between">
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <IconFileText
                          size={15}
                          className="shrink-0 text-muted-foreground"
                          aria-hidden="true"
                        />
                        <span className="font-medium text-foreground break-words">{rowTitle}</span>
                        {isPaused && (
                          <Badge variant="outline">{uiT('Paused', '已暂停')}</Badge>
                        )}
                      </div>
                      {memberKeys.length === 1 && showAddedForCollision && addedLine && (
                        <p className="text-xs text-muted-foreground break-words">{addedLine}</p>
                      )}
                      <p className="text-xs text-muted-foreground break-words">
                        {basisLabel
                          ? liveAgreementProgressSuffix
                            ? `${basisLabel} · ${liveAgreementProgressSuffix}`
                            : basisLabel
                          : uiT('No purchase agreement yet', '暂未设置采购约定')}
                        {currentEndLabel
                          ? ` · ${uiF('Applies through {0}', [currentEndLabel])}`
                          : ''}
                      </p>
                      {currentMinLabel && (
                        <p className="text-xs text-muted-foreground break-words">
                          {uiF('Account monthly minimum: {0}', [currentMinLabel])}
                        </p>
                      )}
                      {draftInfo && (
                        <p className="text-xs text-muted-foreground">
                          {uiT('New agreement is not yet in effect.', '新约定尚未生效。')}
                        </p>
                      )}
                      {futureTerms.map((ft, ftIdx) => {
                        const periodText = formatBoundedFuturePeriod(ft, locale);
                        const ftBasis = formatTermBasis(ft, locale, uiT, uiF);
                        const ftMin =
                          ft.monthly_minimum_spend_nanos != null &&
                          ft.monthly_minimum_spend_nanos > 0
                            ? formatMinimumAmount(
                                ft.monthly_minimum_spend_nanos,
                                ft.monthly_minimum_currency || ft.currency,
                                locale,
                              )
                            : null;
                        const isBaselineResumption =
                          !ft.effective_until &&
                          (ftIdx > 0 || Boolean(currentTerm?.effective_until));
                        return (
                          <div key={ft.id} className="space-y-0.5 pt-1">
                            <p className="text-xs font-medium text-foreground break-words">
                              {ft.effective_until
                                ? `${periodText} · ${ftBasis}`
                                : isBaselineResumption
                                  ? uiF('Resumes {0} on {1}', [ftBasis, periodText])
                                  : uiF('{0} starting {1}', [ftBasis, periodText])}
                            </p>
                            {!ft.effective_until && (
                              <p className="text-xs text-muted-foreground">
                                {uiT('Switches automatically when due', '到期自动切换')}
                              </p>
                            )}
                            {ftMin && (
                              <p className="text-xs text-muted-foreground break-words">
                                {uiF('Account monthly minimum: {0}', [ftMin])}
                              </p>
                            )}
                          </div>
                        );
                      })}
                      {keyMinReconciliations.map(rec => {
                        const spendNanos = Number(rec.eligible_discounted_spend_nanos || 0);
                        const shortfallNanos =
                          rec.shortfall_nanos != null ? Number(rec.shortfall_nanos) : null;
                        const payableNanos =
                          rec.effective_payable_nanos != null
                            ? Number(rec.effective_payable_nanos)
                            : null;
                        const spendLabel = formatMinimumAmount(spendNanos, rec.currency, locale);
                        return (
                          <p
                            key={`${rec.billing_month}:${rec.currency}`}
                            className="text-xs text-muted-foreground break-words"
                          >
                            {rec.status === 'pending_reconciliation'
                              ? uiF('{0} verified spend {1} · pending full reconciliation', [
                                  rec.billing_month,
                                  spendLabel,
                                ])
                              : rec.period_closed && shortfallNanos != null && payableNanos != null
                                ? shortfallNanos > 0
                                  ? uiF('{0} payable {1} (minimum top-up {2})', [
                                      rec.billing_month,
                                      formatMinimumAmount(payableNanos, rec.currency, locale),
                                      formatMinimumAmount(shortfallNanos, rec.currency, locale),
                                    ])
                                  : uiF('{0} payable {1} (minimum met)', [
                                      rec.billing_month,
                                      formatMinimumAmount(payableNanos, rec.currency, locale),
                                    ])
                                : rec.as_of_contract_date
                                  ? uiF('{0} discounted spend so far {1} (as of {2}, settled at month-end)', [
                                      rec.billing_month,
                                      spendLabel,
                                      rec.as_of_contract_date,
                                    ])
                                  : uiF('{0} discounted spend so far {1} (settled at month-end)', [
                                      rec.billing_month,
                                      spendLabel,
                                    ])}
                          </p>
                        );
                      })}
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      {isPaused ? (
                        currentTerm ? (
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={event => {
                              termsTriggerRef.current = event.currentTarget;
                              setInspectTerm({
                                title: addedLine ? `${rowTitle} · ${addedLine}` : rowTitle,
                                term: currentTerm,
                              });
                            }}
                          >
                            {uiT('View agreement', '查看约定')}
                          </Button>
                        ) : null
                      ) : (
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          onClick={event => {
                            termsTriggerRef.current = event.currentTarget;
                            setTermsTargetKey({
                              key,
                              existingLabel: basisLabel,
                              initialClauseText: currentTerm?.clause_text ?? null,
                            });
                            setTermsDialogOpen(true);
                          }}
                        >
                          {currentTerm
                            ? uiT('Update agreement', '更新约定')
                            : uiT('Add purchase price', '补充采购价')}
                        </Button>
                      )}
                    </div>
                  </div>
                  {/* AH1 263 & AJ1 272: Visibly distinct saved draft row with full text restore */}
                  {draftTerm && draftInfo && !isPaused && (
                    <div className="flex flex-col gap-3 bg-muted/20 px-4 py-3 sm:flex-row sm:items-center sm:justify-between">
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-medium text-foreground">{draftInfo.title}</p>
                        <p className="text-xs text-muted-foreground break-words">
                          {draftInfo.summary}
                        </p>
                      </div>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="self-start sm:self-center"
                        onClick={event => {
                          termsTriggerRef.current = event.currentTarget;
                          setTermsTargetKey({
                            key,
                            existingLabel: basisLabel,
                            initialClauseText: draftTerm.clause_text,
                          });
                          setTermsDialogOpen(true);
                        }}
                      >
                        {draftInfo.actionLabel}
                      </Button>
                    </div>
                  )}
                </li>
              );
            });
            })()}
          </ul>
        </div>
      )}

      {/* Scheduled future agreements not matched to a single listed key (AF1 254) */}
      {showAgreements && scheduledFutureTerms.length > 0 && allKeys.length === 0 && (
        <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
          {scheduledFutureTerms.map(term => {
            const effFrom = formatDiscoveryTimestamp(term.effective_from, locale, uiT);
            return (
              <li
                key={term.id}
                className="flex flex-wrap items-start justify-between gap-3 px-4 py-3 text-sm"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium text-foreground">
                      {formatTermBasis(term, locale, uiT, uiF)}
                    </span>
                    <Badge variant="outline">{uiT('Scheduled', '待生效')}</Badge>
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {formatScopeLabel(term.model_scope, uiT, uiF)}
                    {effFrom ? ` · ${effFrom}` : ''} ·{' '}
                    {uiT('Switches automatically on the effective date.', '届时自动切换。')}
                  </p>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <ProcurementTermsDialog
        open={termsDialogOpen}
        token={token}
        providerId={providerId}
        providerName={providerName}
        targetVendorId={termsTargetKey?.key.vendor_id ?? null}
        targetKeyOrdinal={termsTargetKey?.key.key_ordinal ?? null}
        targetKeyHint={termsTargetKey?.key.credential_hint ?? null}
        targetKeyCreatedAt={termsTargetKey?.key.created_at ?? null}
        targetCredentialVersion={termsTargetKey?.key.credential_version ?? null}
        existingAgreementLabel={termsTargetKey?.existingLabel ?? null}
        initialClauseText={termsTargetKey?.initialClauseText ?? null}
        onClose={() => {
          setTermsDialogOpen(false);
          setTermsTargetKey(null);
        }}
        onCloseAutoFocus={event => {
          if (!termsTriggerRef.current?.isConnected) return;
          event.preventDefault();
          termsTriggerRef.current.focus();
        }}
        onSaved={outcome => {
          setBanner(
            outcome.savedAsDraft
              ? uiT(
                  'Draft saved. Your current agreement remains unchanged.',
                  '草稿已保存，现行约定保持不变。',
                )
              : outcome.authorizedWaiver
                ? uiT(
                    'Agreement and authorization saved. Covered models are being verified automatically in the background.',
                    '采购价与授权已保存，覆盖模型正在后台自动核验并发布。',
                  )
                : uiT(
                    'Purchase price saved. Existing customer prices remain unchanged.',
                    '采购价已保存，已有客户售价保持不变。',
                  ),
          );
          void loadData();
          if (!outcome.savedAsDraft) {
            onReconcileQueued?.();
          }
        }}
      />

      {/* Read-only agreement viewer for paused keys (AC1 244) */}
      <Dialog open={Boolean(inspectTerm)} onOpenChange={open => { if (!open) setInspectTerm(null); }}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Purchase agreement', '采购约定')}</DialogTitle>
            <DialogDescription>{inspectTerm?.title ?? providerName}</DialogDescription>
          </DialogHeader>
          {inspectTerm && (
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Agreement', '当前约定')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatTermBasis(inspectTerm.term, locale, uiT, uiF)}
                </dd>
              </div>
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT('Scope', '适用范围')}</dt>
                <dd className="text-right font-medium text-foreground">
                  {formatScopeLabel(inspectTerm.term.model_scope, uiT, uiF)}
                </dd>
              </div>
              {inspectTerm.term.clause_text && (
                <div className="space-y-1 py-2.5">
                  <dt className="text-muted-foreground">{uiT('Original statement', '原始条款')}</dt>
                  <dd className="text-xs leading-relaxed text-foreground break-words">
                    {inspectTerm.term.clause_text}
                  </dd>
                </div>
              )}
            </dl>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setInspectTerm(null)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Read-only pending cost reconciliation detail dialog (Z1 .86 / AD1 248) */}
      <Dialog open={reconcileDetailOpen} onOpenChange={setReconcileDetailOpen}>
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {uiF('{0} costs pending reconciliation', [pendingReconciliationTotal])}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {uiT('Details of supplier costs currently under reconciliation.', '待核对采购成本明细。')}
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-4">
            {costReconciliations.map(item => {
              const actualParts = formatKeyRowParts(
                {
                  vendor_id: item.actual_vendor_id,
                  key_ordinal: item.actual_key_ordinal,
                  credential_version: 1,
                  credential_hint: item.actual_credential_hint,
                  created_at: item.actual_created_at,
                },
                locale,
                uiT,
                uiF,
              );
              const attrParts = formatKeyRowParts(
                {
                  vendor_id: item.attributed_vendor_id,
                  key_ordinal: item.attributed_key_ordinal,
                  credential_version: 1,
                  credential_hint: item.attributed_credential_hint,
                  created_at: item.attributed_created_at,
                },
                locale,
                uiT,
                uiF,
              );
              const actualLabel = actualParts.addedLine
                ? `${actualParts.title} · ${actualParts.addedLine}`
                : actualParts.title;
              const attrLabel = attrParts.addedLine
                ? `${attrParts.title} · ${attrParts.addedLine}`
                : attrParts.title;
              return (
                <dl
                  key={`${item.canonical_model_id}:${item.actual_vendor_id}:${item.attributed_vendor_id}`}
                  className="divide-y divide-border text-sm"
                >
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Model', '模型')}</dt>
                    <dd className="text-right font-medium text-foreground break-words">
                      {item.display_name || item.canonical_model_id}
                    </dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Actual key used', '实际使用')}</dt>
                    <dd className="text-right font-medium text-foreground">{actualLabel}</dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Quoted from key', '原报价来自')}</dt>
                    <dd className="text-right font-medium text-foreground">{attrLabel}</dd>
                  </div>
                  {item.customer_charge_currency && (
                    <div className="flex items-baseline justify-between gap-4 py-2.5">
                      <dt className="text-muted-foreground">
                        {uiT('Corresponding customer charges', '对应客户扣款')}
                      </dt>
                      <dd className="text-right font-medium tabular-nums text-foreground">
                        {formatFinancialMoney(
                          item.total_customer_charge_nanos,
                          item.customer_charge_currency,
                        )}
                      </dd>
                    </div>
                  )}
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Purchase cost', '采购成本')}</dt>
                    <dd className="text-right font-medium text-foreground">
                      {uiT('Pending review', '待核对')}
                    </dd>
                  </div>
                  <div className="flex items-baseline justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT('Customer bill', '客户账单')}</dt>
                    <dd className="text-right font-medium text-foreground">
                      {uiT('Unchanged', '保持不变')}
                    </dd>
                  </div>
                </dl>
              );
            })}
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setReconcileDetailOpen(false)}>
              {uiT('Close', '关闭')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <StandaloneSellingAuthorizationDialog
        open={sellingDialogOpen}
        token={token}
        providerId={providerId}
        providerName={providerName}
        onClose={() => setSellingDialogOpen(false)}
        onCloseAutoFocus={event => {
          if (!sellingTriggerRef.current?.isConnected) return;
          event.preventDefault();
          sellingTriggerRef.current.focus();
        }}
        onAuthorized={() => {
          setBanner(
            uiT(
              'Authorization saved. Covered models are being verified automatically in the background.',
              '授权已保存，覆盖模型正在后台自动核验并发布。',
            ),
          );
          void loadData();
          onReconcileQueued?.();
        }}
      />
    </section>
  );
}
