import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';
import {
  IconCheck,
  IconCircleDashed,
  IconRefresh,
} from '@tabler/icons-react';
import type {
  CommercialPosition,
  PlatformRegistrationQueuePage,
  RetailPriceRecord,
} from '@niu-io/sdk/admin';
import PageHeader from '@/components/PageHeader';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import type { AdminModelEntry } from '@/features/admin-models/page';
import { useActiveIncidents } from '@/features/incidents/useActiveIncidents';
import { ProcurementTermsDialog } from '@/features/provider-business/ProcurementTermsDialog';
import {
  resolveKeyAgreementReadback,
  type KeyAgreementReadinessFact,
} from '@/features/provider-business/key-agreement-readback';
import { formatAgreementShortTerm, recordToCurrentActiveAgreement } from '@/features/provider-business/agreement-conflict';
import {
  listProviderProcurementTerms,
  request,
  type ProviderConnection,
} from '@/features/providers/api';
import { formatKeyIdentity, formatShortClock } from '@/features/providers/components/key-display';
import ProviderKeyDetailDialog from '@/features/providers/components/ProviderKeyDetailDialog';
import type { ProviderDiscoverySummary } from '@/features/providers/components/ProviderDiscoveryDialog';
import type { ProviderSetup } from '@/features/providers/provider-setup';
import type { PricingHealth } from '@/features/retail-pricing/pricing-health';
import { supplyStateOf } from '@/features/retail-pricing/pricing-health';
import { formatStatementMoney } from '@/lib/money';
import { useDashboardContext } from '@/shell/dashboard-context';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { providerPathSegment } from '@/shell/provider-route';
import { useLocale } from '@/shell/ui-locale';

type ProviderSummary = ProviderSetup & {
  id: string;
  slug?: string;
  name: string;
  keys?: ProviderConnection[];
  discovery?: ProviderDiscoverySummary | null;
  procurement_terms?: {
    has_active_terms?: boolean;
    awaiting_pricing_models?: number;
  } | null;
};

type GatewayVerification = {
  gateway: string;
  account_verified?: boolean | null;
  callback_verified?: boolean;
  currency_supported?: boolean;
  checkout_enabled?: boolean;
  ready: boolean;
};

type PlatformConfigResponse = {
  data: {
    payment_gateways: { name: string; configured: boolean }[];
    verification?: {
      currency_configured: boolean;
      gateways: GatewayVerification[];
    };
  };
};

type BankConfigResponse = {
  data: {
    details: { beneficiary: string; bank: string; account: string; currency: string } | null;
  };
};

type PeriodFinanceTotals = {
  matchedAttempts: bigint;
  unresolvedAttempts: bigint;
  customerChargeNanos: bigint;
};

type OverviewSnapshot = {
  providers: ProviderSummary[] | null;
  providersError: boolean;
  models: AdminModelEntry[] | null;
  modelsError: boolean;
  todayFinance: PeriodFinanceTotals | null;
  periodFinance: PeriodFinanceTotals | null;
  financeError: boolean;
  standardPrices: (RetailPriceRecord & { pricing_health?: PricingHealth })[] | null;
  standardPricesMore: boolean;
  standardPricesError: boolean;
  unitTariffsCount: number | null;
  unitTariffsError: boolean;
  verifiedGateways: number | null;
  configuredGateways: number | null;
  bankConfigured: boolean | null;
  paymentsError: boolean;
  pendingRegistrations: number | null;
  registrationsError: boolean;
  customersCount: number | null;
  customersMore: boolean;
  customersError: boolean;
};

type MissingAgreementTarget = {
  providerId: string;
  providerName: string;
  providerHref: string;
  vendorId: string;
  key: ProviderConnection | null;
  siblings: ProviderConnection[];
  keyOrdinal: number | null;
  keyHint: string | null;
  keyCreatedAt: string | null;
  credentialVersion: number | null;
  hasVerifiedSiblingService: boolean;
};

type SavedAgreementResultItem = {
  id: string;
  providerId: string;
  providerName: string;
  vendorId: string;
  key: ProviderConnection | null;
  siblings: ProviderConnection[];
  keyOrdinal: number | null;
  keyHint: string | null;
  credentialVersion: number | null;
  hasVerifiedSiblingService: boolean;
  agreementShortTerm: string | null;
  readinessFact: KeyAgreementReadinessFact;
  hasScheduledRetry: boolean;
};

type ActionException = {
  id: string;
  title: string;
  subtitle?: string;
  detail: string;
  actionLabel: string;
  to?: string;
  agreementTarget?: MissingAgreementTarget;
  priority: number;
};

type SetupStep = {
  id: string;
  step: string;
  summary: string;
  ready: boolean;
  unavailable: boolean;
  statusLabel: string;
  actionLabel: string;
  to: string;
};

const TRANSIENT_PRICE_FEED_CODES = new Set([
  'official_pricing_unavailable',
  'pricing_feed_unavailable',
  'awaiting_official_reference_price',
  'upstream_timeout',
  'upstream_unreachable',
  'rate_limited',
  'upstream_rate_limited',
  'transient_error',
]);

function sumCommercialPosition(position: CommercialPosition | null): PeriodFinanceTotals | null {
  if (!position || !Array.isArray(position.data)) return null;
  let matchedAttempts = 0n;
  let unresolvedAttempts = 0n;
  let customerChargeNanos = 0n;
  for (const row of position.data) {
    matchedAttempts += BigInt(row.matched_attempts || '0');
    unresolvedAttempts += BigInt(row.unresolved_attempts || '0');
    if (row.customer_charge_nanos != null) {
      customerChargeNanos += BigInt(row.customer_charge_nanos);
    }
  }
  return { matchedAttempts, unresolvedAttempts, customerChargeNanos };
}

function localTodayWindow(): { from: string; until: string; thirtyDayFrom: string } {
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0);
  const thirtyDaysAgo = new Date(now.getTime() - 30 * 24 * 60 * 60 * 1000);
  return {
    from: startOfToday.toISOString(),
    until: now.toISOString(),
    thirtyDayFrom: thirtyDaysAgo.toISOString(),
  };
}

function isModelCallable(entry: AdminModelEntry): boolean {
  if ((entry.ready_providers_globally ?? 0) > 0) return true;
  const stage = entry.combined_stage ?? entry.stage;
  return stage === 'ready' || stage === 'recovered_backup';
}

function isModelAutoSwitched(entry: AdminModelEntry): boolean {
  if (!isModelCallable(entry)) return false;
  if (entry.combined_stage === 'recovered_backup') return true;
  return (entry.sources ?? []).some(
    src =>
      src.stage === 'recovering' ||
      src.stage === 'revalidating' ||
      src.stage === 'failed' ||
      src.stage === 'isolated',
  );
}

/**
 * B1 图14 + BT1 (.160/.161, 442–445): Impact-ordered operational overview.
 * - Unifies `/api/v1/admin/incidents?status=active` with `IncidentNotice` via
 *   `useActiveIncidents` (bounded backoff auto-retry, single status line, never
 *   claiming all-clear on stale/missing/failed incident reads).
 * - Counts actual distinct callable models (never connections) and separates service
 *   health from per-key current-version purchase coverage.
 * - Opens `<ProcurementTermsDialog>` directly in place on the exact missing-agreement
 *   target `(providerId, vendorId, keyOrdinal, keyHint, createdAt, credentialVersion)`.
 * - Displays verified business usage and actual settled customer debit.
 */
export default function AdminOverviewPage() {
  const { token } = useDashboardContext();
  const { currency, billingMode, ready: currencyReady, failed: currencyFailed, reload: reloadCurrency } = usePlatformCurrency();
  const { locale, t, format } = useLocale();
  const incidents = useActiveIncidents(token, Boolean(token));
  const [snapshot, setSnapshot] = useState<OverviewSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [revision, setRevision] = useState(0);
  const [termsTarget, setTermsTarget] = useState<MissingAgreementTarget | null>(null);
  const termsTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [savedAgreementResults, setSavedAgreementResults] = useState<SavedAgreementResultItem[]>([]);
  const [detailTarget, setDetailTarget] = useState<SavedAgreementResultItem | null>(null);
  const resultButtonRefs = useRef(new Map<string, HTMLButtonElement>());
  const detailTriggerRef = useRef<HTMLButtonElement | null>(null);
  const pendingFocusResultIdRef = useRef<string | null>(null);

  const loadOverview = useCallback(async (signal: AbortSignal) => {
    setLoading(true);
    const { from, until, thirtyDayFrom } = localTodayWindow();
    const todayFinanceQuery = currency
      ? `/api/v1/admin/finance/position?${new URLSearchParams({ currency, from, until, pending_limit: '1' })}`
      : null;
    const periodFinanceQuery = currency
      ? `/api/v1/admin/finance/position?${new URLSearchParams({ currency, from: thirtyDayFrom, until, pending_limit: '1' })}`
      : null;

    const [
      providersRes,
      modelsRes,
      todayFinanceRes,
      periodFinanceRes,
      pricesRes,
      unitsRes,
      unitMediaRes,
      paymentCfgRes,
      bankRes,
      registrationsRes,
      customersRes,
    ] = await Promise.allSettled([
      request<{ data: ProviderSummary[] }>(token, '/api/v1/admin/providers', 'GET', undefined, signal),
      request<{ data: AdminModelEntry[] }>(token, '/api/v1/admin/models', 'GET', undefined, signal),
      todayFinanceQuery
        ? request<CommercialPosition>(token, todayFinanceQuery, 'GET', undefined, signal)
        : Promise.resolve(null),
      periodFinanceQuery
        ? request<CommercialPosition>(token, periodFinanceQuery, 'GET', undefined, signal)
        : Promise.resolve(null),
      request<{ data: (RetailPriceRecord & { pricing_health?: PricingHealth })[]; next_after: string | null }>(token, '/api/v1/admin/pricing/standard-prices?limit=50', 'GET', undefined, signal),
      request<{ data?: { text_tariffs?: unknown[] } }>(token, '/api/v1/admin/units', 'GET', undefined, signal),
      request<{ data?: unknown[] }>(token, '/api/v1/admin/units/media/tariffs', 'GET', undefined, signal),
      request<PlatformConfigResponse>(token, '/api/v1/admin/configuration', 'GET', undefined, signal),
      request<BankConfigResponse>(token, '/api/v1/admin/payments/bank', 'GET', undefined, signal),
      request<PlatformRegistrationQueuePage>(token, '/api/v1/admin/registrations?status=pending&limit=1', 'GET', undefined, signal),
      request<{ data: unknown[]; next_after: string | null }>(token, '/api/v1/admin/customers?limit=50', 'GET', undefined, signal),
    ]);

    if (signal.aborted) return;

    const providers =
      providersRes.status === 'fulfilled' && Array.isArray(providersRes.value?.data)
        ? providersRes.value.data
        : null;
    const models =
      modelsRes.status === 'fulfilled' && Array.isArray(modelsRes.value?.data)
        ? modelsRes.value.data
        : null;
    const todayFinance =
      todayFinanceRes.status === 'fulfilled' ? sumCommercialPosition(todayFinanceRes.value) : null;
    const periodFinance =
      periodFinanceRes.status === 'fulfilled' ? sumCommercialPosition(periodFinanceRes.value) : null;
    const prices =
      pricesRes.status === 'fulfilled' && Array.isArray(pricesRes.value?.data)
        ? pricesRes.value
        : null;
    const unitTariffsPayload = unitsRes.status === 'fulfilled' ? unitsRes.value?.data : null;
    const unitMediaPayload = unitMediaRes.status === 'fulfilled' ? unitMediaRes.value?.data : null;
    const unitTariffsCount =
      unitTariffsPayload || unitMediaPayload
        ? (Array.isArray(unitTariffsPayload?.text_tariffs) ? unitTariffsPayload.text_tariffs.length : 0) +
          (Array.isArray(unitMediaPayload) ? unitMediaPayload.length : 0)
        : null;
    const paymentCfg = paymentCfgRes.status === 'fulfilled' ? paymentCfgRes.value?.data ?? null : null;
    const bankCfg = bankRes.status === 'fulfilled' ? bankRes.value?.data ?? null : null;
    const registrations = registrationsRes.status === 'fulfilled' ? registrationsRes.value : null;
    const customers =
      customersRes.status === 'fulfilled' && Array.isArray(customersRes.value?.data)
        ? customersRes.value
        : null;

    setSnapshot({
      providers,
      providersError: providersRes.status === 'rejected',
      models,
      modelsError: modelsRes.status === 'rejected',
      todayFinance,
      periodFinance,
      financeError:
        Boolean(currency) &&
        todayFinanceRes.status === 'rejected' &&
        periodFinanceRes.status === 'rejected',
      standardPrices: prices ? prices.data : null,
      standardPricesMore: Boolean(prices?.next_after),
      standardPricesError: pricesRes.status === 'rejected',
      unitTariffsCount,
      unitTariffsError: unitsRes.status === 'rejected',
      verifiedGateways: paymentCfg?.verification?.gateways
        ? paymentCfg.verification.gateways.filter(proof => proof.ready).length
        : paymentCfg
          ? 0
          : null,
      configuredGateways: paymentCfg?.payment_gateways
        ? paymentCfg.payment_gateways.filter(item => item.configured).length
        : null,
      bankConfigured: bankCfg ? Boolean(bankCfg.details) : null,
      paymentsError: paymentCfgRes.status === 'rejected' && bankRes.status === 'rejected',
      pendingRegistrations: registrations ? registrations.counts.pending : null,
      registrationsError: registrationsRes.status === 'rejected',
      customersCount: customers ? customers.data.length : null,
      customersMore: Boolean(customers?.next_after),
      customersError: customersRes.status === 'rejected',
    });
    setLoading(false);
  }, [token, currency]);

  useEffect(() => {
    if (!token) return;
    const controller = new AbortController();
    void loadOverview(controller.signal);
    return () => controller.abort();
  }, [token, revision, loadOverview]);

  const providers = snapshot?.providers ?? [];
  const models = snapshot?.models ?? [];
  const standardPrices = snapshot?.standardPrices ?? [];

  // 1. Distinct callable models & auto-failover (never count connections as models)
  const callableModels = useMemo(() => models.filter(isModelCallable), [models]);
  const autoSwitchedModels = useMemo(() => models.filter(isModelAutoSwitched), [models]);
  const outageModels = useMemo(
    () =>
      models.filter(entry => {
        if (isModelCallable(entry)) return false;
        const stage = entry.combined_stage ?? entry.stage;
        return stage === 'failed' || stage === 'isolated' || stage === 'recovering';
      }),
    [models],
  );
  const awaitingSellingModels = useMemo(
    () =>
      models.filter(
        entry =>
          !isModelCallable(entry) &&
          (entry.stage === 'awaiting_selling_price' || entry.combined_stage === 'awaiting_selling_price'),
      ),
    [models],
  );

  // Latest verified successful business call clock across all enabled keys (445)
  const latestCallClock = useMemo(() => {
    let bestIso: string | null = null;
    let bestMs = Number.NEGATIVE_INFINITY;
    for (const provider of providers) {
      for (const key of provider.keys ?? []) {
        if (!key.last_used_at) continue;
        const ms = Date.parse(key.last_used_at);
        if (Number.isFinite(ms) && ms > bestMs) {
          bestMs = ms;
          bestIso = key.last_used_at;
        }
      }
    }
    return bestIso ? formatShortClock(bestIso, locale) : '';
  }, [providers, locale]);

  // 2. Per-key purchase-agreement coverage (strictly at the current credential version).
  // BT1 (.161): Never infer missing terms from historical connect jobs, never ask when
  // an automatic official quote feed is transiently delayed, and bind every missing-agreement
  // action to its exact durable `(providerId, vendorId, keyOrdinal, keyHint, createdAt, credentialVersion)`.
  const keyCoverage = useMemo(() => {
    const enabledKeysById = new Map<string, { provider: ProviderSummary; key: ProviderConnection }>();
    for (const provider of providers) {
      for (const key of provider.keys ?? []) {
        if (key.enabled) {
          enabledKeysById.set(key.id, { provider, key });
        }
      }
    }

    const readyVendorIds = new Set<string>();
    const missingByVendorId = new Map<string, MissingAgreementTarget>();

    for (const model of models) {
      for (const source of model.sources ?? []) {
        const owner = enabledKeysById.get(source.vendor_id);
        if (enabledKeysById.size > 0 && !owner) continue;
        if (source.stage === 'ready') {
          readyVendorIds.add(source.vendor_id);
        } else if (
          source.stage === 'awaiting_pricing' &&
          source.pricing_status !== 'awaiting_official_reference' &&
          !TRANSIENT_PRICE_FEED_CODES.has(source.error_code ?? '')
        ) {
          const providerId = owner?.provider.id ?? source.provider_id;
          const providerName = owner?.provider.name || source.provider_name || '';
          const providerHref = `/admin/providers/${encodeURIComponent(
            owner ? providerPathSegment(owner.provider) : source.provider_slug || source.provider_id,
          )}`;
          const key = owner?.key ?? null;
          const siblings = owner?.provider.keys ?? [];
          const otherReadyForModel = (model.sources ?? []).some(
            other => other.vendor_id !== source.vendor_id && other.stage === 'ready',
          );
          const existing = missingByVendorId.get(source.vendor_id);
          missingByVendorId.set(source.vendor_id, {
            providerId,
            providerName,
            providerHref,
            vendorId: source.vendor_id,
            key,
            siblings,
            keyOrdinal: key?.key_ordinal ?? source.key_ordinal ?? null,
            keyHint: key?.credential_hint ?? source.credential_hint ?? null,
            keyCreatedAt: key?.created_at ?? null,
            credentialVersion: key?.credential_effective_revision ?? null,
            hasVerifiedSiblingService: existing
              ? existing.hasVerifiedSiblingService && otherReadyForModel
              : otherReadyForModel,
          });
        }
      }
    }

    const totalEnabledKeys =
      enabledKeysById.size > 0
        ? enabledKeysById.size
        : providers.reduce((sum, item) => sum + (item.enabled_api_keys ?? 0), 0);

    let coveredKeyCount = 0;
    let missingKeyCount = 0;
    let noEvidenceKeyCount = 0;

    if (enabledKeysById.size > 0) {
      for (const vendorId of enabledKeysById.keys()) {
        if (missingByVendorId.has(vendorId)) {
          missingKeyCount += 1;
        } else if (readyVendorIds.has(vendorId)) {
          coveredKeyCount += 1;
        } else {
          noEvidenceKeyCount += 1;
        }
      }
    } else {
      missingKeyCount = missingByVendorId.size;
      coveredKeyCount = readyVendorIds.size;
      noEvidenceKeyCount = Math.max(0, totalEnabledKeys - coveredKeyCount - missingKeyCount);
    }

    const missingTargets = Array.from(missingByVendorId.values());

    const rejectedKeys: Array<{ providerName: string; providerHref: string }> = [];
    for (const { provider, key } of enabledKeysById.values()) {
      const code = key.isolation_cause || key.last_verification_error_code;
      if (
        (key.cooling_down || key.verification_status === 'failed') &&
        (code === 'authentication_rejected' || code === 'credential_rejected' || code === 'credential_disabled')
      ) {
        rejectedKeys.push({
          providerName: provider.name,
          providerHref: `/admin/providers/${encodeURIComponent(providerPathSegment(provider))}`,
        });
      }
    }

    return {
      totalEnabledKeys,
      coveredKeyCount,
      missingKeyCount,
      noEvidenceKeyCount,
      missingTargets,
      rejectedKeys,
    };
  }, [providers, models]);

  // 3. Below-cost standard prices
  const belowCostCount = useMemo(
    () =>
      standardPrices.filter(row => {
        const state = supplyStateOf(row.pricing_health);
        if (state === 'inactive' || state === 'unconfigured') return false;
        return Boolean(row.pricing_health?.checks.some(check => check.status === 'below_cost'));
      }).length,
    [standardPrices],
  );

  // 4. Impact-ordered exceptions needing human action (442–445)
  const exceptions = useMemo<ActionException[]>(() => {
    const items: ActionException[] = [];

    if (!currency && currencyReady) {
      items.push({
        id: 'missing-currency',
        priority: 1,
        title: t('Platform currency required', '需要设置平台币种'),
        detail: t(
          'Set the billing currency once before publishing prices or onboarding customers.',
          '发布标准售价或开通客户前，需先完成一次性平台币种设置。',
        ),
        actionLabel: t('Set currency', '设置币种'),
        to: '/admin/settings',
      });
    }

    if (outageModels.length > 0 && keyCoverage.rejectedKeys.length > 0) {
      const first = keyCoverage.rejectedKeys[0];
      items.push({
        id: 'rejected-key-outage',
        priority: 2,
        title:
          keyCoverage.rejectedKeys.length === 1
            ? format('API key rejected · {0}', [first.providerName])
            : format('{0} API keys rejected by provider', [keyCoverage.rejectedKeys.length]),
        detail: t(
          'Affected models have no healthy backup key. Replace the rejected key to restore service.',
          '受影响模型当前无健康备用密钥，替换被拒密钥后即可恢复服务。',
        ),
        actionLabel: t('Manage provider', '前往处理'),
        to: first.providerHref,
      });
    }

    if (belowCostCount > 0) {
      items.push({
        id: 'below-cost',
        priority: 3,
        title:
          belowCostCount === 1
            ? t('1 model priced below purchase cost', '1 个模型售价低于采购价')
            : format('{0} models priced below purchase cost', [belowCostCount]),
        detail: t(
          'Review selling rates to prevent losses on new calls. Past charges remain unchanged.',
          '请核对标准售价以避免新请求亏损，历史账单不受影响。',
        ),
        actionLabel: t('Review pricing', '核对定价'),
        to: '/admin/pricing',
      });
    }

    // BT1 (442–444): One exact in-place card per key genuinely missing purchase terms.
    for (const target of keyCoverage.missingTargets) {
      const keyLine = formatKeyIdentity(
        {
          key_ordinal: target.keyOrdinal,
          credential_hint: target.keyHint,
          has_credential: true,
        },
        locale,
        1,
      );
      items.push({
        id: `missing-agreement:${target.vendorId}`,
        priority: 4,
        title: target.providerName,
        subtitle: keyLine,
        detail: target.hasVerifiedSiblingService
          ? t('Other keys are still serving.', '其他密钥仍在服务。')
          : t(
              'Add purchase terms so this key can start serving models.',
              '补充采购约定后，该密钥即可开始提供模型服务。',
            ),
        actionLabel: t('Add purchase agreement', '补充采购约定'),
        agreementTarget: target,
      });
    }

    if (awaitingSellingModels.length > 0) {
      items.push({
        id: 'missing-selling-price',
        priority: 5,
        title:
          awaitingSellingModels.length === 1
            ? t('1 model awaiting selling price', '1 个模型等待设置售价')
            : format('{0} models awaiting selling price', [awaitingSellingModels.length]),
        detail: t(
          'Publish standard pricing or authorize a workspace waiver to make these models callable.',
          '发布标准售价或授权工作空间免扣款后，模型即可对外调用。',
        ),
        actionLabel: t('Manage pricing', '配置定价'),
        to: billingMode === 'credits' ? '/admin/pricing?tab=credits' : '/admin/pricing',
      });
    }

    if ((snapshot?.pendingRegistrations ?? 0) > 0) {
      items.push({
        id: 'pending-registrations',
        priority: 6,
        title: format('{0} registration requests awaiting approval', [snapshot?.pendingRegistrations ?? 0]),
        detail: t(
          'Review pending customer applications before granting workspace access.',
          '请审批待处理的客户注册申请。',
        ),
        actionLabel: t('Review requests', '前往审批'),
        to: '/admin/customers?tab=registrations',
      });
    }

    return items.sort((a, b) => a.priority - b.priority);
  }, [
    currency,
    currencyReady,
    outageModels.length,
    keyCoverage,
    belowCostCount,
    awaitingSellingModels.length,
    billingMode,
    snapshot?.pendingRegistrations,
    locale,
    t,
    format,
  ]);

  // 5. Today's verified business usage & actual settled customer debit (442, 445)
  const todayMatched = snapshot?.todayFinance?.matchedAttempts ?? 0n;
  const todayUnresolved = snapshot?.todayFinance?.unresolvedAttempts ?? 0n;
  const todayCharge = snapshot?.todayFinance?.customerChargeNanos ?? 0n;
  const periodMatched = snapshot?.periodFinance?.matchedAttempts ?? 0n;
  const periodUnresolved = snapshot?.periodFinance?.unresolvedAttempts ?? 0n;
  const periodCharge = snapshot?.periodFinance?.customerChargeNanos ?? 0n;

  const accountsRow = useMemo(() => {
    if (snapshot?.financeError) {
      return {
        title: t('Billing summary temporarily unavailable', '暂时无法读取今日账目'),
        subtitle: t(
          'Open Finance & usage to inspect live statements and request records.',
          '请前往财务与用量查看完整账单与调用记录。',
        ),
      };
    }
    if (!currency) {
      return {
        title: t('Billing currency not set', '尚未设置结算币种'),
        subtitle: t(
          'Configure the platform currency in Settings to track customer billing.',
          '完成币种配置后将在此汇总业务调用与客户扣款。',
        ),
      };
    }
    if (todayMatched > 0n) {
      const chargePart =
        todayCharge > 0n
          ? format('Customer debit {0}', [formatStatementMoney(todayCharge, currency)])
          : t('No charge', '免扣款');
      const subtitle =
        todayUnresolved > 0n
          ? `${chargePart} · ${format('{0} pending verification', [todayUnresolved.toLocaleString()])}`
          : chargePart;
      return {
        title: format('{0} business calls', [todayMatched.toLocaleString()]),
        subtitle,
      };
    }
    if (periodMatched > 0n) {
      return {
        title: t('No new business calls today', '今日暂无新业务调用'),
        subtitle: format('30-day total: {0} calls · {1}', [
          periodMatched.toLocaleString(),
          periodCharge > 0n
            ? formatStatementMoney(periodCharge, currency)
            : t('No charge', '免扣款'),
        ]),
      };
    }
    if (todayUnresolved > 0n || periodUnresolved > 0n) {
      const pendingCount = todayUnresolved > 0n ? todayUnresolved : periodUnresolved;
      return {
        title: format('{0} calls pending settlement', [pendingCount.toLocaleString()]),
        subtitle: t(
          'Recent business calls are still being reconciled against provider reports.',
          '近期业务调用正在与上游回执核对入账。',
        ),
      };
    }
    return {
      title: t('No business calls yet', '还没有业务调用'),
      subtitle: t(
        'Setup verification is recorded separately and never billed to customers.',
        '接入验证单独记录，不计入客户账单。',
      ),
    };
  }, [
    snapshot?.financeError,
    currency,
    todayMatched,
    todayUnresolved,
    todayCharge,
    periodMatched,
    periodUnresolved,
    periodCharge,
    t,
    format,
  ]);

  // 6. Active failover / incident operational status row (ONLY for real observed active incidents)
  const hasAutoTakeover =
    autoSwitchedModels.length > 0 ||
    (incidents.items.length > 0 && outageModels.length === 0 && callableModels.length > 0);
  const hasServiceDegraded = incidents.items.length > 0 && outageModels.length > 0;
  const lastIncidentClock = incidents.lastObservedAt
    ? formatShortClock(incidents.lastObservedAt, locale)
    : '';

  // 7. Single unified service evidence line under hero (BT1 442 & 445).
  // NEVER claims all-clear when incident or model status is unavailable/stale!
  const heroSubtitle = useMemo(() => {
    if (snapshot?.modelsError) {
      return t('Could not check live model availability right now.', '暂时无法刷新模型可用状态。');
    }
    if (incidents.error) {
      if (incidents.retrying) {
        return lastIncidentClock
          ? format('Incident log not updated (last checked {0}), retrying.', [lastIncidentClock])
          : t('Incident log not updated yet, retrying.', '运行记录暂未更新，正在重试。');
      }
      return lastIncidentClock
        ? format('Incident log last checked at {0}; will check again automatically.', [
            lastIncidentClock,
          ])
        : t('Incident log temporarily unavailable.', '运行记录暂未更新。');
    }
    if (autoSwitchedModels.length > 0) {
      return format('{0} model(s) switched source automatically; customer usage is unaffected.', [
        autoSwitchedModels.length,
      ]);
    }
    if (outageModels.length > 0 && callableModels.length > 0) {
      return format('{0} model(s) currently have no healthy source; other models remain available.', [
        outageModels.length,
      ]);
    }
    if (outageModels.length > 0) {
      return t(
        'Connected sources are currently unavailable. Check Incidents or Providers to restore service.',
        '当前已接入来源不可用，请查看运行记录或供应商状态。',
      );
    }
    if (latestCallClock && callableModels.length > 0) {
      return format('Last call succeeded · {0}', [latestCallClock]);
    }
    if (callableModels.length > 0) {
      return t('Ready for business calls.', '已就绪，等待业务调用。');
    }
    return t(
      'Providers connected. Complete purchase terms and selling prices so models become callable.',
      '已接入供应商；确认采购价与标准售价后模型即可对外服务。',
    );
  }, [
    snapshot?.modelsError,
    incidents.error,
    incidents.retrying,
    lastIncidentClock,
    autoSwitchedModels.length,
    outageModels.length,
    callableModels.length,
    latestCallClock,
    t,
    format,
  ]);

  // 8. On-demand platform configuration summary (accurate per-key coverage, collapsed by default)
  const isEmptySetup = !loading && snapshot !== null && !snapshot.providersError && providers.length === 0;
  const setupSteps = useMemo<SetupStep[]>(() => {
    const modeLabel =
      billingMode === 'credits'
        ? t('Branded Credits', '自定义积分')
        : t('Currency billing', '货币计费');
    const isCreditsMode = billingMode === 'credits';
    const priceCount = isCreditsMode ? snapshot?.unitTariffsCount : standardPrices.length;
    const priceError = isCreditsMode ? snapshot?.unitTariffsError : snapshot?.standardPricesError;
    const hasVerifiedPayment = Boolean((snapshot?.verifiedGateways ?? 0) > 0 || snapshot?.bankConfigured);
    const firstMissingHref = keyCoverage.missingTargets[0]?.providerHref ?? '/admin/providers';

    return [
      {
        id: 'billing',
        step: t('Billing', '计费'),
        summary:
          currencyFailed && !currency
            ? t('Platform currency could not be loaded.', '无法读取平台币种。')
            : currency
              ? `${currency} · ${modeLabel}`
              : t('Configure platform currency once.', '请先完成一次性平台币种配置。'),
        ready: Boolean(currency),
        unavailable: Boolean(currencyFailed && !currency),
        statusLabel: currency ? t('Configured', '已配置') : t('Required first', '需优先配置'),
        actionLabel: currency ? t('Review settings', '查看设置') : t('Set currency', '设置币种'),
        to: '/admin/settings',
      },
      {
        id: 'providers',
        step: t('Providers', '模型供应商'),
        summary: snapshot?.providersError
          ? t('Provider status could not be loaded.', '无法读取供应商状态。')
          : providers.length === 0
            ? t('Connect at least one provider API key.', '接入至少一个供应商 API 密钥。')
            : format('{0} providers · {1} enabled keys', [providers.length, keyCoverage.totalEnabledKeys]),
        ready: keyCoverage.totalEnabledKeys > 0,
        unavailable: Boolean(snapshot?.providersError),
        statusLabel: keyCoverage.totalEnabledKeys > 0 ? t('Configured', '已配置') : t('Action needed', '待配置'),
        actionLabel: providers.length === 0 ? t('Connect provider', '接入供应商') : t('Manage Providers', '管理供应商'),
        to: '/admin/providers',
      },
      {
        id: 'purchase-coverage',
        step: t('Purchase agreements', '采购约定'),
        summary:
          snapshot?.providersError || snapshot?.modelsError
            ? t('Purchase coverage could not be loaded.', '无法读取采购约定覆盖状态。')
            : keyCoverage.totalEnabledKeys === 0
              ? t('No enabled provider keys yet.', '暂无已启用供应商密钥。')
              : keyCoverage.missingKeyCount > 0 && keyCoverage.noEvidenceKeyCount > 0
                ? format('{0} of {1} enabled keys have purchase terms · {2} missing · {3} without model evidence', [
                    keyCoverage.coveredKeyCount,
                    keyCoverage.totalEnabledKeys,
                    keyCoverage.missingKeyCount,
                    keyCoverage.noEvidenceKeyCount,
                  ])
                : keyCoverage.missingKeyCount > 0
                  ? format('{0} of {1} enabled keys have purchase terms · {2} missing', [
                      keyCoverage.coveredKeyCount,
                      keyCoverage.totalEnabledKeys,
                      keyCoverage.missingKeyCount,
                    ])
                  : keyCoverage.noEvidenceKeyCount > 0
                    ? format('{0} of {1} enabled keys have purchase terms · {2} without model evidence', [
                        keyCoverage.coveredKeyCount,
                        keyCoverage.totalEnabledKeys,
                        keyCoverage.noEvidenceKeyCount,
                      ])
                    : format('{0} of {1} enabled keys have purchase terms', [
                        keyCoverage.coveredKeyCount,
                        keyCoverage.totalEnabledKeys,
                      ]),
        ready:
          keyCoverage.totalEnabledKeys > 0 &&
          keyCoverage.missingKeyCount === 0 &&
          keyCoverage.noEvidenceKeyCount === 0,
        unavailable: Boolean(snapshot?.providersError || snapshot?.modelsError),
        statusLabel:
          keyCoverage.missingKeyCount > 0
            ? format('{0} missing', [keyCoverage.missingKeyCount])
            : keyCoverage.noEvidenceKeyCount > 0
              ? format('{0} unverified', [keyCoverage.noEvidenceKeyCount])
              : keyCoverage.totalEnabledKeys > 0
                ? t('Covered', '已覆盖')
                : t('Action needed', '待配置'),
        actionLabel:
          keyCoverage.missingKeyCount > 0
            ? t('Add purchase price', '补充采购价')
            : t('Open Providers', '前往供应商'),
        to: firstMissingHref,
      },
      {
        id: 'pricing',
        step: t('Standard prices', '标准售价'),
        summary: priceError
          ? t('Customer pricing status could not be loaded.', '无法读取客户定价状态。')
          : priceCount && priceCount > 0
            ? isCreditsMode
              ? format('{0} Branded Credits tariffs published.', [priceCount])
              : format('{0}{1} standard currency prices published.', [
                  priceCount,
                  snapshot?.standardPricesMore ? '+' : '',
                ])
            : t('Publish customer selling prices for ready models.', '为已就绪的模型发布对外标准售价。'),
        ready: Boolean(priceCount && priceCount > 0 && belowCostCount === 0),
        unavailable: Boolean(priceError),
        statusLabel:
          belowCostCount > 0
            ? t('Below cost', '低于采购价')
            : priceCount && priceCount > 0
              ? t('Published', '已发布')
              : t('Action needed', '待定价'),
        actionLabel: t('Manage pricing', '配置定价'),
        to: isCreditsMode ? '/admin/pricing?tab=credits' : '/admin/pricing',
      },
      {
        id: 'payments',
        step: t('Payments', '收款'),
        summary: snapshot?.paymentsError
          ? t('Payment configuration status could not be loaded.', '无法读取收款配置状态。')
          : hasVerifiedPayment
            ? format('{0} verified online gateways · Bank transfer {1}.', [
                snapshot?.verifiedGateways ?? 0,
                snapshot?.bankConfigured ? t('configured', '已配置') : t('not configured', '未配置'),
              ])
            : t(
                'Optional when using manual credit or grants; configure gateways or bank transfer for self-serve top-up.',
                '如需客户自助充值，可配置在线支付或对公转账（也可在客户管理中手动授信或发放赠金）。',
              ),
        ready: hasVerifiedPayment,
        unavailable: Boolean(snapshot?.paymentsError),
        statusLabel: hasVerifiedPayment ? t('Verified', '已就绪') : t('Optional', '可选'),
        actionLabel: t('Open Payments', '管理收款'),
        to: '/admin/settings?tab=payments',
      },
      {
        id: 'customers',
        step: t('Customers', '客户'),
        summary: snapshot?.customersError
          ? t('Customer directory status could not be loaded.', '无法读取客户目录状态。')
          : format('{0}{1} customer companies · {2} pending registration requests.', [
              snapshot?.customersCount ?? 0,
              snapshot?.customersMore ? '+' : '',
              snapshot?.pendingRegistrations ?? 0,
            ]),
        ready: (snapshot?.customersCount ?? 0) > 0 && (snapshot?.pendingRegistrations ?? 0) === 0,
        unavailable: Boolean(snapshot?.customersError),
        statusLabel:
          (snapshot?.pendingRegistrations ?? 0) > 0
            ? format('{0} pending', [snapshot?.pendingRegistrations ?? 0])
            : (snapshot?.customersCount ?? 0) > 0
              ? t('Active', '已开通')
              : t('Ready', '可开户'),
        actionLabel:
          (snapshot?.pendingRegistrations ?? 0) > 0
            ? t('Review registrations', '审批注册')
            : t('Manage customers', '管理客户'),
        to:
          (snapshot?.pendingRegistrations ?? 0) > 0
            ? '/admin/customers?tab=registrations'
            : '/admin/customers',
      },
    ];
  }, [
    billingMode,
    currency,
    currencyFailed,
    providers.length,
    keyCoverage,
    standardPrices.length,
    belowCostCount,
    snapshot,
    t,
    format,
  ]);

  // Focus the in-place result action button once its original task trigger was removed (BV1 448).
  useEffect(() => {
    const targetId = pendingFocusResultIdRef.current;
    if (!targetId) return;
    const btn = resultButtonRefs.current.get(targetId);
    if (btn?.isConnected) {
      pendingFocusResultIdRef.current = null;
      window.requestAnimationFrame(() => {
        if (btn.isConnected) btn.focus({ preventScroll: true });
      });
    }
  }, [savedAgreementResults]);

  const initialLoading = (loading && !snapshot) || currencyReady === false;
  const savedResultVendorIds = useMemo(
    () => new Set(savedAgreementResults.map(r => r.vendorId)),
    [savedAgreementResults],
  );
  const visibleExceptions = useMemo(
    () =>
      exceptions.filter(
        item => !item.agreementTarget || !savedResultVendorIds.has(item.agreementTarget.vendorId),
      ),
    [exceptions, savedResultVendorIds],
  );

  return (
    <div className="w-full min-w-0 space-y-6">
      <PageHeader
        title={t('Overview', '总览')}
        action={
          <Button
            variant="ghost"
            size="icon-sm"
            disabled={loading}
            aria-label={t('Refresh', '刷新')}
            title={t('Refresh', '刷新')}
            onClick={() => {
              reloadCurrency();
              incidents.refreshNow();
              setRevision(value => value + 1);
            }}
          >
            <IconRefresh size={16} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
          </Button>
        }
      />

      {initialLoading ? (
        <TableSkeleton columns={3} rows={3} label={t('Loading overview…', '正在加载总览…')} />
      ) : isEmptySetup ? (
        <section className="rounded-2xl border border-border/70 bg-card p-6 space-y-4">
          <div className="space-y-1.5">
            <h2 className="text-lg font-semibold text-foreground">
              {t('No providers connected yet', '还没有接入模型供应商')}
            </h2>
            <p className="text-sm leading-relaxed text-muted-foreground">
              {t(
                'Connect an upstream API key to verify available models and start serving requests.',
                '接入至少一个上游供应商密钥后，系统将自动发现并验证可用模型。',
              )}
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button asChild size="sm">
              <Link to="/admin/providers">{t('Connect provider', '接入供应商')}</Link>
            </Button>
            {!currency && (
              <Button asChild variant="outline" size="sm">
                <Link to="/admin/settings">{t('Set currency', '设置币种')}</Link>
              </Button>
            )}
          </div>
        </section>
      ) : (
        <>
          {/* B1 图14 + BT1 442/445: Hero model availability + single service evidence line */}
          <section className="flex flex-wrap items-start justify-between gap-4">
            <div className="min-w-0 flex-1 space-y-1">
              <h2 className="text-xl font-semibold tracking-tight text-foreground tabular-nums">
                {callableModels.length > 0
                  ? format('{0} models available', [callableModels.length])
                  : t('No models available yet', '暂无可用模型')}
              </h2>
              <p className="text-sm leading-relaxed text-muted-foreground">{heroSubtitle}</p>
            </div>
            <Button asChild variant="outline" size="sm" className="shrink-0">
              <Link to="/admin/models">{t('View models', '查看模型')}</Link>
            </Button>
          </section>

          {/* BV1 (448): In-place save result cards for this visit, replacing saved tasks without vanishing */}
          {savedAgreementResults.length > 0 && (
            <section aria-label={t('Saved agreement results', '采购约定保存结果')} className="space-y-2.5">
              <div
                role="status"
                aria-live="polite"
                className="divide-y divide-border/70 overflow-hidden rounded-2xl border border-border/70 bg-card"
              >
                {savedAgreementResults.map(res => {
                  const keyPart =
                    res.keyOrdinal != null
                      ? format('Key {0}', [res.keyOrdinal])
                      : res.keyHint || t('API key', 'API 密钥');
                  const subtitle = `${res.providerName} · ${keyPart}`;
                  const freshProvider = providers.find(p => p.id === res.providerId);
                  const freshKey =
                    freshProvider?.keys?.find(k => k.id === res.vendorId) ?? res.key;
                  const freshSiblings = freshProvider?.keys ?? res.siblings;
                  return (
                    <div
                      key={res.id}
                      data-testid="overview-agreement-saved-result"
                      className="flex flex-wrap items-center justify-between gap-3 px-5 py-4"
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <p className="text-sm font-semibold text-foreground break-words">
                          {res.agreementShortTerm
                            ? format('Purchase agreement saved · {0}', [res.agreementShortTerm])
                            : t('Purchase agreement saved', '已保存采购约定')}
                        </p>
                        <p className="text-xs text-muted-foreground tabular-nums break-words">
                          {subtitle}
                        </p>
                        <p className="text-xs leading-relaxed text-muted-foreground break-words">
                          {res.readinessFact === 'awaiting_official_reference'
                            ? res.hasVerifiedSiblingService
                              ? t(
                                  'Awaiting official list price; other keys are still serving.',
                                  '等待官方报价，其他密钥仍在服务。',
                                )
                              : t('Awaiting official list price.', '等待官方报价。')
                            : res.readinessFact === 'checking_pricing' ||
                                res.readinessFact === 'verifying'
                              ? res.hasVerifiedSiblingService
                                ? t(
                                    'Checking pricing; other keys are still serving.',
                                    '正在核对报价，其他密钥仍在服务。',
                                  )
                                : t('Checking pricing.', '正在核对报价。')
                              : res.readinessFact === 'ready'
                                ? t('Ready for new requests.', '已就绪，可用于新请求。')
                                : res.hasVerifiedSiblingService
                                  ? t('Other keys are still serving.', '其他密钥仍在服务。')
                                  : t(
                                      'Saved; checking model readiness.',
                                      '已保存，正在核对模型状态。',
                                    )}
                        </p>
                      </div>
                      <Button
                        ref={node => {
                          if (node) resultButtonRefs.current.set(res.id, node);
                          else resultButtonRefs.current.delete(res.id);
                        }}
                        type="button"
                        variant="outline"
                        size="sm"
                        className="shrink-0"
                        onClick={event => {
                          detailTriggerRef.current = event.currentTarget;
                          setDetailTarget({
                            ...res,
                            key: freshKey,
                            siblings: freshSiblings,
                          });
                        }}
                      >
                        {t('View details', '查看详情')}
                      </Button>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          {/* BT1 442–445: Needs attention (omitted cleanly when empty; opens agreement dialog in place!) */}
          {visibleExceptions.length > 0 && (
            <section aria-labelledby="admin-overview-exceptions-heading" className="space-y-2.5">
              <h3
                id="admin-overview-exceptions-heading"
                className="text-sm font-semibold text-foreground"
              >
                {t('Needs attention', '需要处理')}
              </h3>
              <div className="divide-y divide-border/70 overflow-hidden rounded-2xl border border-border/70 bg-card">
                {visibleExceptions.map((item, idx) => (
                  <div
                    key={item.id}
                    className="flex flex-wrap items-center justify-between gap-3 px-5 py-4"
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <p className="text-sm font-semibold text-foreground break-words">
                        {item.title}
                      </p>
                      {item.subtitle && (
                        <p className="text-xs text-muted-foreground tabular-nums break-words">
                          {item.subtitle}
                        </p>
                      )}
                      <p className="text-xs leading-relaxed text-muted-foreground break-words">
                        {item.detail}
                      </p>
                    </div>
                    {item.agreementTarget ? (
                      <Button
                        type="button"
                        variant={idx === 0 ? 'default' : 'outline'}
                        size="sm"
                        className="shrink-0"
                        onClick={event => {
                          termsTriggerRef.current = event.currentTarget;
                          setTermsTarget(item.agreementTarget ?? null);
                        }}
                      >
                        {item.actionLabel}
                      </Button>
                    ) : item.to ? (
                      <Button
                        asChild
                        variant={idx === 0 ? 'default' : 'outline'}
                        size="sm"
                        className="shrink-0"
                      >
                        <Link to={item.to}>{item.actionLabel}</Link>
                      </Button>
                    ) : null}
                  </div>
                ))}
              </div>
            </section>
          )}

          {/* B1 图14 + BT1 442/445: Today — verified usage + actual active incidents */}
          <section aria-labelledby="admin-overview-today-heading" className="space-y-2.5">
            <h3
              id="admin-overview-today-heading"
              className="text-sm font-semibold text-foreground"
            >
              {t('Today', '今天')}
            </h3>
            <div className="divide-y divide-border/70 overflow-hidden rounded-2xl border border-border/70 bg-card">
              <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                <div className="min-w-0 flex-1 space-y-1">
                  <p className="text-sm font-semibold text-foreground tabular-nums break-words">
                    {accountsRow.title}
                  </p>
                  <p className="text-xs leading-relaxed text-muted-foreground tabular-nums break-words">
                    {accountsRow.subtitle}
                  </p>
                </div>
                <Button asChild variant="outline" size="sm" className="shrink-0">
                  <Link to="/admin/reports">
                    {todayMatched > 0n || periodMatched > 0n
                      ? t('View billing', '查看账单')
                      : t('Finance & usage', '财务与用量')}
                  </Link>
                </Button>
              </div>

              {(hasAutoTakeover || hasServiceDegraded) && (
                <div className="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="text-sm font-semibold text-foreground">
                      {hasAutoTakeover
                        ? t('Taken over automatically', '已自动接管')
                        : t('Upstream connection issue', '上游连接异常')}
                    </p>
                    <p className="text-xs leading-relaxed text-muted-foreground">
                      {hasAutoTakeover
                        ? t(
                            'Monitoring primary source recovery automatically.',
                            '正在监测主来源的恢复情况',
                          )
                        : t(
                            'Some primary sources are currently unavailable; check incident details.',
                            '部分主来源当前不可用，请查看运行记录。',
                          )}
                    </p>
                  </div>
                  <Button asChild variant="outline" size="sm" className="shrink-0">
                    <Link to="/admin/incidents">{t('Incidents', '运行记录')}</Link>
                  </Button>
                </div>
              )}
            </div>
          </section>

          {/* Compact on-demand platform configuration disclosure */}
          <details className="group rounded-2xl border border-border/60 bg-card/60 px-5 py-3.5">
            <summary className="cursor-pointer list-none text-sm font-medium text-muted-foreground hover:text-foreground">
              {t('Platform configuration', '平台配置详情')}
            </summary>
            <div className="mt-3 overflow-hidden rounded-xl border border-border/60 bg-card">
              <Table className="block sm:table" aria-label={t('Platform configuration', '平台配置详情')}>
                <TableHeader className="hidden sm:table-header-group">
                  <TableRow>
                    <TableHead className="w-[52%]">{t('Area', '项目')}</TableHead>
                    <TableHead>{t('Status', '当前状态')}</TableHead>
                    <TableHead className="text-right">{t('Actions', '操作')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody className="block divide-y divide-border/50 sm:table-row-group sm:divide-y-0">
                  {setupSteps.map(item => (
                    <TableRow key={item.id} className="flex flex-col gap-2.5 p-4 sm:table-row sm:p-0">
                      <TableCell className="block p-0 align-top whitespace-normal sm:table-cell sm:px-4 sm:py-3.5">
                        <p className="font-medium text-foreground">{item.step}</p>
                        <p className="mt-1 text-xs text-muted-foreground">{item.summary}</p>
                      </TableCell>
                      <TableCell className="block p-0 align-top whitespace-nowrap sm:table-cell sm:px-4 sm:py-3.5">
                        <Badge
                          variant={item.ready ? 'secondary' : 'outline'}
                          className="gap-1.5 font-normal"
                        >
                          {item.ready ? (
                            <IconCheck className="size-3.5 text-[var(--success)]" aria-hidden="true" />
                          ) : (
                            <IconCircleDashed className="size-3.5 text-muted-foreground" aria-hidden="true" />
                          )}
                          <span>{item.statusLabel}</span>
                        </Badge>
                      </TableCell>
                      <TableCell className="block p-0 align-top whitespace-nowrap sm:table-cell sm:px-4 sm:py-3.5 sm:text-right">
                        <Button asChild variant="outline" size="sm">
                          <Link to={item.to}>{item.actionLabel}</Link>
                        </Button>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </div>
          </details>
        </>
      )}

      {/* BT1 (443–444) + BV1 (448): Direct in-place procurement agreement dialog bound strictly by exact key ID & revision */}
      {termsTarget && (
        <ProcurementTermsDialog
          open
          token={token}
          providerId={termsTarget.providerId}
          providerName={termsTarget.providerName}
          targetVendorId={termsTarget.vendorId}
          targetKeyOrdinal={termsTarget.keyOrdinal}
          targetKeyHint={termsTarget.keyHint}
          targetKeyCreatedAt={termsTarget.keyCreatedAt}
          targetCredentialVersion={termsTarget.credentialVersion}
          onClose={() => setTermsTarget(null)}
          onConflictRefresh={() => {
            incidents.refreshNow();
            setRevision(value => value + 1);
          }}
          onCloseAutoFocus={event => {
            if (pendingFocusResultIdRef.current) {
              event.preventDefault();
              return;
            }
            if (!termsTriggerRef.current?.isConnected) return;
            event.preventDefault();
            termsTriggerRef.current.focus();
          }}
          onSaved={outcome => {
            const savedTarget = termsTarget;
            setTermsTarget(null);
            incidents.refreshNow();
            setRevision(value => value + 1);
            if (outcome.savedAsDraft) return;

            const resultId = `saved:${savedTarget.vendorId}:${Date.now()}`;
            const initialShortTerm = outcome.savedTerm
              ? formatAgreementShortTerm(
                  recordToCurrentActiveAgreement(outcome.savedTerm),
                  locale,
                  'full',
                )
              : null;
            const initialFact: KeyAgreementReadinessFact =
              outcome.referenceStatus === 'official_reference_pending_background'
                ? 'awaiting_official_reference'
                : 'checking_pricing';

            pendingFocusResultIdRef.current = resultId;
            setSavedAgreementResults(prev => [
              {
                id: resultId,
                providerId: savedTarget.providerId,
                providerName: savedTarget.providerName,
                vendorId: savedTarget.vendorId,
                key: savedTarget.key,
                siblings: savedTarget.siblings,
                keyOrdinal: savedTarget.keyOrdinal,
                keyHint: savedTarget.keyHint,
                credentialVersion: savedTarget.credentialVersion,
                hasVerifiedSiblingService: savedTarget.hasVerifiedSiblingService,
                agreementShortTerm: initialShortTerm,
                readinessFact: initialFact,
                hasScheduledRetry: outcome.referenceStatus === 'official_reference_pending_background',
              },
              ...prev.filter(item => item.vendorId !== savedTarget.vendorId),
            ]);

            // Authoritatively reconcile agreement & readiness from server (BV1 448–449).
            void listProviderProcurementTerms(token, savedTarget.providerId)
              .then(termsRes => {
                const rb = resolveKeyAgreementReadback({
                  termsResponse: termsRes,
                  vendorId: savedTarget.vendorId,
                  credentialVersion: savedTarget.credentialVersion,
                  locale,
                });
                setSavedAgreementResults(prev =>
                  prev.map(item =>
                    item.id === resultId
                      ? {
                          ...item,
                          agreementShortTerm: rb.agreementShortTerm ?? item.agreementShortTerm,
                          readinessFact:
                            rb.readinessFact !== 'none' ? rb.readinessFact : item.readinessFact,
                          hasScheduledRetry: rb.hasScheduledRetry,
                        }
                      : item,
                  ),
                );
              })
              .catch(() => {
                /* Keep server-returned savedTerm summary while overview reloads. */
              });
          }}
        />
      )}

      {/* BV1 (449): Identical server-backed Key Details dialog opened directly from Overview result card */}
      {detailTarget && (
        <ProviderKeyDetailDialog
          open
          token={token}
          providerId={detailTarget.providerId}
          connection={
            detailTarget.key ?? {
              id: detailTarget.vendorId,
              name: detailTarget.providerName,
              adapter: 'openai',
              api_base: '',
              enabled: true,
              has_credential: true,
              revision: 0,
              key_ordinal: detailTarget.keyOrdinal ?? 1,
              credential_hint: detailTarget.keyHint ?? undefined,
              credential_effective_revision: detailTarget.credentialVersion ?? 1,
            }
          }
          siblings={detailTarget.siblings}
          providerName={detailTarget.providerName}
          fallbackOrdinal={detailTarget.keyOrdinal ?? 1}
          onClose={() => setDetailTarget(null)}
          onCloseAutoFocus={event => {
            if (!detailTriggerRef.current?.isConnected) return;
            event.preventDefault();
            detailTriggerRef.current.focus();
          }}
        />
      )}
    </div>
  );
}
