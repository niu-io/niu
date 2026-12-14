import type { PlatformConnectionIncident } from '@niu-io/sdk/admin';
import type { ProviderCostReconciliation } from '@/features/providers/api';
import { request } from '@/lib/api-client';

export type IncidentLegSummary = {
  provider_name: string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
};

export type IncidentOperationRecord = {
  operation_id: string;
  occurred_at: string;
  workspace_name: string;
  outcome: 'switched_succeeded' | 'incomplete' | string;
  failed_leg: IncidentLegSummary;
  succeeded_leg?: IncidentLegSummary | null;
  charge_count: number;
  charge_nanos: string;
  charge_currency?: string | null;
  outstanding_hold_nanos: string;
  outstanding_hold_currency?: string | null;
  provider_expense?: {
    amount_nanos: string;
    currency: string;
    status: 'settled' | 'pending' | string;
  } | null;
};

export type IncidentOperationImpact = {
  total_requests: number;
  direct_succeeded: number;
  switched_succeeded: number;
  incomplete_requests: number;
  actual_charges_count: number;
  actual_charges_nanos: string;
  actual_charges_currency?: string | null;
  outstanding_hold_nanos: string;
  workspace_names: string[];
  operations?: IncidentOperationRecord[];
};

export type IncidentHealthySibling = {
  vendor_id: string;
  provider_id?: string | null;
  same_provider?: boolean;
  provider_name?: string | null;
  key_ordinal?: number | null;
  credential_hint?: string | null;
};

export type IncidentRevalidationState = {
  state: 'scheduled' | 'checking' | 'recovered' | 'none' | string;
  next_check_at?: string | null;
  last_checked_at?: string | null;
  last_outcome?: string | null;
  attempts?: number;
};

export type EnrichedConnectionIncident = PlatformConnectionIncident & {
  vendor_id?: string | null;
  vendor_revision?: number | null;
  vendor_created_at?: string | null;
  canonical_model_id?: string | null;
  key_ordinal?: number | null;
  credential_hint?: string | null;
  current_credential_hint?: string | null;
  credential_version?: number | null;
  current_credential_version?: number | null;
  credential_replaced?: boolean;
  credential_rotated_at?: string | null;
  resolution_kind?: string | null;
  first_recovered_request_at?: string | null;
  revalidation?: IncidentRevalidationState | null;
  active_healthy_siblings?: IncidentHealthySibling[];
  operation_impact?: IncidentOperationImpact | null;
};

export type IncidentPage = {
  data: EnrichedConnectionIncident[];
  next_before: string | null;
  coverage: { request_observed: true; proactive_probe: 'not_configured' };
  cost_reconciliations?: ProviderCostReconciliation[];
};

export async function loadIncidents(token: string, status: 'active' | 'resolved', signal: AbortSignal, before?: string): Promise<IncidentPage> {
  const query = new URLSearchParams({ status });
  if (before) query.set('before', before);
  const page = await request<IncidentPage>(token, `/api/v1/admin/incidents?${query}`, 'GET', undefined, signal);
  const date = (value: unknown) => typeof value === 'string' && Number.isFinite(Date.parse(value));
  if (!Array.isArray(page?.data) || page.data.some(item =>
    !item || !/^incident-[1-9][0-9]*$/.test(item.reference)
    || typeof item.connection_name !== 'string' || !item.connection_name.trim()
    || typeof item.model !== 'string' || !item.model.trim()
    || !['account_restricted', 'authentication_rejected', 'repeated_upstream_failures'].includes(item.cause)
    || item.status !== status || !date(item.first_observed_at) || !date(item.last_observed_at)
    || !/^[1-9][0-9]*$/.test(item.observations)
    || (item.status === 'active' ? item.recovered_at !== null : !date(item.recovered_at))
    || (item.provider !== null && (!item.provider || typeof item.provider.name !== 'string'
      || typeof item.provider.slug !== 'string' || !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(item.provider.slug)))
    || !item.notifications || !['delivered', 'incomplete', 'failed', 'sending', 'queued', 'no_recipients'].includes(item.notifications.state)
    || !['workspaces', 'delivered', 'failed', 'cancelled', 'queued', 'sending', 'not_configured', 'authority_inactive'].every(key => typeof (item.notifications as unknown as Record<string, unknown>)[key] === 'number' && Number.isInteger((item.notifications as unknown as Record<string, unknown>)[key]) && ((item.notifications as unknown as Record<string, unknown>)[key] as number) >= 0))
    || (page.next_before !== null && !/^incident-[1-9][0-9]*$/.test(page.next_before))
    || !page.coverage || page.coverage.request_observed !== true || page.coverage.proactive_probe !== 'not_configured') {
    throw new Error('Connection incident evidence could not be read.');
  }
  return page;
}
