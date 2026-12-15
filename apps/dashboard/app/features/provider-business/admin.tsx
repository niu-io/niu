import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import ProviderModels from './ProviderModels';
import MediaConsumption, { type MediaConsumptionRecord } from './MediaConsumption';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useProviderParams, providerPathSegment } from '@/shell/provider-route';
import { IconBuildings as Building2, IconChevronDown as ChevronDown, IconPlus as Plus, IconReceipt, IconShieldCheck as ShieldCheck, IconX as X } from "@tabler/icons-react";
import { Table as ShadcnTable, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import { useDashboardContext } from "@/shell/dashboard-context";
import ProviderEditor, { type ProviderConnectionCreate } from "@/features/providers/components/ProviderEditor";
import PageHeader, { PageHeaderTabsTargetContext } from "@/components/PageHeader";
import { ListRowsSkeleton, WorkspaceShellSkeleton } from "@/components/PageSkeletons";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { cachedGet, peekCachedGet, request, writeMayHaveCommitted, ProviderRequestError, type ProviderConnection, type ProviderCostReconciliation, type ProviderModel } from "@/features/providers/api";
import { formatKeyIdentity } from "@/features/providers/components/key-display";
import { formatBalanceMoney, money } from "@/lib/money";
import MediaRateHistory from "./MediaRateHistory";
import MediaRatePublisher from "./MediaRatePublisher";
import AccountProcurementTermsSection from "./AccountProcurementTermsSection";
import type { ProviderOffer } from "@niu-io/sdk/admin";

import { type ProviderSetup } from '@/features/providers/provider-setup';

type Business = ProviderSetup & { id: string; slug?: string; name: string; members?: number };
type CanonicalModelUsageRow = {
  canonical_model_id: string;
  observed_model_version?: string | null;
  display_name: string;
  currency: string;
  completed_operations: number;
  payable_nanos: string | null;
  pending_reconciliation_count: number;
  by_key: Array<{
    vendor_id: string;
    key_ordinal: number | null;
    credential_hint: string | null;
    enabled: boolean;
    created_at: string | null;
    completed_operations: number;
    payable_nanos: string | null;
    pending_reconciliation_count: number;
  }>;
};

type AdminData = {
  media_consumption?: MediaConsumptionRecord[];
  balances: { currency: string; earned_nanos: string; unpaid_nanos: string; paid_nanos: string }[];
  consumption: { model_alias: string; revision: string; currency: string; requests: string; prompt_tokens: string; completion_tokens: string; amount_nanos: string; unpaid_nanos: string }[];
  canonical_model_usage?: CanonicalModelUsageRow[];
  cost_reconciliations?: ProviderCostReconciliation[];
  settlements: { id: string; currency: string; amount_nanos: string; payment_reference: string; created_at: string }[];

  offers: ProviderOffer[];
  offers_has_more?: boolean;
};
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

type ConsumptionRow = AdminData["consumption"][number];

/** True when a monetary nanounit figure has sub-4-decimal precision that summary rounding truncates. */
function isApproxSummaryAmount(nanos: string): boolean {
  try {
    const val = BigInt(nanos || "0");
    return val !== 0n && val % 100_000n !== 0n;
  } catch {
    return false;
  }
}

/** Never renders a nonzero amount as zero; flags rounded summary amounts cleanly. */
function formatSummaryAmount(nanos: string, currency: string): { text: string; approx: boolean } {
  const approx = isApproxSummaryAmount(nanos);
  return {
    text: formatBalanceMoney(nanos, currency),
    approx,
  };
}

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
  if (!(session?.kind === "installation" || session?.permissions.platform_admin))
    return (
      <>
        <PageHeader title={uiT("Providers")} />
        <section className="panel provider-access-message">
          <ShieldCheck />
          <h2>{uiT("Provider access required")}</h2>
          <p>
            {uiT("Providers and agreed rates are controlled by platform administration.")}</p>
        </section>
      </>
    );
  return <Administration key={token} token={token} />;
}
function Administration({ token }: { token: string }) {
  const { locale, t: uiT, format: uiF } = useUILocale();
  const navigate = useNavigate();
  const { session, organization } = useDashboardContext();
  const internal = false;
  const { section: rawSection, providerId, supplierId } = useProviderParams();
  const section = !rawSection || rawSection === "overview" ? "models" : rawSection;
  const routeProviderId = providerId ?? supplierId;
  const [consumptionDetail, setConsumptionDetail] = useState<ConsumptionRow | null>(null);
  const [canonicalUsageDetail, setCanonicalUsageDetail] = useState<CanonicalModelUsageRow | null>(null);
  const [paymentHistoryOpen, setPaymentHistoryOpen] = useState(false);
  const paymentHistoryTrigger = useRef<HTMLButtonElement | null>(null);
  const consumptionDetailTrigger = useRef<HTMLButtonElement | null>(null);
  const initialBusinesses = token ? peekCachedGet<{ data: Business[] }>(token, "/api/v1/admin/providers")?.data ?? null : null;
  const [loading, setLoading] = useState(() => Boolean(token && !initialBusinesses));
  const [businesses, setBusinesses] = useState<Business[]>(() => initialBusinesses ?? []);
  const [search, setSearch] = useSearchParams();
  const selected = routeProviderId ?? search.get('provider') ?? search.get('supplier') ?? '';
  const setSelected = (id: string) => setSearch(current => { current.set('supplier', id); current.delete('create'); return current; });

  const initialAdminData = selected && token
    ? peekCachedGet<{ data: AdminData }>(token, `/api/v1/admin/providers/${selected}/administration?days=90`)?.data ?? null
    : null;
  const [data, setData] = useState<AdminData | null>(initialAdminData);
  const [loadingMoreOffers, setLoadingMoreOffers] = useState(false);
  const [moreOffersError, setMoreOffersError] = useState('');
  const moreOffersRequest = useRef<AbortController | null>(null);
  const pricingTab = !internal && ['text', 'media'].includes(search.get('view') ?? '') ? search.get('view')! : 'models';
  const setPricingTab = (value: string) => setSearch(current => { if (value === 'models') current.delete('view'); else current.set('view', value); return current; });
  const [mediaRateModel, setMediaRateModel] = useState<string | null>(null);
  const [mediaRateVersion, setMediaRateVersion] = useState(0);
  const textOffers = (data?.offers ?? []).filter(offer => offer.rate_kind !== "media");
  const mediaOffers = (data?.offers ?? []).filter(offer => offer.rate_kind === "media");
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState("");
  const operationScope = useRef(0);
  const [offerLoad, setOfferLoad] = useState<{ token: string; supplier: string; scope: number; offers: ProviderOffer[]; ready: boolean; loading: boolean; conflict: boolean } | null>(null);
  const offerRequest = useRef<AbortController | null>(null);
  const offerReadSequence = useRef(0);
  useEffect(() => () => { offerRequest.current?.abort(); offerReadSequence.current += 1; }, [selected, token]);
  const previousProvider = useRef("");
  const lastProvidersRevision = useRef(0);
  const lastAdminRevision = useRef(0);
  useLayoutEffect(() => {
    operationScope.current += 1;
    if (previousProvider.current) {
      setDialog("");
      setBusy(false);
      setError("");
      setNotice("");
      setMediaRateModel(null);
    }
    previousProvider.current = selected;
    const cachedAdmin = selected && token
      ? peekCachedGet<{ data: AdminData }>(token, `/api/v1/admin/providers/${selected}/administration?days=90`)?.data ?? null
      : null;
    setData(cachedAdmin);
    return () => { operationScope.current += 1; };
  }, [selected, token]);
  const dialogOpener = useRef<HTMLElement | null>(null);
  const offerActionButtons = useRef(new Map<string, HTMLButtonElement>());
  useEffect(() => { if (search.get('create') === 'supplier' || search.get('create') === 'provider') setDialog('create'); }, [search]);
  const [alias, setAlias] = useState("");
  const {currency} = usePlatformCurrency();
  const [inputRate, setInputRate] = useState("");
  const [cachedInputRate, setCachedInputRate] = useState("");
  const [outputRate, setOutputRate] = useState("");
  const [reference, setReference] = useState("");
  const [settlementCurrency, setSettlementCurrency] = useState("");
  const [settlementCutoff, setSettlementCutoff] = useState(defaultSettlementCutoff);
  const [settlementPreview, setSettlementPreview] = useState<SettlementPreview | null>(null);
  const [settlementPreviewLoading, setSettlementPreviewLoading] = useState(false);
  const [settlementPreviewError, setSettlementPreviewError] = useState("");
  const [settlementPreviewReload, setSettlementPreviewReload] = useState(0);
  const settlementPreviewRequest = useRef<AbortController | null>(null);
  useEffect(() => {
    settlementPreviewRequest.current?.abort();
    setSettlementPreview(null);
    setSettlementPreviewError("");
    if (dialog !== "settlement" || !selected || !settlementCurrency || !settlementCutoff) {
      setSettlementPreviewLoading(false);
      return;
    }
    const cutoffMs = settlementCutoffMs(settlementCutoff);
    if (cutoffMs === null) {
      setSettlementPreviewLoading(false);
      setSettlementPreviewError("Choose a valid cutoff date.");
      return;
    }
    const controller = new AbortController();
    settlementPreviewRequest.current = controller;
    setSettlementPreviewLoading(true);
    void request<{ data: SettlementPreview }>(
      token,
      `/api/v1/admin/providers/${selected}/settlements/preview?currency=${encodeURIComponent(settlementCurrency)}&cutoff_ms=${cutoffMs}`,
      "GET",
      undefined,
      controller.signal,
    )
      .then(result => {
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
          typeof preview.amount_nanos !== "string" ||
          !/^[0-9]{1,19}$/.test(preview.amount_nanos) ||
          BigInt(preview.amount_nanos) > 9_223_372_036_854_775_807n ||
          typeof preview.remaining_unpaid_nanos !== "string" ||
          !/^[0-9]{1,40}$/.test(preview.remaining_unpaid_nanos)
        )
          throw new Error("Settlement preview could not be read. Please retry.");
        setSettlementPreview(preview);
      })
      .catch(reason => {
        if (!controller.signal.aborted)
          setSettlementPreviewError(reason instanceof Error ? reason.message : "Settlement preview could not be loaded.");
      })
      .finally(() => {
        if (!controller.signal.aborted) setSettlementPreviewLoading(false);
      });
    return () => controller.abort();
  }, [dialog, selected, token, settlementCurrency, settlementCutoff, settlementPreviewReload]);

  const [paymentKey, setPaymentKey] = useState("");
  const [paymentSubmitted, setPaymentSubmitted] = useState(false);
  const [notice, setNotice] = useState("");
  const [offerId, setOfferId] = useState("");
  const [offerSnapshot, setOfferSnapshot] = useState<ProviderOffer | null>(null);
  const [configuredAliases, setConfiguredAliases] = useState<string[]>([]);
  useEffect(() => {
    if (dialog !== "offer" || offerId || !selected || !token) { setConfiguredAliases([]); return; }
    const controller = new AbortController();
    void cachedGet<{ data: ProviderConnection[] }>(token, `/api/v1/admin/providers/connections?supplier=${encodeURIComponent(selected)}`, { signal: controller.signal })
      .then(async res => {
        const scoped = (res?.data ?? []).filter(c => (c.provider ?? c.supplier)?.id === selected);
        const pages = await Promise.all(scoped.map(c => cachedGet<{ data: ProviderModel[] }>(token, `/api/v1/admin/providers/connections/${encodeURIComponent(c.id)}/models`, { signal: controller.signal }).catch(() => ({ data: [] as ProviderModel[] }))));
        if (!controller.signal.aborted) setConfiguredAliases([...new Set(pages.flatMap(p => (p?.data ?? []).filter(m => !m.capabilities?.video_schema).map(m => m.alias)))].sort());
      }).catch(() => { if (!controller.signal.aborted) setConfiguredAliases([]); });
    return () => controller.abort();
  }, [dialog, offerId, selected, token]);
  useEffect(() => {
    const controller = new AbortController();
    const force = lastProvidersRevision.current !== revision;
    lastProvidersRevision.current = revision;
    const cached = token ? peekCachedGet<{ data: Business[] }>(token, "/api/v1/admin/providers")?.data ?? null : null;
    if (cached) {
      if (!force) setBusinesses(cached);
      setLoading(false);
    } else {
      setLoading(true);
    }
    void cachedGet<{ data: Business[] }>(
      token,
      "/api/v1/admin/providers",
      { signal: controller.signal, force },
    )
      .then((result) => {
        if (!controller.signal.aborted) {
          setBusinesses(result.data);
        }
      })
      .catch((reason) => {
        if (!controller.signal.aborted) setError(reason.message);
      }).finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [token, revision]);
  useEffect(() => {
    if (!selected) return;
    moreOffersRequest.current?.abort();
    setLoadingMoreOffers(false); setMoreOffersError('');
    const controller = new AbortController();
    const force = lastAdminRevision.current !== revision;
    lastAdminRevision.current = revision;
    const adminPath = `/api/v1/admin/providers/${selected}/administration?days=90`;
    const cached = token ? peekCachedGet<{ data: AdminData }>(token, adminPath)?.data ?? null : null;
    if (cached && !force) {
      setData(cached);
    }
    void cachedGet<{ data: AdminData }>(
      token,
      adminPath,
      { signal: controller.signal, force },
    )
      .then((result) => {
        if (!controller.signal.aborted) setData(result.data);
      })
      .catch((reason) => {
        if (!controller.signal.aborted) setError(reason.message);
      });
    return () => controller.abort();
  }, [token, selected, revision]);
  async function loadMoreOffers() {
    const after = data?.offers.at(-1)?.model_alias;
    if (!data?.offers_has_more || !after || loadingMoreOffers) return;
    const controller = new AbortController(); moreOffersRequest.current = controller;
    const scope = operationScope.current;
    setLoadingMoreOffers(true); setMoreOffersError('');
    try {
      const page = await request<{data: ProviderOffer[]; next_after: string | null}>(token, `/api/v1/admin/providers/${selected}/offers?limit=100&after=${encodeURIComponent(after)}`, 'GET', undefined, controller.signal);
      if (controller.signal.aborted || scope !== operationScope.current) return;
      if (page.next_after === after || (page.next_after && !page.data.some(item => !data.offers.some(old => old.id === item.id)))) throw new Error('The offer list changed. Refresh before continuing.');
      setData(current => current ? {...current, offers: [...current.offers, ...page.data.filter(item => !current.offers.some(old => old.id === item.id))], offers_has_more: page.next_after !== null} : current);
    } catch (reason) { if (!controller.signal.aborted && scope === operationScope.current) setMoreOffersError(reason instanceof Error ? reason.message : 'Could not load more offers. Try again.'); }
    finally { if (!controller.signal.aborted && scope === operationScope.current) setLoadingMoreOffers(false); }
  }
  async function loadOfferDetails(targetId: string, targetAlias = "", replaceDraft = true, draftAlias = "") {
    offerRequest.current?.abort();
    const controller = new AbortController(); offerRequest.current = controller;
    const sequence = ++offerReadSequence.current, scope = operationScope.current;
    setOfferLoad(previous => ({ token, supplier: selected, scope, offers: previous?.offers ?? [], ready: false, loading: true, conflict: previous?.conflict ?? false }));
    setError("");
    try {
      const result = await request<{ data: AdminData }>(token, `/api/v1/admin/providers/${selected}/administration?days=90`, "GET", undefined, controller.signal);
      if (controller.signal.aborted || sequence !== offerReadSequence.current || scope !== operationScope.current) return;
      // Refresh through the authorized collection before editing an offer beyond the summary cap.
      const seen = new Set<string>();
      while (result.data.offers_has_more && ((targetId || targetAlias) ? !result.data.offers.some(item => targetId ? item.id === targetId : item.model_alias === targetAlias) : true)) {
        const after = result.data.offers.at(-1)?.model_alias;
        if (!after || seen.has(after)) throw new Error('The offer list changed. Reload before saving.');
        seen.add(after);
        const page = await request<{data: ProviderOffer[]; next_after: string | null}>(token, `/api/v1/admin/providers/${selected}/offers?limit=100&after=${encodeURIComponent(after)}`, 'GET', undefined, controller.signal);
        if (controller.signal.aborted || sequence !== offerReadSequence.current || scope !== operationScope.current) return;
        if (page.next_after === after || (page.next_after && !page.data.length)) throw new Error('The offer list changed. Reload before saving.');
        result.data.offers.push(...page.data.filter(item => !result.data.offers.some(old => old.id === item.id)));
        result.data.offers_has_more = page.next_after !== null;
      }
      const offer = result.data.offers.find(item => targetId ? item.id === targetId : item.model_alias === (targetAlias || draftAlias));
      if ((targetId || targetAlias) && (!offer || offer.rate_kind === "media")) throw new Error("The current text rates could not be found. Reload before saving.");
      if (offer?.currency && currency && offer.currency !== currency) throw new Error(uiF("These saved rates use {0}. Publish new {1} terms without copying amounts across currencies.", [offer.currency, currency]));
      const decimal = (value: string) => {
        const amount = BigInt(value), fraction = (amount % 1_000_000_000n).toString().padStart(9, "0").replace(/0+$/, "");
        return `${amount / 1_000_000_000n}${fraction ? `.${fraction}` : ""}`;
      };
      setData(result.data);
      if (replaceDraft) {
        setAlias(offer?.model_alias ?? draftAlias);
        if (draftAlias && offer) setOfferId(offer.id);
        setInputRate(offer?.prompt_rate != null ? decimal(offer.prompt_rate) : "");
        setCachedInputRate(offer?.cached_prompt_rate != null ? decimal(offer.cached_prompt_rate) : "");
        setOutputRate(offer?.completion_rate != null ? decimal(offer.completion_rate) : "");
      }
      setOfferLoad({ token, supplier: selected, scope, offers: result.data.offers, ready: true, loading: false, conflict: false });
    } catch (reason) {
      if (controller.signal.aborted || sequence !== offerReadSequence.current || scope !== operationScope.current) return;
      setError(reason instanceof Error ? reason.message : "Could not reload agreed rates.");
      setOfferLoad(previous => previous ? { ...previous, ready: false, loading: false } : previous);
    }
  }
  function open(kind: string, selectedOfferId = "", draftAlias = "") {
    dialogOpener.current = offerActionButtons.current.get(selectedOfferId)
      ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    setError("");
    setNotice("");
    setDialog(kind);
    setOfferId(selectedOfferId);
    if (kind === "offer") {
      setOfferLoad(null);
      if (!selectedOfferId) { setAlias(""); setInputRate(""); setCachedInputRate(""); setOutputRate(""); }
      void loadOfferDetails(selectedOfferId, "", true, draftAlias);
    }

    setOfferSnapshot(data?.offers.find(item => item.id === selectedOfferId) ?? null);
    setPaymentSubmitted(false);
    setPaymentKey(crypto.randomUUID());
    setReference("");
    setSettlementPreview(null);
    setSettlementPreviewError("");
    setSettlementCutoff(defaultSettlementCutoff());
    const payable = (data?.balances ?? []).filter(
      balance =>
        /^[A-Z]{3}$/.test(balance.currency) &&
        /^[0-9]+$/.test(balance.unpaid_nanos) &&
        BigInt(balance.unpaid_nanos) > 0n,
    );
    const preferred = payable.find(balance => balance.currency === currency) ?? payable[0];
    setSettlementCurrency(preferred?.currency ?? "");
  }

  const selectedBusiness = businesses.find(item => item.id === selected);
  const navSegment = selectedBusiness ? providerPathSegment(selectedBusiness) : selected;
  const hasConfiguredKey = Boolean(
    selectedBusiness &&
      ((selectedBusiness.configured_api_keys ?? 0) > 0 || (selectedBusiness.api_keys ?? 0) > 0),
  );
  const sectionTitle =
    section === "usage" && selectedBusiness?.name
      ? selectedBusiness.name
      : uiT({ overview: "Models & discounts", usage: "Usage & settlement", models: internal ? "Models" : "Models & discounts", settlements: "Settlements" }[section] ?? "Providers");
  const payableBalances = (data?.balances ?? []).filter(
    balance =>
      /^[A-Z]{3}$/.test(balance.currency) &&
      /^[0-9]+$/.test(balance.unpaid_nanos) &&
      BigInt(balance.unpaid_nanos) > 0n,
  );
  const sectionAction =
    !internal && (section === "usage" || section === "settlements") && payableBalances.length > 0 ? (
      <Button
        variant="outline"
        className="header-icon-action"
        aria-label={uiT("Record payment")}
        title={uiT("Record payment")}
        disabled={!data}
        onClick={() => open("settlement")}
      >
        <Plus size={16} />
        <span>{uiT("Record payment")}</span>
      </Button>
    ) : null;
  function nanos(value: string) {
    if (!/^\d+(\.\d{1,9})?$/.test(value.trim()))
      throw new Error(
        "Rates require a nonnegative amount with at most 9 decimal places.",
      );
    const [whole, fraction = ""] = value.trim().split(".");
    return (
      BigInt(whole) * 1_000_000_000n +
      BigInt(fraction.padEnd(9, "0"))
    ).toString();
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || (dialog === "offer" && (!offerLoad?.ready || offerLoad.loading || offerLoad.conflict || offerLoad.token !== token || offerLoad.supplier !== selected || offerLoad.scope !== operationScope.current))) return;
    const scope = operationScope.current;
    setBusy(true);
    setError("");
    let settlementNotice = "";
    try {
      if (dialog === "offer") {
        const currentOffer = offerLoad?.offers.find((offer) => offer.model_alias === alias);
        await request(token, `/api/v1/admin/providers/${selected}/offers`, "POST", {
          model_alias: alias,
          currency,
          prompt_rate: nanos(inputRate),
          cached_prompt_rate: cachedInputRate.trim() === "" ? null : nanos(cachedInputRate),
          completion_rate: nanos(outputRate),
          ...(currentOffer ? {
            reasoning_completion_rate: currentOffer.reasoning_completion_rate,
            cache_write_prompt_rate: currentOffer.cache_write_prompt_rate,
            context_tiers: currentOffer.context_tiers,
          } : {}),
          expected_revision: currentOffer?.revision ?? null,
        });
      }
      if (dialog === "offer-enable" || dialog === "offer-pause") {
        if (!offerSnapshot || offerSnapshot.id !== offerId) throw new Error("This offer is no longer available. Refresh and try again.");
        if (dialog === "offer-enable") await request(token, `/api/v1/admin/providers/${selected}/offers/${offerId}/authorization`, "PUT", {rate_revision: offerSnapshot.revision});
        else await request(token, `/api/v1/admin/providers/${selected}/offers/${offerId}`, "PATCH", {active:false});
      }
      if (dialog === "settlement") {
        const cutoffMs = settlementCutoffMs(settlementCutoff);
        if (
          !settlementPreview ||
          !settlementCurrency ||
          cutoffMs === null ||
          settlementPreview.currency !== settlementCurrency ||
          settlementPreview.cutoff_ms !== cutoffMs ||
          settlementPreview.entry_count === 0
        )
          throw new Error("Choose a currency and cutoff with unpaid earnings.");
        if (!reference.trim() || /[\u0000-\u001f\u007f]/.test(reference) || new TextEncoder().encode(reference).length > 200)
          throw new Error("Enter a payment reference of at most 200 bytes without control characters.");
        settlementPreviewRequest.current?.abort();
        setSettlementPreviewLoading(false);
        setPaymentSubmitted(true);
        const result = await request<{ data: SettlementResult }>(
          token,
          `/api/v1/admin/providers/${selected}/settlements`,
          "POST",
          {
            idempotency_key: paymentKey,
            payment_reference: reference,
            currency: settlementCurrency,
            cutoff_ms: cutoffMs,
          },
        );
        const recorded = result?.data;
        if (
          recorded &&
          typeof recorded.amount_nanos === "string" &&
          /^[0-9]+$/.test(recorded.amount_nanos) &&
          typeof recorded.entry_count === "number" &&
          Number.isSafeInteger(recorded.entry_count) &&
          recorded.entry_count > 0 &&
          typeof recorded.remaining_unpaid_nanos === "string" &&
          /^[0-9]+$/.test(recorded.remaining_unpaid_nanos)
        ) {
          settlementNotice = uiF(
            "Recorded {0} across {1} unpaid earnings. {2} remains unpaid in {3}. No funds were transferred.",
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
      setNotice(dialog === "settlement" ? settlementNotice || uiT("External payment recorded. No funds were transferred.")
        : dialog === "offer-enable" ? uiT("Offer enabled. Provider access and customer selling prices remain separate.")
        : dialog === "offer-pause" ? uiT("Offer paused.") : uiT("Provider configuration saved."));
      setDialog("");
      setRevision((value) => value + 1);
    } catch (reason) {
      if (scope !== operationScope.current) return;
      if (dialog === "offer" && reason instanceof ProviderRequestError && reason.status === 409) setOfferLoad(previous => previous ? { ...previous, conflict: true } : previous);
      setError(
        dialog === "offer" && reason instanceof ProviderRequestError && reason.status === 409 ? "These agreed rates changed. Reload the saved rates before saving again." : reason instanceof Error ? reason.message : "Change could not be saved.",
      );
    } finally {
      if (scope === operationScope.current) setBusy(false);
    }
  }
  async function createProvider(input: ProviderConnectionCreate) {
    if (busy) return;
    setBusy(true);
    setError("");
    let committed = false;
    try {
      const created = await request<{ data: { id: string } }>(token, "/api/v1/admin/providers/connections", "POST", input);
      if (!created?.data?.id || typeof created.data.id !== 'string') throw new Error('Invalid creation response.');
      committed = true;
      // Close immediately after commit: a discovery failure must never invite
      // a second creation of the already persisted business/configuration.
      setDialog("");
      setSearch(current => { current.delete("create"); return current; }, { replace: true });
      setNotice(input.supplier_id ? "API key added. Configure its models to continue setup." : internal ? "Provider created. Configure its models to continue setup." : "Provider created. Add models and agreed rates to continue setup.");
      const ownership = await request<{ data: { id: string } }>(token, `/api/v1/admin/providers/connections/${encodeURIComponent(created.data.id)}/supplier`, "GET");
      setSelected(ownership.data.id);
    } catch (reason) {
      setError(committed ? "API key saved, but Provider details could not be opened. Refresh the Provider list." : reason instanceof Error ? reason.message : "Provider could not be created.");
      if (!committed && writeMayHaveCommitted(reason)) {
        setDialog("");
        setSearch(current => { current.delete("create"); return current; }, { replace: true });
        setError("Provider creation could not be confirmed. Refresh the Provider list before creating another key; the previous request may have saved it.");
      } else if (!committed) throw reason;
    } finally {
      if (committed) setRevision(value => value + 1);
      setBusy(false);
    }
  }
  const emptyLedger = data?.balances?.length === 0 && data?.settlements?.length === 0;
  const emptyAnalytics =
    section === "usage" &&
    data?.consumption?.length === 0 &&
    (data?.canonical_model_usage?.length ?? 0) === 0 &&
    data?.media_consumption?.length === 0 &&
    (internal || emptyLedger);
  const emptySettlements = section === "settlements" && !internal && emptyLedger;
  const sectionDescription = {
    overview: internal ? 'Choose which imported models are enabled.' : 'Choose which models are available on this platform and optionally set a discount off upstream standard prices (default: no discount).',
    models: internal ? 'Choose which imported models are enabled.' : 'Choose which models are available on this platform and optionally set a discount off upstream standard prices (default: no discount).',
    usage: internal ? 'Provider usage over the last 90 days.' : 'Provider usage and accrued purchase charges over the last 90 days.',
    settlements: 'Outstanding balances and confirmed payments to this provider.',
  }[section];
  const settlementBalance = payableBalances.find(balance => balance.currency === settlementCurrency);
  const settlementCutoffValue = settlementCutoffMs(settlementCutoff);
  const settlementReady =
    dialog === "settlement" &&
    !settlementPreviewLoading &&
    !settlementPreviewError &&
    settlementPreview !== null &&
    settlementPreview.currency === settlementCurrency &&
    settlementPreview.cutoff_ms === settlementCutoffValue &&
    settlementPreview.entry_count > 0;
  return (
    <>
      {section === "usage" && navSegment ? (
        <Tabs
          value="usage"
          onValueChange={next => {
            if (next === "keys") {
              navigate(`/admin/providers/${encodeURIComponent(navSegment)}`);
            }
          }}
        >
          <PageHeader
            title={sectionTitle}
            syncRouteTitle={Boolean(selectedBusiness?.name)}
            tabs={
              <TabsList variant="line" aria-label={uiT("Provider sections")}>
                <TabsTrigger value="keys">{uiT("Keys")}</TabsTrigger>
                <TabsTrigger value="usage">{uiT("Usage & settlement")}</TabsTrigger>
              </TabsList>
            }
            action={businesses.length > 0 && sectionAction ? <div className="provider-header-actions">{sectionAction}</div> : undefined}
          />
        </Tabs>
      ) : (
        <PageHeader
          title={sectionTitle}
          action={businesses.length > 0 && sectionAction ? <div className="provider-header-actions">{sectionAction}</div> : undefined}
        />
      )}
      {section === "usage" && selectedBusiness && (
        <div className="mb-4">
          <AccountProcurementTermsSection
            token={token}
            providerId={selectedBusiness.id}
            providerSlugOrId={providerPathSegment(selectedBusiness)}
            providerName={selectedBusiness.name}
            costReconciliations={data?.cost_reconciliations ?? []}
            sectionPart="alerts"
            onReconcileQueued={() => setRevision(value => value + 1)}
          />
        </div>
      )}
      {section !== "usage" && sectionDescription && !emptyAnalytics && !emptySettlements && (
        <div className="supplier-section-heading"><p>{uiT(sectionDescription)}</p></div>
      )}
      <PageHeaderTabsTargetContext.Provider value="">

      {notice && (
        <p role="status" className="provider-message">
          {uiT(notice)}
        </p>
      )}
      {error && !dialog && (
        <p role="alert" className="provider-message">
          {uiT(error)} <Button variant="ghost" size="sm" onClick={() => { setError(""); setRevision(value => value + 1); }}>{uiT("Retry")}</Button>
        </p>
      )}
      {loading || (selected && !data && !error) ? <WorkspaceShellSkeleton label={uiT("Loading providers…")} /> : error && !data ? null : businesses.length === 0 ? (
        <section className="panel provider-access-message">
          <Building2 size={28} aria-hidden="true" />
          <h2>{uiT("No providers yet")}</h2>
          <p>{internal ? uiT("Add a provider to manage its API keys and models.") : uiT("Add a provider to manage its models, pricing, and payments.")}</p>
          <Button onClick={() => open("create")}><Plus size={16} />{uiT("Add provider")}</Button>
        </section>
      ) : (
        <section className="provider-admin-panel supplier-admin-surface" data-section={section}>
          {section === "overview" && selectedBusiness && <div className="provider-admin-block">
            <div className="provider-admin-section-heading"><h2>{uiT("API connection")}</h2></div>
            <p className="px-6 pb-4 text-sm text-muted-foreground">{internal ? uiT("Niu attempts to discover models when you connect. A saved API key does not verify access to the Provider.") : uiT("Start here to connect models. Saved configuration does not verify the upstream credential or guarantee that a customer can send a request.")}</p>
            <ShadcnTable className="table-fixed [&_td]:whitespace-normal [&_td]:break-words [&_th]:whitespace-normal"><TableHeader><TableRow><TableHead>{uiT("Setup step")}</TableHead><TableHead>{uiT("Status")}</TableHead><TableHead>{uiT("Action")}</TableHead></TableRow></TableHeader><TableBody>
              <TableRow><TableCell>{uiT("1. Connect upstream API key")}</TableCell><TableCell>{selectedBusiness.enabled_api_keys == null ? uiT("Not checked") : uiF("{0} enabled · {1} saved", [selectedBusiness.enabled_api_keys, selectedBusiness.api_keys ?? 0])}</TableCell><TableCell><Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left"><Link to={`/admin/providers/${providerPathSegment(businesses.find(item => item.id === selected) ?? {id:selected})}/keys`}>{!selectedBusiness.api_keys ? uiT("Connect API key") : uiT("Manage connections")}</Link></Button></TableCell></TableRow>
              <TableRow><TableCell>{internal ? uiT("2. Review discovered models") : uiT("2. Add & enable model routes")}</TableCell><TableCell>{selectedBusiness.enabled_model_routes == null ? uiT("Not checked") : uiF("{0} enabled · {1} saved", [selectedBusiness.enabled_model_routes, selectedBusiness.models ?? 0])}</TableCell><TableCell><Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left"><Link to={`/admin/providers/${providerPathSegment(businesses.find(item => item.id === selected) ?? {id:selected})}/models`}>{internal ? uiT("View models") : uiT("Configure models")}</Link></Button></TableCell></TableRow>
              {!internal && <TableRow><TableCell>{uiT("3. Approve commercial purchase offers")}</TableCell><TableCell>{selectedBusiness.ready_offers == null ? uiT("Not checked") : uiF("{0} ready · {1} configured", [selectedBusiness.ready_offers, selectedBusiness.offers ?? 0])}</TableCell><TableCell><Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left"><Link to={`/admin/providers/${providerPathSegment(businesses.find(item => item.id === selected) ?? {id:selected})}/models?view=text`}>{uiT("Review offers")}</Link></Button></TableCell></TableRow>}
              {!internal && <TableRow><TableCell>{uiT("4. Set customer selling prices")}</TableCell><TableCell>{uiT("Platform-wide prices")}</TableCell><TableCell><Button asChild variant="link" className="h-auto whitespace-normal p-0 text-left"><Link to="/admin/pricing">{uiT("Pricing")}</Link></Button></TableCell></TableRow>}
            </TableBody></ShadcnTable>
          </div>}
          {!internal && section === "overview" && <div className="provider-admin-block">
            <div className="provider-admin-section-heading"><h2>{uiT("Model offers")}</h2><Button asChild variant="ghost"><Link to={`/admin/providers/${encodeURIComponent(providerPathSegment(businesses.find(item => item.id === selected) ?? {id:selected}))}/models`}>{uiT("Models")}</Link></Button></div>
            <div className="provider-balance-list"><div className="provider-balance-row">
              <div><span>{data?.offers_has_more ? uiT("Loaded text offers") : uiT("Text offers")}</span><strong>{textOffers.length}</strong></div>
              <div><span>{data?.offers_has_more ? uiT("Loaded media offers") : uiT("Media offers")}</span><strong>{mediaOffers.length}</strong></div>
              <div><span>{data?.offers_has_more ? uiT("Loaded active offers") : uiT("Active offers")}</span><strong>{(data?.offers ?? []).filter(offer => offer.active && offer.route_ready).length}</strong></div>
            </div></div>
          </div>}
          {(section === "overview" || section === "models") && <>
          {section === "models" && <div className="provider-admin-block">
            {pricingTab === "media" && !internal ? (
              <div className="space-y-4">
                <div>
                  <Button type="button" variant="outline" size="sm" onClick={() => setPricingTab("models")}>
                    {uiT("Back to models", "返回模型列表")}
                  </Button>
                </div>
                <MediaRateHistory key={selected} token={token} supplier={selected} showConfiguredModels refreshSignal={mediaRateVersion} />
              </div>
            ) : (
              <ProviderModels
                token={token}
                providerId={selected}
                providerSlug={providerPathSegment(selectedBusiness ?? { id: selected })}
                canManage={session?.kind === "installation" || !!session?.permissions?.platform_admin}
                offers={internal ? [] : data?.offers ?? []}
                offersComplete={!!data && !data.offers_has_more}
                commercialEnabled={!internal}
                onEnableOffer={id => open("offer-enable", id)}
                onOffer={(modelAlias, media) => {
                  if (media) {
                    setPricingTab("media");
                    setMediaRateModel(modelAlias);
                  } else {
                    open("offer", data?.offers.find(offer => offer.model_alias === modelAlias)?.id ?? "", modelAlias);
                  }
                }}
                onSaved={() => setRevision(value => value + 1)}
              />
            )}
            {!internal && data?.offers_has_more && <div className="py-4 space-y-2"><p className="text-sm text-muted-foreground">{data.offers.length}{" "}{uiT("offers loaded. Counts and filters cover loaded offers only.")}</p>{moreOffersError && <div role="alert"><p>{moreOffersError}</p><Button variant="outline" onClick={() => setRevision(value => value + 1)}>{uiT("Refresh offers")}</Button></div>}<Button variant="outline" disabled={loadingMoreOffers} onClick={() => void loadMoreOffers()}>{loadingMoreOffers ? uiT("Loading offers…") : moreOffersError ? uiT("Retry loading offers") : uiT("Load more offers")}</Button></div>}
          </div>}
          </>}
          {emptyAnalytics || emptySettlements ? (
            <Empty className="supplier-ledger-empty"><EmptyHeader>
              <EmptyMedia variant="icon"><IconReceipt aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>{emptySettlements ? uiT("No charges or payments yet") : uiT("No business usage recorded yet")}</EmptyTitle>
              {emptyAnalytics && hasConfiguredKey && (
                <EmptyDescription>
                  {uiT("No business calls in the last 90 days. Automated key verification does not count as customer usage.")}
                </EmptyDescription>
              )}
            </EmptyHeader></Empty>
          ) : <>
          {section === "usage" && <>
            {/* AC1 .91 (244–245): Canonical verified model usage aggregated by model revision and currency,
                with on-demand per-key breakdown using persisted key ordinals (never internal route aliases). */}
            {Array.isArray(data?.canonical_model_usage) && data.canonical_model_usage.length > 0 ? (
              <div className="space-y-2 mb-6">
                <div className="provider-admin-section-heading">
                  <h2>{uiT("Usage & settlement", "用量与结算")}</h2>
                  <span>{uiT("Last 90 days")}</span>
                </div>
                <ul className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border">
                  {data.canonical_model_usage.map(row => {
                    const rowKey = `${row.canonical_model_id}:${row.observed_model_version ?? ''}:${row.currency}`;
                    const payableText =
                      row.payable_nanos == null || row.pending_reconciliation_count > 0
                        ? uiT("Pending review", "待核对")
                        : formatSummaryAmount(row.payable_nanos, row.currency).text;
                    return (
                      <li
                        key={rowKey}
                        className="flex flex-col gap-3 px-4 py-3.5 text-sm sm:flex-row sm:items-center sm:justify-between"
                      >
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <p className="font-medium text-foreground break-words">
                            {row.display_name || row.canonical_model_id}
                          </p>
                          <p className="text-xs text-muted-foreground tabular-nums">
                            {uiF("{0} completed calls", [
                              row.completed_operations.toLocaleString(readUILocale()),
                            ])}{" "}
                            ·{" "}
                            {uiF("Payable {0}", [payableText])}
                          </p>
                        </div>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          className="self-start sm:self-center"
                          onClick={event => {
                            consumptionDetailTrigger.current = event.currentTarget;
                            setCanonicalUsageDetail(row);
                          }}
                        >
                          {uiT("View details", "查看明细")}
                        </Button>
                      </li>
                    );
                  })}
                </ul>
              </div>
            ) : (
              <>
                {(Boolean(data?.consumption?.length) || (Array.isArray(data?.media_consumption) && data.media_consumption.length === 0)) && <div className="provider-admin-section-heading"><h2>{uiT("Consumption by model")}</h2><span>{uiT("Last 90 days")}</span></div>}
                {data?.consumption?.length ? (
                  <>
                    <div className="hidden md:block table-wrap">
                      <ShadcnTable className="provider-ledger">
                        <TableHeader>
                          <TableRow>
                            <TableHead>{uiT("Model")}</TableHead>
                            <TableHead className="text-right">{uiT("Requests")}</TableHead>
                            <TableHead className="text-right">{uiT("Input / output tokens")}</TableHead>
                            {!internal && (
                              <>
                                <TableHead className="text-right">{uiT("Payable")}</TableHead>
                                <TableHead className="text-right">{uiT("Unpaid")}</TableHead>
                                <TableHead className="text-right">{uiT("Details")}</TableHead>
                              </>
                            )}
                          </TableRow>
                        </TableHeader>
                        <TableBody>
                          {data.consumption.map(row => {
                            const payableFmt = formatSummaryAmount(row.amount_nanos, row.currency);
                            const unpaidFmt = formatSummaryAmount(row.unpaid_nanos, row.currency);
                            return (
                              <TableRow key={row.revision}>
                                <TableCell className="font-medium break-words">{row.model_alias}</TableCell>
                                <TableCell className="text-right tabular-nums">{Number(row.requests).toLocaleString(readUILocale())}</TableCell>
                                <TableCell className="text-right tabular-nums">
                                  {(BigInt(row.prompt_tokens) + BigInt(row.completion_tokens)).toLocaleString(readUILocale())} ({BigInt(row.prompt_tokens).toLocaleString(readUILocale())} / {BigInt(row.completion_tokens).toLocaleString(readUILocale())})
                                </TableCell>
                                {!internal && (
                                  <>
                                    <TableCell className="text-right tabular-nums" title={money(row.amount_nanos, row.currency)}>
                                      {payableFmt.approx ? uiF("approx. {0}", [payableFmt.text]) : payableFmt.text}
                                    </TableCell>
                                    <TableCell className="text-right tabular-nums" title={money(row.unpaid_nanos, row.currency)}>
                                      {unpaidFmt.approx ? uiF("approx. {0}", [unpaidFmt.text]) : unpaidFmt.text}
                                    </TableCell>
                                    <TableCell className="text-right">
                                      <Button
                                        type="button"
                                        variant="ghost"
                                        size="sm"
                                        onClick={event => {
                                          consumptionDetailTrigger.current = event.currentTarget;
                                          setConsumptionDetail(row);
                                        }}
                                      >
                                        {uiT("View exact")}
                                      </Button>
                                    </TableCell>
                                  </>
                                )}
                              </TableRow>
                            );
                          })}
                        </TableBody>
                      </ShadcnTable>
                    </div>

                    <ul className="md:hidden divide-y divide-border rounded-xl border border-border bg-card overflow-hidden">
                      {data.consumption.map(row => {
                        const payableFmt = formatSummaryAmount(row.amount_nanos, row.currency);
                        const unpaidFmt = formatSummaryAmount(row.unpaid_nanos, row.currency);
                        return (
                          <li key={row.revision} className="space-y-2 px-4 py-3.5">
                            <div className="flex items-start justify-between gap-2">
                              <div className="min-w-0">
                                <p className="text-sm font-medium text-foreground break-words">{row.model_alias}</p>
                                <p className="text-xs text-muted-foreground tabular-nums">
                                  {uiF("{0} requests", [Number(row.requests).toLocaleString(readUILocale())])}
                                </p>
                              </div>
                              <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                onClick={event => {
                                  consumptionDetailTrigger.current = event.currentTarget;
                                  setConsumptionDetail(row);
                                }}
                              >
                                {uiT("View exact")}
                              </Button>
                            </div>
                            {!internal && (
                              <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 text-xs">
                                <span className="text-muted-foreground">
                                  {payableFmt.approx ? uiT("Payable approx.") : uiT("Payable")}:{" "}
                                  <strong className="font-medium text-foreground tabular-nums">{payableFmt.text}</strong>
                                </span>
                                <span className="text-muted-foreground">
                                  {unpaidFmt.approx ? uiT("Unpaid approx.") : uiT("Unpaid")}:{" "}
                                  <strong className="font-medium text-foreground tabular-nums">{unpaidFmt.text}</strong>
                                </span>
                              </div>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                  </>
                ) : Array.isArray(data?.media_consumption) && data.media_consumption.length === 0 ? <Empty className="supplier-ledger-empty"><EmptyHeader><EmptyMedia variant="icon"><Building2 size={18} aria-hidden="true" /></EmptyMedia><EmptyTitle>{uiT("No consumption in the last 90 days")}</EmptyTitle></EmptyHeader></Empty> : null}
              </>
            )}
            <MediaConsumption records={data?.media_consumption} administrator internal={internal} />
          </>}
          {!internal && (section === "overview" || section === "usage" || section === "settlements") && (() => {
            const pendingRecCount = (data?.cost_reconciliations ?? []).reduce(
              (sum, item) => sum + (item.affected_requests || 0),
              0,
            );
            // BZ1 (456): Omit the empty payments/payables summary on Usage when nothing is due
            // (all accrued/unpaid/paid balances are zero and no costs are pending review).
            const hasNonZeroBalance = (data?.balances ?? []).some(
              b =>
                BigInt(b.earned_nanos || "0") > 0n ||
                BigInt(b.unpaid_nanos || "0") > 0n ||
                BigInt(b.paid_nanos || "0") > 0n,
            );
            if (section === "usage" && pendingRecCount === 0 && !hasNonZeroBalance) {
              return null;
            }
            return (
              <div className="provider-admin-block">
                <div className="provider-admin-section-heading">
                  <h2>{uiT("Provider payables")}</h2>
                  {pendingRecCount > 0 && (
                    <span className="text-xs text-muted-foreground">
                      {uiF("{0} purchase costs pending review", [pendingRecCount])}
                    </span>
                  )}
                </div>
                <div className="provider-balance-list">
                  {pendingRecCount > 0 ? (
                    <div className="space-y-2 rounded-xl border border-border bg-card px-4 py-3.5 text-sm">
                      <div className="flex flex-wrap items-baseline justify-between gap-2">
                        <span className="text-muted-foreground">{uiT("Total payable", "应付总额")}</span>
                        <strong className="font-semibold text-foreground">{uiT("Pending review", "待核对")}</strong>
                      </div>
                      {data?.balances?.map(balance => {
                        const earnedFmt = formatSummaryAmount(balance.earned_nanos, balance.currency);
                        return (
                          <p key={balance.currency} className="text-xs text-muted-foreground tabular-nums">
                            {uiF("Confirmed subtotal (reconciled calls only): {0} · {1} pending review", [
                              earnedFmt.text,
                              pendingRecCount,
                            ])}
                          </p>
                        );
                      })}
                    </div>
                  ) : data?.balances?.length ? data.balances.map(balance => {
                    const earnedFmt = formatSummaryAmount(balance.earned_nanos, balance.currency);
                    const unpaidFmt = formatSummaryAmount(balance.unpaid_nanos, balance.currency);
                    const paidFmt = formatSummaryAmount(balance.paid_nanos, balance.currency);
                    return (
                      <div className="provider-balance-row" key={balance.currency}>
                        <div title={money(balance.earned_nanos, balance.currency)}>
                          <span>{earnedFmt.approx ? uiF("Payable approx. · {0}", [balance.currency]) : `${uiT("Accrued ·")} ${balance.currency}`}</span>
                          <strong className="tabular-nums">{earnedFmt.text}</strong>
                        </div>
                        <div title={money(balance.unpaid_nanos, balance.currency)}>
                          <span>{unpaidFmt.approx ? uiT("Unpaid approx.") : uiT("Unpaid")}</span>
                          <strong className="tabular-nums">{unpaidFmt.text}</strong>
                        </div>
                        <div title={money(balance.paid_nanos, balance.currency)}>
                          <span>{paidFmt.approx ? uiT("Paid approx.") : uiT("Paid")}</span>
                          <strong className="tabular-nums">{paidFmt.text}</strong>
                        </div>
                      </div>
                    );
                  }) : <Empty className="provider-inline-empty min-h-28 py-6"><EmptyHeader><EmptyMedia variant="icon"><Building2 size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No provider charges recorded yet.")}</EmptyDescription></EmptyHeader></Empty>}
                </div>
              </div>
            );
          })()}
          {section === "usage" && selectedBusiness && (
            <div className="mt-6">
              <AccountProcurementTermsSection
                token={token}
                providerId={selectedBusiness.id}
                providerSlugOrId={providerPathSegment(selectedBusiness)}
                providerName={selectedBusiness.name}
                costReconciliations={data?.cost_reconciliations ?? []}
                sectionPart="agreements"
                onReconcileQueued={() => setRevision(value => value + 1)}
              />
            </div>
          )}
          {!internal && (section === "usage" || section === "settlements") && (
            section === "usage" && !(data?.settlements?.length) ? (
              <div className="mt-6 flex justify-center">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={event => {
                    paymentHistoryTrigger.current = event.currentTarget;
                    setPaymentHistoryOpen(true);
                  }}
                >
                  {uiT("View payment history", "查看付款记录")}
                </Button>
              </div>
            ) : (
            <>
            <div className="provider-admin-section-heading"><h2>{uiT("Payment history")}</h2></div>
            {data?.settlements?.length ? (
              <>
                <div className="hidden md:block table-wrap">
                  <ShadcnTable className="provider-ledger">
                    <TableHeader>
                      <TableRow>
                        <TableHead>{uiT("Date")}</TableHead>
                        <TableHead>{uiT("Payment reference")}</TableHead>
                        <TableHead className="text-right">{uiT("Amount")}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {data.settlements.map(row => (
                        <TableRow key={row.id}>
                          <TableCell>{new Date(row.created_at).toLocaleDateString(readUILocale())}</TableCell>
                          <TableCell className="break-words">{row.payment_reference}</TableCell>
                          <TableCell className="text-right tabular-nums">{money(row.amount_nanos, row.currency)}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </ShadcnTable>
                </div>
                <ul className="md:hidden divide-y divide-border rounded-xl border border-border bg-card overflow-hidden">
                  {data.settlements.map(row => (
                    <li key={row.id} className="space-y-1 px-4 py-3.5">
                      <div className="flex items-baseline justify-between gap-2">
                        <span className="text-sm font-medium text-foreground break-words">{row.payment_reference}</span>
                        <span className="shrink-0 text-sm font-semibold tabular-nums text-foreground">
                          {money(row.amount_nanos, row.currency)}
                        </span>
                      </div>
                      <p className="text-xs text-muted-foreground">
                        {new Date(row.created_at).toLocaleDateString(readUILocale())}
                      </p>
                    </li>
                  ))}
                </ul>
              </>
            ) : <Empty className="supplier-ledger-empty"><EmptyHeader><EmptyMedia variant="icon"><IconReceipt size={18} aria-hidden="true" /></EmptyMedia><EmptyTitle>{uiT("No payments recorded")}</EmptyTitle></EmptyHeader></Empty>}
            </>
            )
          )}
          </>}
        </section>
      )}
      {mediaRateModel !== null && <MediaRatePublisher key={`${selected}:${mediaRateModel}`} token={token} supplier={selected} initialModel={mediaRateModel} onClose={() => setMediaRateModel(null)} onSaved={() => { setMediaRateModel(null); setRevision(value => value + 1); setMediaRateVersion(value => value + 1); setNotice(uiT("Media rate saved.")); }} />}
      <Dialog
        open={paymentHistoryOpen}
        onOpenChange={setPaymentHistoryOpen}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!paymentHistoryTrigger.current?.isConnected) return;
            event.preventDefault();
            paymentHistoryTrigger.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT("Payment history")}</DialogTitle>
            <DialogDescription className="sr-only">
              {selectedBusiness?.name ?? uiT("Payment history")}
            </DialogDescription>
          </DialogHeader>
          <Empty className="py-4">
            <EmptyHeader>
              <EmptyMedia variant="icon"><IconReceipt size={18} aria-hidden="true" /></EmptyMedia>
              <EmptyTitle>{uiT("No payments recorded")}</EmptyTitle>
            </EmptyHeader>
          </Empty>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setPaymentHistoryOpen(false)}>
              {uiT("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog
        open={Boolean(consumptionDetail)}
        onOpenChange={open => {
          if (!open) setConsumptionDetail(null);
        }}
      >
        <DialogContent
          className="sm:max-w-[420px]"
          onCloseAutoFocus={event => {
            if (consumptionDetailTrigger.current?.isConnected) {
              event.preventDefault();
              consumptionDetailTrigger.current.focus();
            }
          }}
        >
          {consumptionDetail && (() => {
            const totalNanos = BigInt(consumptionDetail.amount_nanos || "0");
            const unpaidNanos = BigInt(consumptionDetail.unpaid_nanos || "0");
            const paidNanos = totalNanos > unpaidNanos ? totalNanos - unpaidNanos : 0n;
            return (
              <>
                <DialogHeader>
                  <DialogTitle className="break-words">{consumptionDetail.model_alias}</DialogTitle>
                  <DialogDescription>
                    {uiF("{0} requests · Last 90 days", [
                      Number(consumptionDetail.requests).toLocaleString(readUILocale()),
                    ])}
                  </DialogDescription>
                </DialogHeader>
                <dl className="divide-y divide-border text-sm">
                  <div className="flex items-center justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT("Input")}</dt>
                    <dd className="font-medium tabular-nums">
                      {BigInt(consumptionDetail.prompt_tokens).toLocaleString(readUILocale())} {uiT("tokens")}
                    </dd>
                  </div>
                  <div className="flex items-center justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT("Output")}</dt>
                    <dd className="font-medium tabular-nums">
                      {BigInt(consumptionDetail.completion_tokens).toLocaleString(readUILocale())} {uiT("tokens")}
                    </dd>
                  </div>
                  <div className="flex items-center justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT("Payable")}</dt>
                    <dd className="font-semibold tabular-nums">
                      {money(consumptionDetail.amount_nanos, consumptionDetail.currency)}
                    </dd>
                  </div>
                  <div className="flex items-center justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT("Paid")}</dt>
                    <dd className="font-medium tabular-nums">
                      {money(paidNanos.toString(), consumptionDetail.currency)}
                    </dd>
                  </div>
                  <div className="flex items-center justify-between gap-4 py-2.5">
                    <dt className="text-muted-foreground">{uiT("Unpaid")}</dt>
                    <dd className="font-medium tabular-nums">
                      {money(consumptionDetail.unpaid_nanos, consumptionDetail.currency)}
                    </dd>
                  </div>
                </dl>
                <DialogFooter>
                  <Button type="button" variant="outline" onClick={() => setConsumptionDetail(null)}>
                    {uiT("Close")}
                  </Button>
                </DialogFooter>
              </>
            );
          })()}
        </DialogContent>
      </Dialog>
      <Dialog open={Boolean(dialog)} onOpenChange={(value) => {
          if (!value && !busy) { offerRequest.current?.abort(); offerReadSequence.current += 1; setDialog(""); setSearch(current => { current.delete("create"); return current; }, { replace: true }); }
        }}>
      <DialogContent className="niu-modal vendor-dialog" showCloseButton={false} onCloseAutoFocus={event => {
        const opener = dialogOpener.current;
        if (!opener?.isConnected || opener === document.body) return;
        event.preventDefault();
        opener.focus();
      }}>
        <DialogHeader className="niu-modal-heading flex-row items-start justify-between text-left">
          <div><DialogTitle>{uiT(
          {
            create: "New provider",
            offer: offerId ? "Edit agreed rates" : "Set agreed rates",
            settlement: "Record a confirmed external payment",
            "offer-enable": "Enable offer",
            "offer-pause": "Pause offer",
          }[dialog] ?? "")
        }</DialogTitle><DialogDescription>{dialog === "offer" ? uiT("Provider payments for model usage.") : uiT("Provider management")}</DialogDescription></div>
          <DialogClose className="niu-modal-close" aria-label={uiT("Close dialog")}><X size={18} /></DialogClose>
        </DialogHeader>
        {error && (
          <p role="alert" className="error-text">
            {uiT(error)}
          </p>
        )}
        {dialog === "offer" && <>
          {offerLoad?.loading && <ListRowsSkeleton rows={2} label={uiT("Loading current agreed rates…")} />}
          {(offerLoad?.conflict || !offerLoad?.ready) && !offerLoad?.loading && <div className="space-y-2"><Button type="button" variant="outline" disabled={busy} onClick={() => void loadOfferDetails(offerId, offerLoad?.conflict ? alias : "", Boolean(offerId) || Boolean(offerLoad?.conflict))}>{uiT("Reload saved rates")}</Button><p className="text-sm text-muted-foreground">{offerId || offerLoad?.conflict ? uiT("Reloading replaces your unsaved changes.") : uiT("Reloading preserves your unsaved values.")}</p></div>}
        </>}
        {dialog === "create" ? <ProviderEditor token={token} connection={null} operatingMode={session?.operating_mode} organizationId={organization?.id} disabled={busy} onCreate={createProvider} onSave={async () => {}} /> : (<form
          onSubmit={(event) => void submit(event)}
          className="provider-admin-form"
        >
          {dialog === "offer" && (
            <>
              <div className="grid gap-2">
                <div className="flex items-center justify-between gap-2">
                  <Label htmlFor="supplier-offer-alias">{uiT("Existing upstream model alias")}</Label>
                  {!offerId && configuredAliases.length > 0 && <DropdownMenu><DropdownMenuTrigger asChild><Button type="button" variant="outline" size="sm" disabled={busy || offerLoad?.loading}><span>{uiT("Choose configured model")}</span><ChevronDown size={14} /></Button></DropdownMenuTrigger><DropdownMenuContent align="end" className="max-h-64 overflow-y-auto"><DropdownMenuRadioGroup value={alias} onValueChange={setAlias}>{configuredAliases.map(item => <DropdownMenuRadioItem key={item} value={item}>{item}</DropdownMenuRadioItem>)}</DropdownMenuRadioGroup></DropdownMenuContent></DropdownMenu>}
                </div>
                <Input id="supplier-offer-alias" disabled={busy || offerLoad?.loading} required maxLength={200} value={alias} readOnly={Boolean(offerId)} onChange={(event) => setAlias(event.target.value)} />
              </div>
              <p className="text-sm text-muted-foreground">{uiT("Prices in")}{" "}{currency || uiT("the platform currency (configure in Admin)")}.</p>
              <div className="grid gap-2">
                <Label htmlFor="supplier-input-rate">{uiT("Input payout per million tokens")}</Label>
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
                <Label htmlFor="supplier-cached-input-rate">{uiT("Cache read payout per million tokens")}</Label>
                <Input
                  id="supplier-cached-input-rate"
                  disabled={busy || offerLoad?.loading}
                  inputMode="decimal"
                  aria-describedby="supplier-cached-input-help"
                  value={cachedInputRate}
                  onChange={(event) => setCachedInputRate(event.target.value)}
                />
                <p id="supplier-cached-input-help" className="text-sm text-muted-foreground">{uiT("Leave blank to use the input rate for cached tokens. Zero is a valid rate.")}</p>
              </div>
              <div className="grid gap-2">
                <Label htmlFor="supplier-output-rate">{uiT("Output payout per million tokens")}</Label>
                <Input
                  id="supplier-output-rate"
                  disabled={busy || offerLoad?.loading}
                  required
                  inputMode="decimal"
                  value={outputRate}
                  onChange={(event) => setOutputRate(event.target.value)}
                />
              </div>
              <p>
                {uiT("New rates apply to future requests. Existing earnings keep their original rates.")}</p>
            </>
          )}
          {dialog === "settlement" && (
            <>
              <p>
                {uiT("This records an external payment that has already completed. It does not initiate a transfer. Niu includes every unpaid earning in the selected currency through the cutoff.")}</p>
              {payableBalances.length === 0 ? (
                <Empty className="provider-inline-empty min-h-28 py-5"><EmptyHeader><EmptyMedia variant="icon"><IconReceipt size={18} aria-hidden="true" /></EmptyMedia><EmptyDescription>{uiT("No unpaid earnings are available to settle.")}</EmptyDescription></EmptyHeader></Empty>
              ) : (
                <>
                  <div className="grid gap-2">
                    <Label htmlFor="settlement-currency">{uiT("Currency")}</Label>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          id="settlement-currency"
                          variant="outline"
                          className="w-full justify-between font-normal"
                          disabled={busy || paymentSubmitted}
                        >
                          <span>{settlementCurrency || uiT("Choose currency")}</span>
                          <span className="flex items-center gap-2 text-muted-foreground">
                            {settlementBalance && money(settlementBalance.unpaid_nanos, settlementCurrency)}
                            <ChevronDown size={16} />
                          </span>
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                        <DropdownMenuRadioGroup value={settlementCurrency} onValueChange={setSettlementCurrency}>
                          {payableBalances.map(balance => (
                            <DropdownMenuRadioItem key={balance.currency} value={balance.currency}>
                              {balance.currency} · {money(balance.unpaid_nanos, balance.currency)}
                            </DropdownMenuRadioItem>
                          ))}
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                  <div className="grid gap-2">
                    <Label htmlFor="settlement-cutoff">{uiT("Earnings through")}</Label>
                    <Input
                      id="settlement-cutoff"
                      type="date"
                      required
                      disabled={busy || paymentSubmitted}
                      value={settlementCutoff}
                      onChange={event => setSettlementCutoff(event.target.value)}
                    />
                    <p className="text-sm text-muted-foreground">
                      {uiT("Includes unpaid earnings created on or before this date, through the end of the day in your local time. Later earnings remain unpaid.")}
                    </p>
                  </div>
                  <div className="provider-payment-selection" aria-live="polite" aria-busy={settlementPreviewLoading}>
                    {settlementPreviewLoading && <ListRowsSkeleton rows={1} label={uiT("Calculating unpaid earnings…")} />}
                    {settlementPreviewError && (
                      <div className="space-y-2">
                        <p role="alert">{uiT(settlementPreviewError)}</p>
                        <Button type="button" variant="outline" disabled={busy || paymentSubmitted} onClick={() => setSettlementPreviewReload(value => value + 1)}>
                          {uiT("Retry preview")}
                        </Button>
                      </div>
                    )}
                    {settlementPreview && !settlementPreviewLoading && !settlementPreviewError && (
                      <>
                        <p className="provider-payment-total">
                          <span>{uiF("Unpaid earnings included: {0}", [settlementPreview.entry_count.toLocaleString(readUILocale())])}</span>
                          <strong>{money(settlementPreview.amount_nanos, settlementPreview.currency)}</strong>
                        </p>
                        {settlementPreview.entry_count === 0 ? (
                          <p>{uiT("No unpaid earnings match this cutoff.")}</p>
                        ) : settlementPreview.remaining_entry_count === 0 ? (
                          <p>{uiF("No unpaid earnings remain in {0}.", [settlementPreview.currency])}</p>
                        ) : (
                          <p>{uiF("{0} remains unpaid in {1} across {2} earnings.", [
                            money(settlementPreview.remaining_unpaid_nanos, settlementPreview.currency),
                            settlementPreview.currency,
                            settlementPreview.remaining_entry_count.toLocaleString(readUILocale()),
                          ])}</p>
                        )}
                      </>
                    )}
                  </div>
                  <div className="grid gap-2">
                    <Label htmlFor="settlement-reference">{uiT("External payment reference")}</Label>
                    <Input
                      id="settlement-reference"
                      required
                      maxLength={200}
                      disabled={busy || paymentSubmitted}
                      value={reference}
                      onChange={(event) => setReference(event.target.value)}
                    />
                  </div>
                  <p>
                    {uiT("The recorded amount is the exact sum of the unpaid earnings included. After submission, the reference, currency and cutoff are locked so retries record the same payment.")}</p>
                </>
              )}
            </>
          )}
          {(dialog === "offer-enable" || dialog === "offer-pause") && offerSnapshot && <>
            <p>{offerSnapshot.model_alias}</p>
            <p>{dialog === "offer-enable" ? uiT("Enable this offer at its current agreed rates. A working Provider connection, customer selling price and workspace authorization are still required; upstream access is not verified.") : uiT("Pause this offer to stop new requests using it. Existing requests and billing records remain available.")}</p>
            {offerSnapshot.rate_kind !== "media" && <p>{uiT("Input / 1M tokens")}: {money(offerSnapshot.prompt_rate, offerSnapshot.currency)} · {uiT("Output / 1M tokens")}: {money(offerSnapshot.completion_rate, offerSnapshot.currency)}</p>}
            {dialog === "offer-enable" && (offerSnapshot.rate_kind === "media" || offerSnapshot.cached_prompt_rate != null || offerSnapshot.cache_write_prompt_rate != null || offerSnapshot.reasoning_completion_rate != null || !!offerSnapshot.context_tiers?.length) && <p>{uiT("Additional rates or tiers may apply. Review all saved rates before enabling.")}</p>}
          </>}
          <Button
            type="submit"
            variant={dialog === "offer-pause" ? "destructive" : "default"}
            disabled={
              busy ||
              (dialog === "offer" && (!offerLoad?.ready || offerLoad.loading || offerLoad.conflict || offerLoad.token !== token || offerLoad.supplier !== selected || offerLoad.scope !== operationScope.current)) ||
              (dialog === "settlement" && !settlementReady)
            }
          >
            {busy
              ? uiT("Saving…")
              : dialog === "settlement"
                ? uiT("Record confirmed payment")
                : dialog === "offer-enable" ? uiT("Enable offer")
                  : dialog === "offer-pause" ? uiT("Pause offer") : uiT("Save")}
          </Button>
        </form>)}
      </DialogContent>
    </Dialog>
      {/* AC1 .91 (245): On-demand per-key breakdown dialog for a canonical verified model */}
      <Dialog
        open={Boolean(canonicalUsageDetail)}
        onOpenChange={open => {
          if (!open) setCanonicalUsageDetail(null);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (!consumptionDetailTrigger.current?.isConnected) return;
            event.preventDefault();
            consumptionDetailTrigger.current.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {canonicalUsageDetail?.display_name || canonicalUsageDetail?.canonical_model_id}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {uiT("Usage breakdown by API key over the last 90 days.", "最近 90 天按密钥统计的用量明细。")}
            </DialogDescription>
          </DialogHeader>
          {canonicalUsageDetail && (
            <dl className="divide-y divide-border text-sm">
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT("Last 90 days")}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {uiF("{0} completed calls", [
                    canonicalUsageDetail.completed_operations.toLocaleString(readUILocale()),
                  ])}
                </dd>
              </div>
              {canonicalUsageDetail.by_key.map(k => {
                const keyLabel =
                  typeof k.key_ordinal === "number" && k.key_ordinal > 0
                    ? formatKeyIdentity(
                        {
                          has_credential: true,
                          key_ordinal: k.key_ordinal,
                          credential_hint: k.credential_hint,
                        },
                        locale,
                        k.key_ordinal,
                      )
                    : k.credential_hint || uiT("API key");
                return (
                  <div
                    key={k.vendor_id}
                    className="flex items-baseline justify-between gap-4 py-2.5"
                  >
                    <dt className="text-muted-foreground break-words">
                      {keyLabel}
                      {!k.enabled ? ` · ${uiT("Paused")}` : ""}
                    </dt>
                    <dd className="text-right font-medium tabular-nums text-foreground">
                      {uiF("{0} calls", [k.completed_operations.toLocaleString(readUILocale())])}
                    </dd>
                  </div>
                );
              })}
              <div className="flex items-baseline justify-between gap-4 py-2.5">
                <dt className="text-muted-foreground">{uiT("Payable purchase cost", "应付采购费用")}</dt>
                <dd className="text-right font-medium tabular-nums text-foreground">
                  {canonicalUsageDetail.payable_nanos == null ||
                  canonicalUsageDetail.pending_reconciliation_count > 0
                    ? uiT("Pending review", "待核对")
                    : formatSummaryAmount(
                        canonicalUsageDetail.payable_nanos,
                        canonicalUsageDetail.currency,
                      ).text}
                </dd>
              </div>
            </dl>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => setCanonicalUsageDetail(null)}
            >
              {uiT("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      </PageHeaderTabsTargetContext.Provider>
    </>
  );
}
