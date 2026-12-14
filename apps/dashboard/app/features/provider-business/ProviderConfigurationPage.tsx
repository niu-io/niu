import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { IconShieldCheck as ShieldCheck } from '@tabler/icons-react';
import { Link, useNavigate, useParams } from 'react-router';
import PageHeader, { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { Button } from '@/components/ui/button';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import ConnectGate from '@/shell/ConnectGate';
import { useDashboardContext } from '@/shell/dashboard-context';
import { providerPathSegment, resolveProvider, useProviderParams } from '@/shell/provider-route';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { cachedGet, peekCachedGet, type ProviderConnection } from '@/features/providers/api';
import ProviderDiscoveryDialog, {
  resolveProviderDiscoveryPresentation,
  type ProviderDiscoverySummary,
} from '@/features/providers/components/ProviderDiscoveryDialog';
import LatestBillingEventDialog, {
  type SettledBillingEventSummary,
} from '@/features/providers/components/LatestBillingEventDialog';
import { useScheduledDueRefresh } from '@/features/providers/useScheduledDueRefresh';
import ProvidersView from '@/features/providers/components/ProvidersView';
import ProviderSettings from './ProviderSettings';

type DirectoryProviderSummary = {
  id: string;
  slug?: string;
  name: string;
  ready_models?: number;
  ready_offers?: number;
  recovering_models?: number;
  configured_api_keys?: number;
  api_keys?: number;
  keys?: ProviderConnection[];
  discovery?: ProviderDiscoverySummary | null;
  latest_settled_billing_event?: SettledBillingEventSummary | null;
};

export default function ProviderConfigurationPage({
  resolvedProviderId,
}: {
  resolvedProviderId?: string;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const navigate = useNavigate();
  const context = useDashboardContext();
  const rawParams = useParams<'providerId' | 'supplierId'>();
  const { providerId, supplierId } = useProviderParams();
  const activeSlugOrId = providerId ?? supplierId ?? '';
  const canonicalId = resolvedProviderId || activeSlugOrId;
  const resolvedProvider = context.providerDirectory
    ? resolveProvider(canonicalId, context.providerDirectory)
    : undefined;
  const rawSegment = rawParams.providerId ?? rawParams.supplierId ?? '';
  const activeSlug =
    resolvedProvider?.slug ||
    (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(rawSegment) ? rawSegment : '');
  const navSegment = resolvedProvider ? providerPathSegment(resolvedProvider) : activeSlug || canonicalId;

  const [discoveryDialogOpen, setDiscoveryDialogOpen] = useState(false);
  const discoveryTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [billingEventOpen, setBillingEventOpen] = useState(false);
  const billingTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [reloadTick, setReloadTick] = useState(0);

  const [summary, setSummary] = useState<DirectoryProviderSummary | null>(() => {
    const cached = context.token
      ? peekCachedGet<{ data: DirectoryProviderSummary[] }>(context.token, '/api/v1/admin/providers')?.data
      : null;
    return cached?.find(item => item.id === canonicalId || item.slug === activeSlug) ?? null;
  });

  useEffect(() => {
    if (!context.token || !canonicalId) return;
    const controller = new AbortController();
    const refresh = () => {
      void cachedGet<{ data: DirectoryProviderSummary[] }>(context.token, '/api/v1/admin/providers', {
        signal: controller.signal,
        force: true,
      })
        .then(res => {
          if (controller.signal.aborted) return;
          const match = (res.data ?? []).find(item => item.id === canonicalId || item.slug === activeSlug);
          if (match) setSummary(match);
        })
        .catch(() => {
          /* Provider identity falls back cleanly to directory context. */
        });
    };
    refresh();
    window.addEventListener('niu:provider-connections-updated', refresh);
    window.addEventListener('niu:provider-profile-updated', refresh);
    return () => {
      controller.abort();
      window.removeEventListener('niu:provider-connections-updated', refresh);
      window.removeEventListener('niu:provider-profile-updated', refresh);
    };
  }, [context.token, canonicalId, activeSlug, reloadTick]);

  const scheduledDueTimestamps = useMemo(() => {
    const out: string[] = [];
    const disc = summary?.discovery;
    if (!disc) return out;
    for (const r of disc.receipts ?? []) {
      if (r.enabled && r.next_check_at) out.push(r.next_check_at);
    }
    if (disc.next_upcoming_check_at) out.push(disc.next_upcoming_check_at);
    for (const m of disc.discovered_models_detail ?? []) {
      if (m.pricing_next_check_at) out.push(m.pricing_next_check_at);
    }
    return out;
  }, [summary?.discovery]);

  const hasActiveWork = useMemo(
    () =>
      (summary?.discovery?.preparing_models ?? 0) > 0 ||
      summary?.discovery?.status === 'preparing',
    [summary?.discovery],
  );

  const { nowMs, refreshIfStale } = useScheduledDueRefresh({
    dueTimestamps: scheduledDueTimestamps,
    hasActiveWork,
    enabled: Boolean(context.token && canonicalId),
    onRefresh: useCallback(() => {
      setReloadTick(v => v + 1);
    }, []),
  });

  if (!(context.session?.kind === 'installation' || context.session?.permissions?.platform_admin)) {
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
  }

  const displayName = summary?.name || resolvedProvider?.name || uiT('Providers');
  const presentation = resolveProviderDiscoveryPresentation({
    providerSlugOrId: navSegment || canonicalId,
    discovery: summary?.discovery,
    readyModelsFallback: summary?.ready_models ?? summary?.ready_offers,
    recoveringModelsFallback: summary?.recovering_models,
    configuredKeysFallback: summary?.configured_api_keys ?? summary?.api_keys,
    keys: summary?.keys ?? [],
    t: uiT,
    format: uiF,
  });
  const modelsCatalogHref = presentation.modelsHref;

  return (
    <div className="space-y-6 pb-6">
      <ProviderDiscoveryDialog
        open={discoveryDialogOpen}
        providerName={displayName}
        providerSlugOrId={navSegment || canonicalId}
        discovery={summary?.discovery}
        nowMs={nowMs}
        onClose={() => setDiscoveryDialogOpen(false)}
        onCloseAutoFocus={event => {
          if (!discoveryTriggerRef.current?.isConnected) return;
          event.preventDefault();
          discoveryTriggerRef.current.focus();
        }}
      />

      <LatestBillingEventDialog
        open={billingEventOpen}
        providerName={displayName}
        event={summary?.latest_settled_billing_event ?? null}
        onClose={() => setBillingEventOpen(false)}
        onCloseAutoFocus={event => {
          if (!billingTriggerRef.current?.isConnected) return;
          event.preventDefault();
          billingTriggerRef.current.focus();
        }}
      />

      <Tabs
        value="keys"
        onValueChange={next => {
          if (next === 'usage' && navSegment) {
            navigate(`/admin/providers/${encodeURIComponent(navSegment)}/usage`);
          }
        }}
      >
        <PageHeader
          title={displayName}
          syncRouteTitle={Boolean(displayName)}
          tabs={
            <TabsList variant="line" aria-label={uiT('Provider sections')}>
              <TabsTrigger value="keys">{uiT('Keys')}</TabsTrigger>
              <TabsTrigger value="usage">{uiT('Usage & settlement')}</TabsTrigger>
            </TabsList>
          }
        />
      </Tabs>

      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <h1 className="text-lg font-semibold leading-snug text-foreground break-words">
            {displayName}
          </h1>
          <p className="flex flex-wrap items-center gap-x-1.5 text-xs text-muted-foreground">
            <span>{presentation.subtitle}</span>
            {(summary?.discovery?.ready_models ?? summary?.ready_models ?? 0) > 0 &&
              summary?.latest_settled_billing_event && (
                <>
                  <span aria-hidden="true">·</span>
                  <Button
                    ref={billingTriggerRef}
                    type="button"
                    variant="link"
                    size="sm"
                    className="h-auto p-0 text-xs font-medium text-foreground underline underline-offset-2 hover:text-primary"
                    onClick={() => setBillingEventOpen(true)}
                  >
                    {summary.latest_settled_billing_event.waived
                      ? uiT('Latest call · Waived', '最近调用 · 免扣款')
                      : uiT('Auto-billed', '已自动计费')}
                  </Button>
                </>
              )}
          </p>
        </div>
        {presentation.actionKind === 'models' ? (
          <Button asChild variant="outline" size="sm">
            <Link to={modelsCatalogHref}>{presentation.actionLabel}</Link>
          </Button>
        ) : (
          <Button
            ref={discoveryTriggerRef}
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              setDiscoveryDialogOpen(true);
              refreshIfStale();
            }}
          >
            {presentation.actionLabel}
          </Button>
        )}
      </div>

      <PageHeaderTabsTargetContext.Provider value="">
        <ConnectGate>
          {({ token, session, refreshWorkspace }) =>
            session ? (
              <ProvidersView
                embedded
                key={`keys:${token}:${canonicalId}`}
                token={token}
                session={session}
                refreshWorkspace={refreshWorkspace}
                catalogPath={modelsCatalogHref}
                providerId={canonicalId}
                providerSlug={activeSlug || canonicalId}
                providerName={displayName}
                organizationId={context.organization?.id}
                discoveryReceipts={summary?.discovery?.receipts}
                onOpenDiscoveryResult={trigger => {
                  discoveryTriggerRef.current = trigger;
                  setDiscoveryDialogOpen(true);
                  refreshIfStale();
                }}
              />
            ) : (
              <section className="rounded-[var(--radius-panel)] bg-card p-5">
                <FormSectionSkeleton fields={2} label={uiT('Checking session permissions…')} />
              </section>
            )
          }
        </ConnectGate>

        <details className="space-y-3">
          <summary className="cursor-pointer text-sm font-medium text-muted-foreground hover:text-foreground">
            {uiT('Profile and integration')}
          </summary>
          <ProviderSettings key={`profile:${canonicalId}`} />
        </details>
      </PageHeaderTabsTargetContext.Provider>
    </div>
  );
}
