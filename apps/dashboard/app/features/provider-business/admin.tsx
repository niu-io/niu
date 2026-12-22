import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';

import MediaConsumption, { type MediaConsumptionRecord } from './MediaConsumption';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useProviderParams, providerPathSegment } from '@/shell/provider-route';
import {
  IconArrowLeft,
  IconBuildings as Building2,
  IconChevronDown as ChevronDown,
  IconPlus as Plus,
  IconReceipt,
  IconRefresh,
  IconShieldCheck as ShieldCheck,
  IconX as X,
} from '@tabler/icons-react';
import {
  Table as ShadcnTable,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router';
import { useDashboardContext } from '@/shell/dashboard-context';
import PageHeader from '@/components/PageHeader';
import { ListRowsSkeleton, WorkspaceShellSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import {
  cachedGet,
  peekCachedGet,
  request,
  ProviderRequestError,
  type ProviderConnection,
  type ProviderModel,
} from '@/features/providers/api';
import { amountFromNanos, amountToNanos, money } from '@/lib/money';
import MediaRateHistory from './MediaRateHistory';
import MediaRatePublisher from './MediaRatePublisher';
import ProviderPayableBreakdowns from './ProviderPayableBreakdowns';
import ProviderProcurementAgreements from './ProviderProcurementAgreements';
import type { ProviderOffer } from '@niu-io/sdk/admin';

import { type ProviderSetup } from '@/features/providers/provider-setup';

type Business = ProviderSetup & { id: string; slug?: string; name: string; members?: number };
type AdminData = {
  media_consumption?: MediaConsumptionRecord[];
  balances: { currency: string; earned_nanos: string; unpaid_nanos: string; paid_nanos: string }[];
  consumption: {
    model_alias: string;
    revision: string;
    currency: string;
    requests: string;
    prompt_tokens: string;
    completion_tokens: string;
    amount_nanos: string;
    unpaid_nanos: string;
  }[];
  settlements: {
    id: string;
    currency: string;
    amount_nanos: string;
    payment_reference: string;
    created_at: string;
  }[];

  offers?: ProviderOffer[];
  offers_has_more?: boolean;
};
// The ledger tracks offer revisions. The model summary and CSV share one
// total per model and currency, even after cost edits or a key change.
function textUsageByModel(data: AdminData) {
  const groups = new Map<string, Omit<AdminData['consumption'][number], 'revision'>>();
  for (const row of data.consumption) {
    const { model_alias, currency } = row;
    const key = JSON.stringify([model_alias, currency]);
    const total = groups.get(key) ?? {
      model_alias,
      currency,
      requests: '0',
      prompt_tokens: '0',
      completion_tokens: '0',
      amount_nanos: '0',
      unpaid_nanos: '0',
    };
    for (const k of ['requests', 'prompt_tokens', 'completion_tokens', 'amount_nanos', 'unpaid_nanos'] as const) {
      total[k] = (BigInt(total[k]) + BigInt(row[k])).toString();
    }
    groups.set(key, total);
  }
  return [...groups.values()];
}

function exportConsumption(data: AdminData, days: number, internal: boolean) {
  const totals = (r: { currency: string; amount_nanos: string; unpaid_nanos: string }) =>
    internal ? [] : [r.currency, r.amount_nanos, r.unpaid_nanos];
  const rows = [
    [
      'days',
      'model',
      'meter',
      'requests',
      'input_tokens',
      'output_tokens',
      'quantity',
      'denominator',
      'resolution',
      ...(internal ? [] : ['currency', 'amount_nanos', 'unpaid_nanos']),
    ],
    ...textUsageByModel(data).map((r) => [
      days,
      r.model_alias,
      'text_tokens',
      r.requests,
      r.prompt_tokens,
      r.completion_tokens,
      '',
      '',
      '',
      ...totals(r),
    ]),
    ...(data.media_consumption ?? []).map((r) => [
      days,
      r.model_alias,
      r.meter,
      r.requests,
      '',
      '',
      r.quantity ?? r.amount_units,
      r.quantity_denominator ?? '1',
      r.resolution,
      ...totals(r),
    ]),
  ];
  const cell = (value: unknown) => {
    const text = String(value ?? '');
    return '"' + (/^\s*[=+@-]/.test(text) ? "'" : '') + text.replaceAll('"', '""') + '"';
  };
  const url = URL.createObjectURL(
    new Blob(['\uFEFF', rows.map((row) => row.map(cell).join(',')).join('\r\n')], {
      type: 'text/csv;charset=utf-8',
    }),
  );
  const a = document.createElement('a');
  a.href = url;
  a.download = `provider-usage-${days}d.csv`;
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

type SettlementPreview = {
  currency: string;
  from_ms: number | null;
  cutoff_ms: number;
  entry_count: number;
  amount_nanos: string;
  remaining_unpaid_nanos: string;
  remaining_entry_count: number;
};
type SettlementResult = {
  id?: string;
  amount_nanos?: string;
  entry_count?: number;
  remaining_unpaid_nanos?: string;
};

function defaultSettlementCutoff() {
  const now = new Date();
  const local = new Date(now.getTime() - now.getTimezoneOffset() * 60_000);
  return local.toISOString().slice(0, 10);
}

function settlementCutoffMs(value: string): number | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  const date = new Date(Number(match[1]), month - 1, day, 23, 59, 59, 999);
  if (
    !Number.isFinite(date.getTime()) ||
    date.getFullYear() !== Number(match[1]) ||
    date.getMonth() !== month - 1 ||
    date.getDate() !== day
  )
    return null;
  return date.getTime();
}

export default function ProviderAdministration() {
  const { t: uiT } = useUILocale();
  const { session, token } = useDashboardContext();
  if (!(session?.kind === 'installation' || session?.permissions.platform_admin))
    return (
      <>
        <PageHeader title={uiT('Providers')} />
        <section className="panel provider-access-message">
          <ShieldCheck />
          <h2>{uiT('Provider access required')}</h2>
          <p>{uiT('Providers and agreed rates are controlled by platform administration.')}</p>
        </section>
      </>
    );
  return <Administration key={token} token={token} />;
}
function Administration({ token }: { token: string }) {
  const { t: uiT, format: uiF } = useUILocale();

  const internal = false;
  const { section: rawSection, providerId, supplierId } = useProviderParams();
  const section = !rawSection || rawSection === 'overview' ? 'models' : rawSection;
  const routeProviderId = providerId ?? supplierId;
  const initialBusinesses = token
    ? (peekCachedGet<{ data: Business[] }>(token, '/api/v1/admin/providers')?.data ?? null)
    : null;
  const [loading, setLoading] = useState(() => Boolean(token && !initialBusinesses));
  const [businesses, setBusinesses] = useState<Business[]>(() => initialBusinesses ?? []);
  const [search, setSearch] = useSearchParams();
  const selected = routeProviderId ?? search.get('provider') ?? search.get('supplier') ?? '';
  const isProviderUuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(selected);

  const period =
    section === 'usage' && ['7', '30'].includes(search.get('days') ?? '') ? Number(search.get('days')) : 90;
  const usageOnly = section === 'usage' || section === 'settlements';
  const adminPath = isProviderUuid ? `/api/v1/admin/providers/${selected}/administration?days=${period}${usageOnly ? '&usage_only=true' : ''}` : '';
  const initialAdminData =
    isProviderUuid && token
      ? (peekCachedGet<{ data: AdminData }>(
          token,
          adminPath,
        )?.data ?? null)
      : null;
  const [data, setData] = useState<AdminData | null>(initialAdminData);
  const pricingTab =
    !internal && ['text', 'media'].includes(search.get('view') ?? '') ? search.get('view')! : 'models';
  const setPricingTab = (value: string) =>
    setSearch((current) => {
      if (value === 'models') current.delete('view');
      else current.set('view', value);
      return current;
    });
  const [mediaRateModel, setMediaRateModel] = useState<string | null>(null);
  const [mediaRateVersion, setMediaRateVersion] = useState(0);
  const textOffers = (data?.offers ?? []).filter((offer) => offer.rate_kind !== 'media');
  const mediaOffers = (data?.offers ?? []).filter((offer) => offer.rate_kind === 'media');
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState('');
  const operationScope = useRef(0);
  const [offerLoad, setOfferLoad] = useState<{
    token: string;
    supplier: string;
    scope: number;
    offers: ProviderOffer[];
    ready: boolean;
    loading: boolean;
    conflict: boolean;
  } | null>(null);
  const offerRequest = useRef<AbortController | null>(null);
  const offerReadSequence = useRef(0);
  useEffect(
    () => () => {
      offerRequest.current?.abort();
      offerReadSequence.current += 1;
    },
    [selected, token],
  );
  const previousProvider = useRef('');
  const lastProvidersRevision = useRef(0);
  const lastAdminRevision = useRef(0);
  useLayoutEffect(() => {
    operationScope.current += 1;
    if (previousProvider.current) {
      setDialog('');
      setBusy(false);
      setError('');
      setNotice('');
      setMediaRateModel(null);
    }
    previousProvider.current = selected;
    const cachedAdmin =
      selected && token
        ? (peekCachedGet<{ data: AdminData }>(
            token,
            adminPath,
          )?.data ?? null)
        : null;
    setData(cachedAdmin);
    return () => {
      operationScope.current += 1;
    };
  }, [selected, token, adminPath]);
  const dialogOpener = useRef<HTMLElement | null>(null);
  const offerActionButtons = useRef(new Map<string, HTMLButtonElement>());
  const [alias, setAlias] = useState('');
  const { currency } = usePlatformCurrency();
  const [inputRate, setInputRate] = useState('');
  const [cachedInputRate, setCachedInputRate] = useState('');
  const [outputRate, setOutputRate] = useState('');
  const [reference, setReference] = useState('');
  const [settlementAmount, setSettlementAmount] = useState('');
  const [settlementCurrency, setSettlementCurrency] = useState('');
  const [settlementCutoff, setSettlementCutoff] = useState(defaultSettlementCutoff);
  const [settlementPreview, setSettlementPreview] = useState<SettlementPreview | null>(null);
  const [settlementPreviewLoading, setSettlementPreviewLoading] = useState(false);
  const [settlementPreviewError, setSettlementPreviewError] = useState('');
  const [settlementPreviewReload, setSettlementPreviewReload] = useState(0);
  const settlementPreviewRequest = useRef<AbortController | null>(null);
  useEffect(() => {
    settlementPreviewRequest.current?.abort();
    setSettlementPreview(null);
    setSettlementPreviewError('');
    if (dialog !== 'settlement' || !selected || !settlementCurrency || !settlementCutoff) {
      setSettlementPreviewLoading(false);
      return;
    }
    const cutoffMs = settlementCutoffMs(settlementCutoff);
    if (cutoffMs === null) {
      setSettlementPreviewLoading(false);
      setSettlementPreviewError('Choose a valid cutoff date.');
      return;
    }
    const controller = new AbortController();
    settlementPreviewRequest.current = controller;
    setSettlementPreviewLoading(true);
    void request<{ data: SettlementPreview }>(
      token,
      `/api/v1/admin/providers/${selected}/settlements/preview?currency=${encodeURIComponent(settlementCurrency)}&cutoff_ms=${cutoffMs}`,
      'GET',
      undefined,
      controller.signal,
    )
      .then((result) => {
        if (controller.signal.aborted) return;
        const preview = result?.data;
        if (
          !preview ||
          preview.currency !== settlementCurrency ||
          preview.cutoff_ms !== cutoffMs ||
          preview.from_ms !== null ||
          !Number.isSafeInteger(preview.entry_count) ||
          preview.entry_count < 0 ||
          !Number.isSafeInteger(preview.remaining_entry_count) ||
          preview.remaining_entry_count < 0 ||
          typeof preview.amount_nanos !== 'string' ||
          !/^[0-9]{1,19}$/.test(preview.amount_nanos) ||
          BigInt(preview.amount_nanos) > 9_223_372_036_854_775_807n ||
          typeof preview.remaining_unpaid_nanos !== 'string' ||
          !/^[0-9]{1,40}$/.test(preview.remaining_unpaid_nanos)
        )
          throw new Error('Settlement preview could not be read. Please retry.');
        setSettlementPreview(preview);
        setSettlementAmount(BigInt(preview.amount_nanos) > 0n ? amountFromNanos(preview.amount_nanos) : '');
      })
      .catch((reason) => {
        if (!controller.signal.aborted)
          setSettlementPreviewError(
            reason instanceof Error ? reason.message : 'Settlement preview could not be loaded.',
          );
      })
      .finally(() => {
        if (!controller.signal.aborted) setSettlementPreviewLoading(false);
      });
    return () => controller.abort();
  }, [dialog, selected, token, settlementCurrency, settlementCutoff, settlementPreviewReload]);

  const [paymentKey, setPaymentKey] = useState('');
  const [paymentSubmitted, setPaymentSubmitted] = useState(false);
  const [notice, setNotice] = useState('');
  const [offerId, setOfferId] = useState('');
  const [offerSnapshot, setOfferSnapshot] = useState<ProviderOffer | null>(null);
  const [configuredAliases, setConfiguredAliases] = useState<string[]>([]);
  useEffect(() => {
    if (dialog !== 'offer' || offerId || !selected || !token) {
      setConfiguredAliases([]);
      return;
    }
    const controller = new AbortController();
    void cachedGet<{ data: ProviderConnection[] }>(
      token,
      `/api/v1/admin/providers/connections?supplier=${encodeURIComponent(selected)}`,
      { signal: controller.signal },
    )
      .then(async (res) => {
        const scoped = (res?.data ?? []).filter((c) => (c.provider ?? c.supplier)?.id === selected);
        const pages = await Promise.all(
          scoped.map((c) =>
            cachedGet<{ data: ProviderModel[] }>(
              token,
              `/api/v1/admin/providers/connections/${encodeURIComponent(c.id)}/models`,
              { signal: controller.signal },
            ).catch(() => ({ data: [] as ProviderModel[] })),
          ),
        );
        if (!controller.signal.aborted)
          setConfiguredAliases(
            [
              ...new Set(
                pages.flatMap((p) =>
                  (p?.data ?? []).filter((m) => !m.capabilities?.video_schema).map((m) => m.alias),
                ),
              ),
            ].sort(),
          );
      })
      .catch(() => {
        if (!controller.signal.aborted) setConfiguredAliases([]);
      });
    return () => controller.abort();
  }, [dialog, offerId, selected, token]);
  useEffect(() => {
    const controller = new AbortController();
    const force = lastProvidersRevision.current !== revision;
    lastProvidersRevision.current = revision;
    const cached = token
      ? (peekCachedGet<{ data: Business[] }>(token, '/api/v1/admin/providers')?.data ?? null)
      : null;
    if (cached) {
      if (!force) setBusinesses(cached);
      setLoading(false);
    } else {
      setLoading(true);
    }
    void cachedGet<{ data: Business[] }>(token, '/api/v1/admin/providers', {
      signal: controller.signal,
      force,
    })
      .then((result) => {
        if (!controller.signal.aborted) {
          setBusinesses(result.data);
        }
      })
      .catch((reason) => {
        if (!controller.signal.aborted) setError(reason.message);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [token, revision]);
  useEffect(() => {
    if (!isProviderUuid) return;

    const controller = new AbortController();
    const force = lastAdminRevision.current !== revision;
    lastAdminRevision.current = revision;
    const cached = token ? (peekCachedGet<{ data: AdminData }>(token, adminPath)?.data ?? null) : null;
    if (cached && !force) {
      setData(cached);
    }
    const read = (refresh: boolean) =>
      cachedGet<{ data: AdminData }>(token, adminPath, { signal: controller.signal, force: refresh });
    // Retry only the idempotent summary read once. Never replay a payment.
    void read(force)
      .catch(async (reason) => {
        if (!usageOnly || controller.signal.aborted || !(reason instanceof ProviderRequestError) ||
            ![502, 503, 504].includes(reason.status)) throw reason;
        await new Promise((resolve) => window.setTimeout(resolve, 700));
        if (controller.signal.aborted) throw reason;
        return read(true);
      })
      .then((result) => {
        if (!controller.signal.aborted) setData(result.data);
      })
      .catch((reason) => {
        if (!controller.signal.aborted) setError(reason.message);
      });
    return () => controller.abort();
  }, [token, selected, revision, adminPath, usageOnly]);
  async function loadOfferDetails(targetId: string, targetAlias = '', replaceDraft = true, draftAlias = '') {
    offerRequest.current?.abort();
    const controller = new AbortController();
    offerRequest.current = controller;
    const sequence = ++offerReadSequence.current,
      scope = operationScope.current;
    setOfferLoad((previous) => ({
      token,
      supplier: selected,
      scope,
      offers: previous?.offers ?? [],
      ready: false,
      loading: true,
      conflict: previous?.conflict ?? false,
    }));
    setError('');
    try {
      const result = await request<{ data: AdminData & { offers: ProviderOffer[] } }>(
        token,
        `/api/v1/admin/providers/${selected}/administration?days=${period}`,
        'GET',
        undefined,
        controller.signal,
      );
      if (
        controller.signal.aborted ||
        sequence !== offerReadSequence.current ||
        scope !== operationScope.current
      )
        return;
      // Refresh through the authorized collection before editing an offer beyond the summary cap.
      const seen = new Set<string>();
      while (
        result.data.offers_has_more &&
        (targetId || targetAlias
          ? !result.data.offers.some((item) =>
              targetId ? item.id === targetId : item.model_alias === targetAlias,
            )
          : true)
      ) {
        const after = result.data.offers.at(-1)?.model_alias;
        if (!after || seen.has(after)) throw new Error('The offer list changed. Reload before saving.');
        seen.add(after);
        const page = await request<{ data: ProviderOffer[]; next_after: string | null }>(
          token,
          `/api/v1/admin/providers/${selected}/offers?limit=100&after=${encodeURIComponent(after)}`,
          'GET',
          undefined,
          controller.signal,
        );
        if (
          controller.signal.aborted ||
          sequence !== offerReadSequence.current ||
          scope !== operationScope.current
        )
          return;
        if (page.next_after === after || (page.next_after && !page.data.length))
          throw new Error('The offer list changed. Reload before saving.');
        result.data.offers.push(
          ...page.data.filter((item) => !result.data.offers.some((old) => old.id === item.id)),
        );
        result.data.offers_has_more = page.next_after !== null;
      }
      const offer = result.data.offers.find((item) =>
        targetId ? item.id === targetId : item.model_alias === (targetAlias || draftAlias),
      );
      if ((targetId || targetAlias) && (!offer || offer.rate_kind === 'media'))
        throw new Error('The current text rates could not be found. Reload before saving.');
      if (offer?.currency && currency && offer.currency !== currency)
        throw new Error(
          uiF('These saved rates use {0}. Publish new {1} terms without copying amounts across currencies.', [
            offer.currency,
            currency,
          ]),
        );
      const decimal = (value: string) => {
        const amount = BigInt(value),
          fraction = (amount % 1_000_000_000n).toString().padStart(9, '0').replace(/0+$/, '');
        return `${amount / 1_000_000_000n}${fraction ? `.${fraction}` : ''}`;
      };
      setData(result.data);
      if (replaceDraft) {
        setAlias(offer?.model_alias ?? draftAlias);
        if (draftAlias && offer) setOfferId(offer.id);
        setInputRate(offer?.prompt_rate != null ? decimal(offer.prompt_rate) : '');
        setCachedInputRate(offer?.cached_prompt_rate != null ? decimal(offer.cached_prompt_rate) : '');
        setOutputRate(offer?.completion_rate != null ? decimal(offer.completion_rate) : '');
      }
      setOfferLoad({
        token,
        supplier: selected,
        scope,
        offers: result.data.offers,
        ready: true,
        loading: false,
        conflict: false,
      });
    } catch (reason) {
      if (
        controller.signal.aborted ||
        sequence !== offerReadSequence.current ||
        scope !== operationScope.current
      )
        return;
      setError(reason instanceof Error ? reason.message : 'Could not reload agreed rates.');
      setOfferLoad((previous) => (previous ? { ...previous, ready: false, loading: false } : previous));
    }
  }
  function open(kind: string, selectedOfferId = '', draftAlias = '') {
    dialogOpener.current =
      offerActionButtons.current.get(selectedOfferId) ??
      (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    setError('');
    setNotice('');
    setDialog(kind);
    setOfferId(selectedOfferId);
    if (kind === 'offer') {
      setOfferLoad(null);
      if (!selectedOfferId) {
        setAlias('');
        setInputRate('');
        setCachedInputRate('');
        setOutputRate('');
      }
      void loadOfferDetails(selectedOfferId, '', true, draftAlias);
    }

    setOfferSnapshot(data?.offers?.find((item) => item.id === selectedOfferId) ?? null);
    setPaymentSubmitted(false);
    setPaymentKey(crypto.randomUUID());
    setReference('');
    setSettlementPreview(null);
    setSettlementPreviewError('');
    setSettlementCutoff(defaultSettlementCutoff());
    const payable = (data?.balances ?? []).filter(
      (balance) =>
        /^[A-Z]{3}$/.test(balance.currency) &&
        /^[0-9]+$/.test(balance.unpaid_nanos) &&
        BigInt(balance.unpaid_nanos) > 0n,
    );
    const preferred = payable.find((balance) => balance.currency === currency) ?? payable[0];
    setSettlementCurrency(preferred?.currency ?? '');
  }

  const selectedBusiness = businesses.find((item) => item.id === selected);
  const payableBalances = (data?.balances ?? []).filter(
    (balance) =>
      /^[A-Z]{3}$/.test(balance.currency) &&
      /^[0-9]+$/.test(balance.unpaid_nanos) &&
      BigInt(balance.unpaid_nanos) > 0n,
  );
  const sectionTitle = uiT(
    {
      overview: 'Models & discounts',
      usage: 'Analytics',
      models: internal ? 'Models' : 'Models & discounts',
      settlements: 'Settlements',
    }[section] ?? 'Providers',
  );
  const sectionAction =
    !internal && (section === 'usage' || section === 'settlements') ? (
      <div className="flex items-center gap-1.5">
        <Button
          type="button"
          size="icon-sm"
          variant="ghost"
          aria-label={uiT('Refresh', '刷新')}
          title={uiT('Refresh', '刷新')}
          disabled={loading || (selected !== '' && !data && !error)}
          onClick={() => setRevision((value) => value + 1)}
        >
          <IconRefresh size={16} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
        </Button>
        <Button
          variant="outline"
          size="sm"
          className="header-icon-action"
          aria-label={uiT('Record payment')}
          title={
            payableBalances.length === 0 && data ? uiT('No unpaid balance to record') : uiT('Record payment')
          }
          disabled={!data || payableBalances.length === 0}
          onClick={() => open('settlement')}
        >
          <Plus size={15} />
          <span>{uiT('Record payment')}</span>
        </Button>
      </div>
    ) : null;
  function nanos(value: string) {
    if (!/^\d+(\.\d{1,9})?$/.test(value.trim()))
      throw new Error('Rates require a nonnegative amount with at most 9 decimal places.');
    const [whole, fraction = ''] = value.trim().split('.');
    return (BigInt(whole) * 1_000_000_000n + BigInt(fraction.padEnd(9, '0'))).toString();
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (
      busy ||
      (dialog === 'offer' &&
        (!offerLoad?.ready ||
          offerLoad.loading ||
          offerLoad.conflict ||
          offerLoad.token !== token ||
          offerLoad.supplier !== selected ||
          offerLoad.scope !== operationScope.current))
    )
      return;
    const scope = operationScope.current;
    setBusy(true);
    setError('');
    let settlementNotice = '';
    try {
      if (dialog === 'offer') {
        const currentOffer = offerLoad?.offers.find((offer) => offer.model_alias === alias);
        await request(token, `/api/v1/admin/providers/${selected}/offers`, 'POST', {
          model_alias: alias,
          currency,
          prompt_rate: nanos(inputRate),
          cached_prompt_rate: cachedInputRate.trim() === '' ? null : nanos(cachedInputRate),
          completion_rate: nanos(outputRate),
          ...(currentOffer
            ? {
                purchase_request_fee_nanos: currentOffer.purchase_request_fee_nanos,
                reasoning_completion_rate: currentOffer.reasoning_completion_rate,
                cache_write_prompt_rate: currentOffer.cache_write_prompt_rate,
                context_tiers: currentOffer.context_tiers,
              }
            : {}),
          expected_revision: currentOffer?.revision ?? null,
        });
      }
      if (dialog === 'offer-enable' || dialog === 'offer-pause') {
        if (!offerSnapshot || offerSnapshot.id !== offerId)
          throw new Error('This offer is no longer available. Refresh and try again.');
        if (dialog === 'offer-enable')
          await request(token, `/api/v1/admin/providers/${selected}/offers/${offerId}/authorization`, 'PUT', {
            rate_revision: offerSnapshot.revision,
          });
        else
          await request(token, `/api/v1/admin/providers/${selected}/offers/${offerId}`, 'PATCH', {
            active: false,
          });
      }
      if (dialog === 'settlement') {
        const cutoffMs = settlementCutoffMs(settlementCutoff);
        if (
          !settlementPreview ||
          !settlementCurrency ||
          cutoffMs === null ||
          settlementPreview.currency !== settlementCurrency ||
          settlementPreview.cutoff_ms !== cutoffMs ||
          settlementPreview.entry_count === 0
        )
          throw new Error('Choose a currency and cutoff with unpaid earnings.');
        if (
          !reference.trim() ||
          /[\u0000-\u001f\u007f]/.test(reference) ||
          new TextEncoder().encode(reference).length > 200
        )
          throw new Error('Enter a payment reference (up to 200 characters).');
        if (!settlementReady || paymentNanos === null) return;
        const customAmountNanos =
          paymentNanos === BigInt(settlementPreview.amount_nanos) ? undefined : paymentNanos.toString();
        settlementPreviewRequest.current?.abort();
        setSettlementPreviewLoading(false);
        setPaymentSubmitted(true);
        let result: { data: SettlementResult };
        try {
          result = await request<{ data: SettlementResult }>(
            token,
            `/api/v1/admin/providers/${selected}/settlements`,
            'POST',
            {
              idempotency_key: paymentKey,
              payment_reference: reference,
              currency: settlementCurrency,
              cutoff_ms: cutoffMs,
              ...(customAmountNanos ? { amount_nanos: customAmountNanos } : {}),
            },
          );
        } catch (cause) {
          // Unlock fields on deterministic 4xx rejections so the user can fix input;
          // stay locked only on ambiguous network/5xx outcomes to keep idempotency safe.
          if (cause instanceof ProviderRequestError && cause.status >= 400 && cause.status < 500) {
            setPaymentSubmitted(false);
          }
          throw cause;
        }
        const recorded = result?.data;
        if (
          recorded &&
          typeof recorded.amount_nanos === 'string' &&
          /^[0-9]+$/.test(recorded.amount_nanos) &&
          typeof recorded.entry_count === 'number' &&
          Number.isSafeInteger(recorded.entry_count) &&
          recorded.entry_count > 0 &&
          typeof recorded.remaining_unpaid_nanos === 'string' &&
          /^[0-9]+$/.test(recorded.remaining_unpaid_nanos)
        ) {
          settlementNotice = uiF(
            'Recorded {0} across {1} unpaid earnings. {2} remains unpaid in {3}. No funds were transferred.',
            [
              money(recorded.amount_nanos, settlementCurrency),
              recorded.entry_count.toLocaleString(readUILocale()),
              money(recorded.remaining_unpaid_nanos, settlementCurrency),
              settlementCurrency,
            ],
          );
        }
      }
      if (scope !== operationScope.current) return;
      setNotice(
        dialog === 'settlement'
          ? settlementNotice || uiT('External payment recorded. No funds were transferred.')
          : dialog === 'offer-enable'
            ? uiT('Offer enabled. Provider access and customer selling prices remain separate.')
            : dialog === 'offer-pause'
              ? uiT('Offer paused.')
              : uiT('Provider configuration saved.'),
      );
      setDialog('');
      setRevision((value) => value + 1);
    } catch (reason) {
      if (scope !== operationScope.current) return;
      if (dialog === 'offer' && reason instanceof ProviderRequestError && reason.status === 409)
        setOfferLoad((previous) => (previous ? { ...previous, conflict: true } : previous));
      setError(
        dialog === 'offer' && reason instanceof ProviderRequestError && reason.status === 409
          ? 'These agreed rates changed. Reload the saved rates before saving again.'
          : reason instanceof Error
            ? reason.message
            : 'Change could not be saved.',
      );
    } finally {
      if (scope === operationScope.current) setBusy(false);
    }
  }
  const emptyLedger = data?.balances?.length === 0 && data?.settlements?.length === 0;
  const emptyUsageData =
    data?.consumption?.length === 0 &&
    (!Array.isArray(data?.media_consumption) || data.media_consumption.length === 0);
  const emptyAnalytics = section === 'usage' && emptyUsageData && (internal || emptyLedger);
  const emptySettlements = section === 'settlements' && !internal && emptyLedger;
  const sectionDescription = {
    overview: internal
      ? 'Choose which imported models are enabled.'
      : 'Choose which models are available on this platform and optionally set a discount off upstream standard prices (default: no discount).',
    models: '',
    usage: '',
    settlements: 'Outstanding balances and confirmed payments to this provider.',
  }[section];
  const settlementBalance = payableBalances.find((balance) => balance.currency === settlementCurrency);
  const settlementCutoffValue = settlementCutoffMs(settlementCutoff);
  const paymentNanos = (() => {
    if (!settlementPreview || !settlementAmount.trim()) return null;
    try {
      const n = BigInt(amountToNanos(settlementAmount.trim(), false));
      return n > 0n && n <= BigInt(settlementPreview.amount_nanos) ? n : null;
    } catch {
      return null;
    }
  })();
  const remainingNanos =
    paymentNanos !== null && settlementPreview
      ? BigInt(settlementPreview.remaining_unpaid_nanos) +
        BigInt(settlementPreview.amount_nanos) -
        paymentNanos
      : null;
  const settlementReady =
    dialog === 'settlement' &&
    paymentNanos !== null &&
    !settlementPreviewLoading &&
    !settlementPreviewError &&
    settlementPreview !== null &&
    settlementPreview.currency === settlementCurrency &&
    settlementPreview.cutoff_ms === settlementCutoffValue &&
    settlementPreview.entry_count > 0;
  return (
    <>
      {sectionDescription && !emptyAnalytics && !emptySettlements && (
        <div className="supplier-section-heading">
          <p>{uiT(sectionDescription)}</p>
        </div>
      )}
      <PageHeader
        title={sectionTitle}
        action={businesses.length > 0 && <div className="provider-header-actions">{sectionAction}</div>}
      />

      {notice && (
        <p role="status" className="provider-message">
          {uiT(notice)}
        </p>
      )}
      {error && !dialog && (
        <p role="alert" className="provider-message">
          {uiT(error)}{' '}
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              setError('');
              setRevision((value) => value + 1);
            }}
          >
            {uiT('Retry')}
          </Button>
        </p>
      )}
      {loading || (selected && !data && !error) ? (
        <WorkspaceShellSkeleton label={uiT('Loading providers…')} />
      ) : error && !data ? null : businesses.length === 0 ? (
        <section className="panel provider-access-message">
          <Building2 size={28} aria-hidden="true" />
          <h2>{uiT('No providers yet')}</h2>
          <p>
            {internal
              ? uiT('Add a provider to manage its API keys and models.')
              : uiT('Add a provider to manage its models, pricing, and payments.')}
          </p>
          <Button asChild>
            <Link to="/admin/providers">{uiT('Providers')}</Link>
          </Button>
        </section>
      ) : (
        <section className="provider-admin-panel supplier-admin-surface" data-section={section}>
          {section === 'overview' && selectedBusiness && (
            <div className="provider-admin-block">
              <div className="provider-admin-section-heading">
                <h2>{uiT('API connection')}</h2>
              </div>
              <p className="px-6 pb-4 text-sm text-muted-foreground">
                {internal
                  ? uiT(
                      'Niu attempts to discover models when you connect. A saved API key does not verify access to the Provider.',
                    )
                  : uiT(
                      'Start here to connect models. Saved configuration does not verify the upstream credential or guarantee that a customer can send a request.',
                    )}
              </p>
              <ShadcnTable className="table-fixed [&_td]:whitespace-normal [&_td]:break-words [&_th]:whitespace-normal">
                <TableHeader>
                  <TableRow>
                    <TableHead>{uiT('Setup step')}</TableHead>
                    <TableHead>{uiT('Status')}</TableHead>
                    <TableHead>{uiT('Action')}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  <TableRow>
                    <TableCell>{uiT('1. Connect upstream API key')}</TableCell>
                    <TableCell>
                      {selectedBusiness.enabled_api_keys == null
                        ? uiT('Not checked')
                        : uiF('{0} enabled · {1} saved', [
                            selectedBusiness.enabled_api_keys,
                            selectedBusiness.api_keys ?? 0,
                          ])}
                    </TableCell>
                    <TableCell>
                      <Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left">
                        <Link
                          to={`/admin/providers/${providerPathSegment(businesses.find((item) => item.id === selected) ?? { id: selected })}/keys`}
                        >
                          {!selectedBusiness.api_keys ? uiT('Connect API key') : uiT('Manage connections')}
                        </Link>
                      </Button>
                    </TableCell>
                  </TableRow>
                  <TableRow>
                    <TableCell>
                      {internal ? uiT('2. Review discovered models') : uiT('2. Add & enable model routes')}
                    </TableCell>
                    <TableCell>
                      {selectedBusiness.enabled_model_routes == null
                        ? uiT('Not checked')
                        : uiF('{0} enabled · {1} saved', [
                            selectedBusiness.enabled_model_routes,
                            selectedBusiness.models ?? 0,
                          ])}
                    </TableCell>
                    <TableCell>
                      <Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left">
                        <Link
                          to={`/admin/providers/${providerPathSegment(businesses.find((item) => item.id === selected) ?? { id: selected })}/models`}
                        >
                          {internal ? uiT('View models') : uiT('Configure models')}
                        </Link>
                      </Button>
                    </TableCell>
                  </TableRow>
                  {!internal && (
                    <TableRow>
                      <TableCell>{uiT('3. Approve commercial purchase offers')}</TableCell>
                      <TableCell>
                        {selectedBusiness.ready_offers == null
                          ? uiT('Not checked')
                          : uiF('{0} ready · {1} configured', [
                              selectedBusiness.ready_offers,
                              selectedBusiness.offers ?? 0,
                            ])}
                      </TableCell>
                      <TableCell>
                        <Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left">
                          <Link
                            to={`/admin/providers/${providerPathSegment(businesses.find((item) => item.id === selected) ?? { id: selected })}/models?view=text`}
                          >
                            {uiT('Review offers')}
                          </Link>
                        </Button>
                      </TableCell>
                    </TableRow>
                  )}
                  {!internal && (
                    <TableRow>
                      <TableCell>{uiT('4. Set customer selling prices')}</TableCell>
                      <TableCell>{uiT('Platform-wide prices')}</TableCell>
                      <TableCell>
                        <Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left">
                          <Link to="/admin/pricing">{uiT('Pricing')}</Link>
                        </Button>
                      </TableCell>
                    </TableRow>
                  )}
                </TableBody>
              </ShadcnTable>
            </div>
          )}
          {!internal && section === 'overview' && (
            <div className="provider-admin-block">
              <div className="provider-admin-section-heading">
                <h2>{uiT('Model offers')}</h2>
                <Button asChild variant="ghost">
                  <Link
                    to={`/admin/providers/${encodeURIComponent(providerPathSegment(businesses.find((item) => item.id === selected) ?? { id: selected }))}/models`}
                  >
                    {uiT('Models')}
                  </Link>
                </Button>
              </div>
              <div className="provider-balance-list">
                <div className="provider-balance-row">
                  <div>
                    <span>{data?.offers_has_more ? uiT('Loaded text offers') : uiT('Text offers')}</span>
                    <strong>{textOffers.length}</strong>
                  </div>
                  <div>
                    <span>{data?.offers_has_more ? uiT('Loaded media offers') : uiT('Media offers')}</span>
                    <strong>{mediaOffers.length}</strong>
                  </div>
                  <div>
                    <span>{data?.offers_has_more ? uiT('Loaded active offers') : uiT('Active offers')}</span>
                    <strong>
                      {(data?.offers ?? []).filter((offer) => offer.active && offer.route_ready).length}
                    </strong>
                  </div>
                </div>
              </div>
            </div>
          )}
          {section === 'models' && (
            <div className="provider-admin-block space-y-5">
              <div className="flex flex-wrap items-center justify-between gap-3 border-b pb-4">
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  <Button asChild variant="ghost" size="sm">
                    <Link
                      to={`/admin/providers/${providerPathSegment(selectedBusiness ?? { id: selected })}`}
                    >
                      <IconArrowLeft size={15} aria-hidden="true" />
                      <span>{uiT('Models and costs', '返回模型与成本')}</span>
                    </Link>
                  </Button>
                  {!internal && (
                    <div className="flex items-center gap-1 border-l border-border/60 pl-2">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-pressed={pricingTab !== 'media'}
                        onClick={() => setPricingTab('text')}
                      >
                        {uiT('Procurement agreements', '采购约定')}
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        aria-pressed={pricingTab === 'media'}
                        onClick={() => setPricingTab('media')}
                      >
                        {uiT('Media pricing', '媒体定价')}
                      </Button>
                    </div>
                  )}
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {pricingTab === 'media' && !internal ? (
                    <Button type="button" size="sm" onClick={() => setMediaRateModel(search.get('q') || '')}>
                      <Plus size={15} aria-hidden="true" />
                      <span>{uiT('Publish media prices', '发布媒体价格')}</span>
                    </Button>
                  ) : search.get('q') ? (
                    <Button size="sm" onClick={() => open('offer', '', search.get('q') ?? '')}>
                      {uiT('Review unit prices', '核对单价')}
                    </Button>
                  ) : null}
                </div>
              </div>
              {pricingTab === 'media' && !internal ? (
                <MediaRateHistory
                  key={selected}
                  token={token}
                  supplier={selected}
                  allowPublish={false}
                  showConfiguredModels
                  refreshSignal={mediaRateVersion}
                />
              ) : (
                !internal && selected && (
                  <ProviderProcurementAgreements
                    key={`agreements:${selected}`}
                    token={token}
                    providerId={selected}
                    refreshSignal={revision}
                    onChanged={() => setRevision((value) => value + 1)}
                  />
                )
              )}
            </div>
          )}
          {section === 'usage' && (
            <>
              {(!emptyAnalytics || period !== 90) && (
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {[7, 30, 90].map((days) => (
                      <Button
                        key={days}
                        size="sm"
                        aria-pressed={period === days}
                        variant="outline"
                        onClick={() =>
                          setSearch((current) => {
                            current.set('days', String(days));
                            return current;
                          })
                        }
                      >
                        {uiT(`Last ${days} days`, `最近 ${days} 天`)}
                      </Button>
                    ))}
                  </div>
                  {Boolean(data?.consumption.length || data?.media_consumption?.length) && (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => data && exportConsumption(data, period, internal)}
                    >
                      {uiT('Export usage CSV', '导出用量 CSV')}
                    </Button>
                  )}
                </div>
              )}
              {emptyAnalytics ? (
                <Empty className="min-h-60 bg-transparent py-14">
                  <EmptyHeader>
                    <EmptyMedia variant="icon">
                      <IconReceipt size={18} aria-hidden="true" />
                    </EmptyMedia>
                    <EmptyTitle>{uiT('No usage or settlements yet', '暂无用量与结算记录')}</EmptyTitle>
                    <EmptyDescription>
                      {uiT(
                        'Usage, accrued payables, and payment records will appear here once requests run through this provider.',
                        '有请求经由该供应商执行后，用量、应付费用与付款记录会显示在这里。',
                      )}
                    </EmptyDescription>
                  </EmptyHeader>
                </Empty>
              ) : (
                <>
                  {(Boolean(data?.consumption?.length) ||
                    (Array.isArray(data?.media_consumption) && data.media_consumption.length === 0)) && (
                    <div className="provider-admin-section-heading">
                      <h2>{uiT('Consumption by model')} · {uiT(`Last ${period} days`, `最近 ${period} 天`)}</h2>
                    </div>
                  )}
                  {data?.consumption?.length ? (
                    <div className="table-wrap">
                      <ShadcnTable className="provider-ledger provider-usage-rows">
                        <TableHeader>
                          <TableRow>
                            <TableHead>{uiT('Model')}</TableHead>
                            <TableHead className="text-right">{uiT('Requests')}</TableHead>
                            <TableHead className="text-right">{uiT('Input / output tokens')}</TableHead>
                            {!internal && (
                              <>
                                <TableHead className="text-right">{uiT('Accrued charges')}</TableHead>
                                <TableHead className="text-right">{uiT('Unpaid')}</TableHead>
                              </>
                            )}
                          </TableRow>
                        </TableHeader>
                        <TableBody>
                          {textUsageByModel(data).map((row) => (
                            <TableRow key={JSON.stringify([row.model_alias, row.currency])}>
                              <TableCell data-label={uiT('Model')}>{row.model_alias}</TableCell>
                              <TableCell data-label={uiT('Requests')} className="text-right tabular-nums">
                                {Number(row.requests).toLocaleString(readUILocale())}
                              </TableCell>
                              <TableCell data-label={uiT('Input / output tokens')} className="text-right tabular-nums">
                                {(BigInt(row.prompt_tokens) + BigInt(row.completion_tokens)).toLocaleString(
                                  readUILocale(),
                                )}{' '}
                                ({BigInt(row.prompt_tokens).toLocaleString(readUILocale())} /{' '}
                                {BigInt(row.completion_tokens).toLocaleString(readUILocale())})
                              </TableCell>
                              {!internal && (
                                <>
                                  <TableCell data-label={uiT('Accrued charges')} className="text-right tabular-nums">
                                    {money(row.amount_nanos, row.currency)}
                                  </TableCell>
                                  <TableCell data-label={uiT('Unpaid')} className="text-right tabular-nums">
                                    {money(row.unpaid_nanos, row.currency)}
                                  </TableCell>
                                </>
                              )}
                            </TableRow>
                          ))}
                        </TableBody>
                      </ShadcnTable>
                    </div>
                  ) : Array.isArray(data?.media_consumption) && data.media_consumption.length === 0 ? (
                    <Empty className="supplier-ledger-empty">
                      <EmptyHeader>
                        <EmptyMedia variant="icon">
                          <Building2 size={18} aria-hidden="true" />
                        </EmptyMedia>
                        <EmptyTitle>{uiT('No usage for this period', '所选时段没有用量')}</EmptyTitle>
                      </EmptyHeader>
                    </Empty>
                  ) : null}
                  <MediaConsumption records={data?.media_consumption} administrator internal={internal} />
                </>
              )}
            </>
          )}
          {!internal && section === 'settlements' && emptySettlements ? (
            <Empty className="min-h-52 bg-transparent py-14">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <IconReceipt size={18} aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle>{uiT('No payables or payments yet', '暂无应付或付款记录')}</EmptyTitle>
                <EmptyDescription>
                  {uiT('Balances and confirmed payments appear here once requests run.', '请求执行后，应付余额与付款记录会显示在这里。')}
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <>
          {!internal && (section === 'overview' || section === 'settlements') && (
            <div className="provider-admin-block">
              <div className="provider-admin-section-heading">
                <h2>{uiT('Provider payables · all periods', '供应商应付 · 全部时段')}</h2>
              </div>
              <div className="provider-balance-list">
                {data?.balances?.length ? (
                  data.balances.map((balance) => (
                    <div className="provider-balance-row" key={balance.currency}>
                      <div>
                        <span>
                          {uiT('Accrued ·')} {balance.currency}
                        </span>
                        <strong>{money(balance.earned_nanos, balance.currency)}</strong>
                      </div>
                      <div>
                        <span>{uiT('Unpaid')}</span>
                        <strong>{money(balance.unpaid_nanos, balance.currency)}</strong>
                      </div>
                      <div>
                        <span>{uiT('Paid')}</span>
                        <strong>{money(balance.paid_nanos, balance.currency)}</strong>
                      </div>
                    </div>
                  ))
                ) : (
                  <Empty className="provider-inline-empty min-h-28 py-6">
                    <EmptyHeader>
                      <EmptyMedia variant="icon">
                        <Building2 size={18} aria-hidden="true" />
                      </EmptyMedia>
                      <EmptyDescription>{uiT('No provider charges recorded yet.')}</EmptyDescription>
                    </EmptyHeader>
                  </Empty>
                )}
              </div>
            </div>
          )}
          {!internal && section === 'settlements' && isProviderUuid && (
            <ProviderPayableBreakdowns
              token={token}
              providerId={selected}
              refreshSignal={revision}
              onReconciled={() => setRevision((value) => value + 1)}
            />
          )}
          {!internal && section === 'settlements' && (
            <>
              <div className="provider-admin-section-heading">
                <h2>{uiT('Payment history')}</h2>
              </div>
              {data?.settlements?.length ? (
                <div className="table-wrap">
                  <ShadcnTable className="provider-ledger provider-usage-rows">
                    <TableHeader>
                      <TableRow>
                        <TableHead>{uiT('Date')}</TableHead>
                        <TableHead>{uiT('Payment reference')}</TableHead>
                        <TableHead className="text-right">{uiT('Amount')}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {data.settlements.map((row) => (
                        <TableRow key={row.id}>
                          <TableCell data-label={uiT('Date')}>{new Date(row.created_at).toLocaleDateString(readUILocale())}</TableCell>
                          <TableCell data-label={uiT('Payment reference')}>{row.payment_reference}</TableCell>
                          <TableCell data-label={uiT('Amount')} className="text-right tabular-nums">
                            {money(row.amount_nanos, row.currency)}
                          </TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </ShadcnTable>
                </div>
              ) : (
                <Empty className="supplier-ledger-empty">
                  <EmptyHeader>
                    <EmptyMedia variant="icon">
                      <IconReceipt size={18} aria-hidden="true" />
                    </EmptyMedia>
                    <EmptyTitle>{uiT('No payments recorded')}</EmptyTitle>
                  </EmptyHeader>
                </Empty>
              )}
            </>
          )}
            </>
          )}
        </section>
      )}
      {mediaRateModel !== null && (
        <MediaRatePublisher
          key={`${selected}:${mediaRateModel}`}
          token={token}
          supplier={selected}
          initialModel={mediaRateModel}
          onClose={() => setMediaRateModel(null)}
          onSaved={() => {
            setMediaRateModel(null);
            setRevision((value) => value + 1);
            setMediaRateVersion((value) => value + 1);
            setNotice(uiT('Media rate saved.'));
          }}
        />
      )}
      <Dialog
        open={Boolean(dialog)}
        onOpenChange={(value) => {
          if (!value && !busy) {
            offerRequest.current?.abort();
            offerReadSequence.current += 1;
            setDialog('');
            setSearch(
              (current) => {
                current.delete('create');
                return current;
              },
              { replace: true },
            );
          }
        }}
      >
        <DialogContent
          className="niu-modal vendor-dialog"
          showCloseButton={false}
          onCloseAutoFocus={(event) => {
            const opener = dialogOpener.current;
            if (!opener?.isConnected || opener === document.body) return;
            event.preventDefault();
            opener.focus();
          }}
        >
          <DialogHeader className="niu-modal-heading flex-row items-start justify-between text-left">
            <div>
              <DialogTitle>
                {dialog === 'settlement'
                  ? uiT('Record payment', '记录付款')
                  : uiT(
                      {
                        create: 'New provider',
                        offer: offerId ? 'Edit agreed rates' : 'Set agreed rates',
                        'offer-enable': 'Enable offer',
                        'offer-pause': 'Pause offer',
                      }[dialog] ?? '',
                    )}
              </DialogTitle>
              <DialogDescription>
                {dialog === 'offer'
                  ? uiT('Provider payments for model usage.')
                  : dialog === 'settlement'
                    ? uiT(
                        'Record a confirmed external payment against unpaid payables.',
                        '登记已完成的外部付款并按时间顺序核销供应商未付余额。',
                      )
                    : uiT('Provider management')}
              </DialogDescription>
            </div>
            <DialogClose className="niu-modal-close" aria-label={uiT('Close dialog')}>
              <X size={18} />
            </DialogClose>
          </DialogHeader>
          {error && (
            <p role="alert" className="text-sm text-destructive">
              {uiT(error)}
            </p>
          )}
          {dialog === 'offer' && (
            <>
              {offerLoad?.loading && (
                <ListRowsSkeleton rows={2} label={uiT('Loading current agreed rates…')} />
              )}
              {(offerLoad?.conflict || !offerLoad?.ready) && !offerLoad?.loading && (
                <div className="space-y-2">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={() =>
                      void loadOfferDetails(
                        offerId,
                        offerLoad?.conflict ? alias : '',
                        Boolean(offerId) || Boolean(offerLoad?.conflict),
                      )
                    }
                  >
                    {uiT('Reload saved rates')}
                  </Button>
                  <p className="text-sm text-muted-foreground">
                    {offerId || offerLoad?.conflict
                      ? uiT('Reloading replaces your unsaved changes.')
                      : uiT('Reloading preserves your unsaved values.')}
                  </p>
                </div>
              )}
            </>
          )}
          <form
            onSubmit={(event) => void submit(event)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && event.target instanceof HTMLInputElement) event.preventDefault();
            }}
            className="provider-admin-form"
          >
            {dialog === 'offer' && (
              <>
                <div className="grid gap-2">
                  <div className="flex items-center justify-between gap-2">
                    <Label htmlFor="supplier-offer-alias">{uiT('Existing upstream model alias')}</Label>
                    {!offerId && configuredAliases.length > 0 && (
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            disabled={busy || offerLoad?.loading}
                          >
                            <span>{uiT('Choose configured model')}</span>
                            <ChevronDown size={14} />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="max-h-64 overflow-y-auto">
                          <DropdownMenuRadioGroup value={alias} onValueChange={setAlias}>
                            {configuredAliases.map((item) => (
                              <DropdownMenuRadioItem key={item} value={item}>
                                {item}
                              </DropdownMenuRadioItem>
                            ))}
                          </DropdownMenuRadioGroup>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    )}
                  </div>
                  <Input
                    id="supplier-offer-alias"
                    disabled={busy || offerLoad?.loading}
                    required
                    maxLength={200}
                    value={alias}
                    readOnly={Boolean(offerId)}
                    onChange={(event) => setAlias(event.target.value)}
                  />
                </div>
                <p className="text-sm text-muted-foreground">
                  {uiT('Prices in')} {currency || uiT('the platform currency (configure in Admin)')}.
                </p>
                <div className="grid gap-4 sm:grid-cols-2">
                  <div className="grid gap-2">
                    <Label htmlFor="supplier-input-rate">{uiT('Input payout per million tokens')}</Label>
                    <Input
                      id="supplier-input-rate"
                      disabled={busy || offerLoad?.loading}
                      required
                      inputMode="decimal"
                      value={inputRate}
                      onChange={(event) => setInputRate(event.target.value)}
                    />
                  </div>
                  <div className="grid gap-2">
                    <Label htmlFor="supplier-output-rate">{uiT('Output payout per million tokens')}</Label>
                    <Input
                      id="supplier-output-rate"
                      disabled={busy || offerLoad?.loading}
                      required
                      inputMode="decimal"
                      value={outputRate}
                      onChange={(event) => setOutputRate(event.target.value)}
                    />
                  </div>
                </div>
                <div className="grid gap-2">
                  <Label htmlFor="supplier-cached-input-rate">
                    {uiT('Cache read payout per million tokens')}
                  </Label>
                  <Input
                    id="supplier-cached-input-rate"
                    disabled={busy || offerLoad?.loading}
                    inputMode="decimal"
                    aria-describedby="supplier-cached-input-help"
                    value={cachedInputRate}
                    onChange={(event) => setCachedInputRate(event.target.value)}
                  />
                  <p id="supplier-cached-input-help" className="text-xs text-muted-foreground">
                    {uiT('Blank uses the input rate; 0 is free.', '留空沿用输入单价；填 0 表示免费。')}
                  </p>
                </div>
                <p className="text-xs text-muted-foreground">
                  {uiT('Applies to future requests only.', '仅对后续请求生效。')}
                </p>
              </>
            )}
            {dialog === 'settlement' && (
              <>
                <p className="text-xs text-muted-foreground">
                  {uiT(
                    'Logs a completed external payment (no transfer sent). Oldest unpaid items clear first.',
                    '仅登记已完成的外部付款（不会发起转账），按时间先后核销。',
                  )}
                </p>
                {payableBalances.length === 0 ? (
                  <Empty className="provider-inline-empty min-h-28 py-5">
                    <EmptyHeader>
                      <EmptyMedia variant="icon">
                        <IconReceipt size={18} aria-hidden="true" />
                      </EmptyMedia>
                      <EmptyDescription>
                        {uiT('No unpaid earnings are available to settle.')}
                      </EmptyDescription>
                    </EmptyHeader>
                  </Empty>
                ) : (
                  <>
                    <div className="grid gap-2">
                      <Label htmlFor="settlement-currency">{uiT('Currency')}</Label>
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button
                            id="settlement-currency"
                            variant="outline"
                            className="w-full justify-between font-normal"
                            disabled={busy || paymentSubmitted}
                          >
                            <span>{settlementCurrency || uiT('Choose currency')}</span>
                            <span className="flex items-center gap-2 text-muted-foreground">
                              {settlementBalance && money(settlementBalance.unpaid_nanos, settlementCurrency)}
                              <ChevronDown size={16} />
                            </span>
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent
                          align="start"
                          className="w-[var(--radix-dropdown-menu-trigger-width)]"
                        >
                          <DropdownMenuRadioGroup
                            value={settlementCurrency}
                            onValueChange={setSettlementCurrency}
                          >
                            {payableBalances.map((balance) => (
                              <DropdownMenuRadioItem key={balance.currency} value={balance.currency}>
                                {balance.currency} · {money(balance.unpaid_nanos, balance.currency)}
                              </DropdownMenuRadioItem>
                            ))}
                          </DropdownMenuRadioGroup>
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </div>
                    <div className="grid gap-2">
                      <Label htmlFor="settlement-cutoff">{uiT('Earnings through')}</Label>
                      <Input
                        id="settlement-cutoff"
                        type="date"
                        required
                        disabled={busy || paymentSubmitted}
                        value={settlementCutoff}
                        onChange={(event) => setSettlementCutoff(event.target.value)}
                      />
                      <p className="text-xs text-muted-foreground">
                        {uiT(
                          'Includes unpaid earnings through the end of this local date.',
                          '包含该日期当天及之前的未付金额。',
                        )}
                      </p>
                    </div>
                    <div
                      className="provider-payment-selection"
                      aria-live="polite"
                      aria-busy={settlementPreviewLoading}
                    >
                      {settlementPreviewLoading && (
                        <ListRowsSkeleton rows={1} label={uiT('Calculating unpaid earnings…')} />
                      )}
                      {settlementPreviewError && (
                        <div className="space-y-2">
                          <p role="alert" className="text-sm text-destructive">{uiT(settlementPreviewError)}</p>
                          <Button
                            type="button"
                            variant="outline"
                            disabled={busy || paymentSubmitted}
                            onClick={() => setSettlementPreviewReload((value) => value + 1)}
                          >
                            {uiT('Retry preview')}
                          </Button>
                        </div>
                      )}
                      {settlementPreview && !settlementPreviewLoading && !settlementPreviewError && (
                        <dl className="space-y-2 text-sm">
                          {settlementBalance && (
                            <div className="flex flex-wrap items-center justify-between gap-2">
                              <dt className="text-muted-foreground">
                                {uiF('Current unpaid ({0})', [settlementPreview.currency])}
                              </dt>
                              <dd className="font-medium tabular-nums">
                                {money(settlementBalance.unpaid_nanos, settlementPreview.currency)}
                              </dd>
                            </div>
                          )}
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <dt className="text-muted-foreground">
                              {uiT('Payment to record', '本次登记付款')}
                            </dt>
                            <dd className="font-semibold tabular-nums">
                              {paymentNanos === null
                                ? '—'
                                : money(paymentNanos.toString(), settlementPreview.currency)}
                            </dd>
                          </div>
                          {settlementPreview.entry_count > 0 ? (
                            <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-2">
                              <dt className="text-muted-foreground">
                                {uiT('Estimated remaining unpaid after recording')}
                              </dt>
                              <dd className="font-medium tabular-nums">
                                {remainingNanos === null
                                  ? '—'
                                  : money(remainingNanos.toString(), settlementPreview.currency)}
                              </dd>
                            </div>
                          ) : (
                            <div className="space-y-1 border-t pt-2 text-muted-foreground">
                              <p>{uiT('No unpaid earnings match this cutoff.')}</p>
                              <p className="text-xs">
                                {uiT(
                                  'Earlier or later unpaid earnings remain unchanged.',
                                  '其他日期的未付余额保持不变。',
                                )}
                              </p>
                            </div>
                          )}
                        </dl>
                      )}
                    </div>
                    {settlementPreview && settlementPreview.entry_count > 0 && (
                      <div className="grid gap-2">
                        <Label htmlFor="settlement-amount">
                          {uiF('Payment amount ({0})', [settlementPreview.currency])}
                        </Label>
                        <Input
                          id="settlement-amount"
                          inputMode="decimal"
                          required
                          disabled={busy || paymentSubmitted}
                          aria-invalid={paymentNanos === null}
                          value={settlementAmount}
                          placeholder={amountFromNanos(settlementPreview.amount_nanos)}
                          onChange={(event) => setSettlementAmount(event.target.value)}
                        />
                        {paymentNanos === null && (
                          <p role="alert" className="text-sm text-destructive">
                            {uiT(
                              'Enter a positive amount up to the unpaid total.',
                              '请输入大于零且不超过截止日未付余额的金额。',
                            )}
                          </p>
                        )}
                        <p className="text-xs text-muted-foreground">
                          {uiT(
                            `Max ${money(settlementPreview.amount_nanos, settlementPreview.currency)}. Lower amounts leave the rest unpaid.`,
                            `最高 ${money(settlementPreview.amount_nanos, settlementPreview.currency)}，少于此金额则余款保留为未付。`,
                          )}
                        </p>
                      </div>
                    )}
                    <div className="grid gap-2">
                      <Label htmlFor="settlement-reference">{uiT('External payment reference')}</Label>
                      <Input
                        id="settlement-reference"
                        required
                        maxLength={200}
                        placeholder={uiT('e.g. Wire ref or invoice #', '例如：汇款单号或账单号')}
                        disabled={busy || paymentSubmitted}
                        value={reference}
                        onChange={(event) => setReference(event.target.value)}
                      />
                    </div>
                    {paymentSubmitted && !busy && (
                      <p className="text-xs text-muted-foreground" role="status">
                        {uiT('Previous request did not confirm. Retry checks the same reference safely, or close to start over.', '上次提交未确认。重试会安全核对同一单号，或关闭重新填写。')}
                      </p>
                    )}
                  </>
                )}
              </>
            )}
            {(dialog === 'offer-enable' || dialog === 'offer-pause') && offerSnapshot && (
              <>
                <p>{offerSnapshot.model_alias}</p>
                <p>
                  {dialog === 'offer-enable'
                    ? uiT(
                        'Enable this offer at its current agreed rates. A working Provider connection, customer selling price and workspace authorization are still required; upstream access is not verified.',
                      )
                    : uiT(
                        'Pause this offer to stop new requests using it. Existing requests and billing records remain available.',
                      )}
                </p>
                {offerSnapshot.rate_kind !== 'media' && (
                  <p>
                    {uiT('Input / 1M tokens')}: {money(offerSnapshot.prompt_rate, offerSnapshot.currency)} ·{' '}
                    {uiT('Output / 1M tokens')}:{' '}
                    {money(offerSnapshot.completion_rate, offerSnapshot.currency)}
                    {offerSnapshot.purchase_request_fee_nanos && offerSnapshot.purchase_request_fee_nanos !== '0' &&
                      ` · ${uiT('Request fee', '请求费')} ${money(offerSnapshot.purchase_request_fee_nanos, offerSnapshot.currency)}`}
                  </p>
                )}
                {dialog === 'offer-enable' &&
                  (offerSnapshot.rate_kind === 'media' ||
                    offerSnapshot.cached_prompt_rate != null ||
                    offerSnapshot.cache_write_prompt_rate != null ||
                    offerSnapshot.reasoning_completion_rate != null ||
                    !!offerSnapshot.context_tiers?.length) && (
                    <p>
                      {uiT('Additional rates or tiers may apply. Review all saved rates before enabling.')}
                    </p>
                  )}
              </>
            )}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={busy} onClick={() => setDialog('')}>
                {uiT('Cancel', '取消')}
              </Button>
              <Button
                type="submit"
                variant={dialog === 'offer-pause' ? 'destructive' : 'default'}
                disabled={
                  busy ||
                  (dialog === 'offer' &&
                    (!offerLoad?.ready ||
                      offerLoad.loading ||
                      offerLoad.conflict ||
                      offerLoad.token !== token ||
                      offerLoad.supplier !== selected ||
                      offerLoad.scope !== operationScope.current)) ||
                  (dialog === 'settlement' && !settlementReady)
                }
              >
                {busy
                  ? uiT('Saving…')
                  : dialog === 'settlement'
                    ? uiT('Record payment', '记录付款')
                    : dialog === 'offer-enable'
                      ? uiT('Enable offer')
                      : dialog === 'offer-pause'
                        ? uiT('Pause offer')
                        : uiT('Save')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </>
  );
}
