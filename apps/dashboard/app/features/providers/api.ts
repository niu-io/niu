import type { VideoSchema } from './video-schema';
import type { CatalogMetadata } from '@/shell/dashboard-context';
export function connectionProtocolLabel(base: string, adapter: ProviderAdapter) {
  return base.replace(/\/+$/, '') === 'https://api.typesafe.ai/v1' ? 'System One' : providerAdapterApiLabels[adapter];
}

export type ProviderIntegrationType = 'openrouter' | 'newapi' | 'litellm' | 'custom' | 'fastrouter' | 'babelark' | 'qiniu' | 'deepseek' | 'google' | 'openai' | 'anthropic' | 'qwen' | 'glm' | 'volcengine' | 'minimax' | 'minimax-cn' | 'typesafe';
export type ProviderIntegration = {
  integration_type: ProviderIntegrationType | null;
  effective_type: ProviderIntegrationType;
  source: 'connection' | 'provider' | 'unspecified';
  revision: number;
};
export const integrationLabels: Record<ProviderIntegrationType, string> = {
  openrouter: 'OpenRouter', newapi: 'New API', litellm: 'LiteLLM', custom: 'Custom', fastrouter: 'FastRouter', babelark: 'BabelArk', qiniu: 'Qiniu', deepseek: 'DeepSeek', google: 'Google AI Studio', openai: 'OpenAI', anthropic: 'Anthropic', qwen: 'Qwen', glm: 'GLM', volcengine: 'Volcengine Ark', minimax: 'MiniMax (minimax.io)', 'minimax-cn': 'MiniMax (minimax.cn)', typesafe: 'TypeSafe',
};
export const builtinBrandIntegrations = ['openrouter', 'qiniu', 'deepseek', 'google', 'openai', 'anthropic', 'qwen', 'glm', 'volcengine', 'minimax', 'minimax-cn', 'babelark', 'fastrouter', 'typesafe'] as const;
export type BuiltinBrandIntegrationType = (typeof builtinBrandIntegrations)[number];
const builtinBrandSlugAliases: Record<string, BuiltinBrandIntegrationType> = {
  'google-ai-studio': 'google',
  'google-gemini': 'google',
  'qwen-alibaba-cloud-model-studio': 'qwen',
  'glm-zhipu-ai': 'glm',
  'volcengine-ark': 'volcengine',
  'minimax-minimax-io': 'minimax',
  'minimax-minimax-cn': 'minimax-cn',
  'typesafe-jev': 'typesafe',
  jev: 'typesafe',
};
export const gatewayIntegrationTypes: ProviderIntegrationType[] = ['custom', 'newapi', 'litellm'];
export function resolveBuiltinBrandSlug(value: string | null | undefined): BuiltinBrandIntegrationType | null {
  const normalized = value?.trim().toLowerCase();
  if (!normalized) return null;
  if ((builtinBrandIntegrations as readonly string[]).includes(normalized)) {
    return normalized as BuiltinBrandIntegrationType;
  }
  return builtinBrandSlugAliases[normalized] ?? null;
}
export function isBuiltinBrandIntegration(value: string | null | undefined): value is BuiltinBrandIntegrationType {
  return Boolean(value && (builtinBrandIntegrations as readonly string[]).includes(value));
}
export type ProviderAdapter = 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark';
export type VendorAdapter = ProviderAdapter;

export const providerAdapterLabels: Record<ProviderAdapter, string> = {
  openrouter: 'OpenRouter', openai: 'OpenAI', anthropic: 'Anthropic',
  gemini: 'Google Gemini', ark: 'Volcengine Ark',
};
export const vendorAdapterLabels = providerAdapterLabels;

export const providerAdapterApiLabels: Record<ProviderAdapter, string> = {
  openrouter: 'OpenRouter API', openai: 'OpenAI-compatible API',
  anthropic: 'Anthropic Messages API', gemini: 'Google Gemini API', ark: 'Ark-compatible API',
};
export const vendorAdapterApiLabels = providerAdapterApiLabels;

export type ProviderCredentialJobSummary = {
  id: string;
  idempotency_key?: string | null;
  vendor_id?: string | null;
  provider_id?: string | null;
  preset_id?: string | null;
  operation: 'connect' | 'replace' | 'resume' | 'revalidate';
  status: 'queued' | 'running' | 'succeeded' | 'partial' | 'failed' | 'transient_error' | 'canceled';
  stage: 'verify_credential' | 'discover_models' | 'resolve_pricing' | 'live_probe' | 'publish' | 'completed';
  candidate_hint?: string | null;
  ready_count: number;
  recovering_count: number;
  failed_count: number;
  last_error_code?: string | null;
  last_error?: string | null;
  attempt_count: number;
  next_attempt_at?: string | null;
  started_at: string;
  finished_at?: string | null;
};

export type ProviderConnection = {
  id: string;
  name: string;
  adapter: ProviderAdapter;
  api_base: string;
  enabled: boolean;
  revision: number;
  has_credential: boolean;
  integration_type?: ProviderIntegrationType | string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
  credential_effective_revision?: number;
  credential_rotated_at?: string | null;
  created_at?: string;
  updated_at?: string;
  verification_status?: 'unverified' | 'verifying' | 'verified' | 'failed' | 'transient_error';
  verification_started_at?: string | null;
  last_verified_at?: string | null;
  last_verification_error_code?: string | null;
  last_verification_error?: string | null;
  next_verification_at?: string | null;
  pending_operation?: 'connect' | 'replace' | 'resume' | null;
  pending_started_at?: string | null;
  pending_error_code?: string | null;
  pending_error?: string | null;
  pending_next_check_at?: string | null;
  last_used_at?: string | null;
  cooling_down?: boolean;
  cooldown_until?: string | null;
  isolation_cause?: string | null;
  requires_recovery_evidence?: boolean;
  revalidation_next_check_at?: string | null;
  revalidation_checking?: boolean;
  last_revalidation_at?: string | null;
  last_revalidation_outcome?: string | null;
  active_incident_count?: number;
  owner_funded?: boolean;
  access_scope?: 'commercial' | 'personal' | 'internal';
  provider?: { id: string; slug?: string; name: string } | null;
  supplier?: { id: string; slug?: string; name: string } | null;
  active_job?: ProviderCredentialJobSummary | null;
};
export type Vendor = ProviderConnection;

export type ProviderPauseImpactModel = {
  alias: string;
  model_id: string;
  takeover_source?: 'sibling_key' | 'alternative_provider';
};

export type ProviderPauseImpact = {
  connection_id: string;
  name?: string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
  enabled: boolean;
  revision: number;
  remaining_active_keys: number;
  automatic_takeover: boolean;
  has_interruption?: boolean;
  automatic_takeover_keys?: Array<{ id: string; key_ordinal?: number | null; credential_hint?: string | null }>;
  taken_over_models: ProviderPauseImpactModel[];
  interrupted_models: ProviderPauseImpactModel[];
  total_impacted_models: number;
};

export type PresetKeyConnectResponse = {
  outcome: 'created' | 'duplicate' | 'idempotent' | 'in_progress' | 'pending_verification' | 'verification_uncertain';
  duplicate?: boolean;
  data?: ProviderConnection | null;
  job?: ProviderCredentialJobSummary | null;
  job_id?: string;
  provider_id?: string;
  error?: { type?: string; message?: string };
};

export type ReplaceKeyResponse = {
  outcome:
    | 'replaced'
    | 'duplicate'
    | 'idempotent'
    | 'in_progress'
    | 'pending_verification'
    | 'verification_uncertain'
    | 'already_recovered';
  duplicate?: boolean;
  recovered_at?: string | null;
  data?: ProviderConnection | null;
  job?: ProviderCredentialJobSummary | null;
  job_id?: string;
  reauthorized_offers?: number;
  error?: { type?: string; message?: string };
};

export type PauseKeyResponse = {
  data: ProviderConnection;
};

export type ResumeKeyResponse = {
  outcome: 'resumed' | 'idempotent' | 'in_progress' | 'pending_verification' | 'verification_uncertain';
  data?: ProviderConnection | null;
  job?: ProviderCredentialJobSummary | null;
  job_id?: string;
  reauthorized_offers?: number;
  recovered_models?: string[];
  error?: { type?: string; message?: string };
};

export type ModelCapabilities = {
  catalog?: CatalogMetadata;
  video_schema?: VideoSchema;
  supports_tool_calls: boolean;
  supports_streaming_tool_calls: boolean;
  supports_structured_output: boolean;
  supports_embeddings: boolean;
  supports_embedding_dimensions: boolean;
  supports_embedding_base64: boolean;
  supports_responses: boolean;
  supports_messages: boolean;
  supports_messages_streaming: boolean;
  supports_messages_tools: boolean;
  supports_messages_streaming_tools: boolean;
  supports_generate_content: boolean;
  supports_generate_content_streaming: boolean;
};

export type ProviderModel = {
  public_model_id?: string | null;
  alias: string;
  vendor_id: string;
  upstream_model: string;
  public_catalog: boolean;
  enabled: boolean;
  capabilities: ModelCapabilities;
  available?: boolean;
  has_text_offer?: boolean;
  owner_funded?: boolean;
  pricing: Record<string, unknown> | null;
  revision: number;
};
export type VendorModel = ProviderModel;

export type ProviderCatalogModel = {
  catalog?: CatalogMetadata;
  id: string;
  name: string;
  context_length: number | null;
};

export type ProviderDiscoveryEvidence = {
  integration: ProviderIntegration;
  inventory_scope: 'credential_filtered' | 'instance_reported';
  credential_access: 'catalog_read_succeeded';
  inference_verified: false;
  management_access: 'not_checked';
  prices: 'advertised_only';
};

export type ProviderModelCheck = {
  status:
    | 'connected'
    | 'credentials_rejected'
    | 'account_chat_banned'
    | 'endpoint_unavailable'
    | 'private_endpoint_blocked'
    | 'invalid_endpoint'
    | 'redirect_blocked'
    | 'provider_rate_limited'
    | 'provider_error'
    | 'model_catalog_unavailable'
    | 'model_catalog_too_large'
    | 'invalid_model_catalog';
  model: 'listed' | 'not_listed' | 'unknown';
  http_status: number | null;
  duration_ms: number;
  checked_at_ms: number;
};

export type ProviderConnectionWrite = {
  name: string;
  api_base: string;
  enabled: boolean;
  api_key?: string;
  expected_revision: number;
};
export type VendorWrite = ProviderConnectionWrite;

export type ModelWrite = Omit<ProviderModel, 'public_model_id' | 'vendor_id' | 'revision' | 'pricing' | 'available' | 'owner_funded'> & {
  pricing?: Record<string, unknown> | null;
  expected_revision: number | null;
};

import { ApiRequestError as ProviderRequestError, cachedGet, markCachedStale, peekCachedGet, prefetchGet, request } from '@/lib/api-client';
export { cachedGet, markCachedStale, peekCachedGet, prefetchGet, ProviderRequestError, ProviderRequestError as VendorRequestError, request };

// A timeout, transport failure or server error cannot establish that a write
// was rejected before commit. Explicit client rejections retain correction flow.
export function writeMayHaveCommitted(reason: unknown): boolean {
  return !(reason instanceof ProviderRequestError && reason.status >= 400 && reason.status < 500 && reason.status !== 408);
}

export function defaultApiBase(adapter: ProviderAdapter) {
  const defaults: Record<ProviderAdapter, string> = {
    openrouter: 'https://openrouter.ai/api/v1', openai: 'https://api.openai.com/v1',
    anthropic: 'https://api.anthropic.com/v1', gemini: 'https://generativelanguage.googleapis.com/v1beta',
    // Ark-compatible services need their own explicit configured endpoint.
    ark: '',
  };
  return defaults[adapter];
}

export function emptyCapabilities(): ModelCapabilities {
  return {
    supports_tool_calls: false,
    supports_streaming_tool_calls: false,
    supports_structured_output: false,
    supports_embeddings: false,
    supports_embedding_dimensions: false,
    supports_embedding_base64: false,
    supports_responses: false,
    supports_messages: false,
    supports_messages_streaming: false,
    supports_messages_tools: false,
    supports_messages_streaming_tools: false,
    supports_generate_content: false,
    supports_generate_content_streaming: false,
  };
}

const NON_CHAT_MODALITY_TOKENS = new Set([
  'video', 'seedance', 'wan2', 'kling', 'veo', 'sora', 'vidu', 'hailuo', 'luma',
  'runway', 'seedream', 'flux', 'imagen', 'kolors', 'embedding', 'embeddings',
  'embed', 'rerank', 'reranker', 'whisper', 'tts', 'asr', 'moderation',
]);

function hasNonChatModalityToken(identifier?: string): boolean {
  if (!identifier) return false;
  return identifier
    .split(/[^A-Za-z0-9]+/)
    .some(token => token.length > 0 && NON_CHAT_MODALITY_TOKENS.has(token.toLowerCase()));
}

/** Default capabilities for a newly created model route: standard OpenAI-compatible
 *  Chat models default-allow tools & structured output unless upstream catalog
 *  parameters explicitly omit them or the model is a non-chat modality. */
export function defaultCapabilitiesForAdapter(
  adapter?: ProviderAdapter,
  upstreamModel?: string,
  catalog?: ProviderCatalogModel['catalog'],
): ModelCapabilities {
  const base = emptyCapabilities();
  if (adapter !== 'openai' && adapter !== 'openrouter') return base;
  const outputs = catalog?.output_modalities;
  const nonTextOutput = Array.isArray(outputs) && outputs.length > 0 && !outputs.includes('text');
  if (nonTextOutput || hasNonChatModalityToken(upstreamModel)) return base;
  const params = catalog?.supported_parameters;
  if (Array.isArray(params) && params.length > 0) {
    const lower = new Set(params.map(p => p.toLowerCase()));
    const tools = lower.has('tools');
    return {
      ...base,
      supports_tool_calls: tools,
      supports_streaming_tool_calls: tools,
      supports_structured_output: lower.has('structured_outputs') || lower.has('response_format'),
      supports_responses: lower.has('responses'),
    };
  }
  return {
    ...base,
    supports_tool_calls: true,
    supports_streaming_tool_calls: true,
    supports_structured_output: true,
  };
}

/** True when a connection belongs to a built-in provider preset whose endpoint
 *  and protocol are server-managed (endpoint controls must NEVER appear, and
 *  custom endpoints must NEVER borrow official preset key-acquisition links). */
export function isBuiltinPresetConnection(
  connection: Pick<ProviderConnection, 'integration_type' | 'adapter' | 'api_base'> | null | undefined,
  providerSlugOrIntegration?: string | null,
  expectedPresetApiBase?: string | null,
): boolean {
  if (!connection) return false;
  if (
    connection.integration_type &&
    ['custom', 'newapi', 'litellm'].includes(connection.integration_type.toLowerCase())
  ) {
    return false;
  }
  const matchedBrand =
    resolveBuiltinBrandSlug(connection.integration_type) ??
    resolveBuiltinBrandSlug(providerSlugOrIntegration);
  if (!matchedBrand) return false;
  if (expectedPresetApiBase && connection.api_base) {
    const normalizeUrl = (value: string) => value.trim().replace(/\/+$/, '').toLowerCase();
    if (normalizeUrl(connection.api_base) !== normalizeUrl(expectedPresetApiBase)) {
      return false;
    }
  }
  return true;
}

export function createIdempotencyKey(prefix: string): string {
  const random = typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
    ? crypto.randomUUID()
    : `${Date.now()}-${Math.random().toString(36).slice(2, 12)}`;
  return `${prefix}-${random}`.slice(0, 128);
}

export function connectPresetKey(
  token: string,
  presetId: string,
  apiKey: string,
  options?: { providerId?: string; idempotencyKey?: string; signal?: AbortSignal },
): Promise<PresetKeyConnectResponse> {
  return request<PresetKeyConnectResponse>(
    token,
    `/api/v1/admin/providers/presets/${encodeURIComponent(presetId)}/keys`,
    'POST',
    {
      api_key: apiKey,
      ...(options?.providerId ? { provider_id: options.providerId } : {}),
    },
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export function replaceVendorKey(
  token: string,
  connectionId: string,
  apiKey: string,
  expectedRevision: number,
  options?: {
    idempotencyKey?: string;
    signal?: AbortSignal;
    requireIncidentActive?: boolean;
    incidentReference?: string;
  },
): Promise<ReplaceKeyResponse> {
  return request<ReplaceKeyResponse>(
    token,
    `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}/replace`,
    'POST',
    {
      api_key: apiKey,
      expected_revision: expectedRevision,
      ...(options?.requireIncidentActive ? { require_incident_active: true } : {}),
      ...(options?.incidentReference ? { incident_reference: options.incidentReference } : {}),
    },
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export function getVendorPauseImpact(
  token: string,
  connectionId: string,
  signal?: AbortSignal,
): Promise<{ data: ProviderPauseImpact }> {
  return request<{ data: ProviderPauseImpact }>(
    token,
    `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}/impact`,
    'GET',
    undefined,
    signal,
  );
}

export function pauseVendorKey(
  token: string,
  connectionId: string,
  input: {
    expected_revision: number;
    allow_interruption?: boolean;
    confirmed_interrupted_models?: string[];
  },
  signal?: AbortSignal,
): Promise<PauseKeyResponse> {
  return request<PauseKeyResponse>(
    token,
    `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}/pause`,
    'POST',
    input,
    signal,
  );
}

export function resumeVendorKey(
  token: string,
  connectionId: string,
  expectedRevision: number,
  options?: { idempotencyKey?: string; signal?: AbortSignal },
): Promise<ResumeKeyResponse> {
  return request<ResumeKeyResponse>(
    token,
    `/api/v1/admin/providers/connections/${encodeURIComponent(connectionId)}/resume`,
    'POST',
    { expected_revision: expectedRevision },
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export type CredentialJobLookupResponse = {
  data: ProviderCredentialJobSummary;
  vendor?: ProviderConnection | null;
};

export function lookupCredentialJob(
  token: string,
  params: {
    operation: 'connect' | 'replace' | 'resume';
    idempotencyKey: string;
    preset?: string;
    connectionId?: string;
  },
  signal?: AbortSignal,
): Promise<CredentialJobLookupResponse> {
  const qs = new URLSearchParams({
    operation: params.operation,
    idempotency_key: params.idempotencyKey,
  });
  if (params.preset) qs.set('preset', params.preset);
  if (params.connectionId) qs.set('connection_id', params.connectionId);
  return request<CredentialJobLookupResponse>(
    token,
    `/api/v1/admin/providers/jobs?${qs.toString()}`,
    'GET',
    undefined,
    signal,
  );
}

export type CustomEndpointConnectResponse = {
  outcome: 'connected' | 'duplicate' | 'idempotent' | 'in_progress' | 'pending_verification';
  duplicate?: boolean;
  data?: ProviderConnection | null;
  provider?: { id: string; slug: string; name: string } | null;
  job?: ProviderCredentialJobSummary | null;
  error?: { type?: string; message?: string };
};

export function connectCustomEndpoint(
  token: string,
  input: { api_base: string; api_key?: string; provider_id?: string },
  options?: { idempotencyKey?: string; signal?: AbortSignal },
): Promise<CustomEndpointConnectResponse> {
  return request<CustomEndpointConnectResponse>(
    token,
    '/api/v1/admin/providers/custom/connect',
    'POST',
    {
      api_base: input.api_base,
      ...(input.provider_id ? { provider_id: input.provider_id } : {}),
      ...(input.api_key !== undefined && input.api_key !== '' ? { api_key: input.api_key } : {}),
    },
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export type ProviderCostReconciliation = {
  provider_id: string;
  provider_name: string;
  provider_slug: string;
  canonical_model_id: string;
  display_name?: string;
  actual_vendor_id: string;
  actual_key_ordinal?: number | null;
  actual_credential_hint?: string | null;
  actual_created_at?: string | null;
  attributed_vendor_id: string;
  attributed_key_ordinal?: number | null;
  attributed_credential_hint?: string | null;
  attributed_created_at?: string | null;
  status: string;
  reason: string;
  affected_requests: number;
  total_customer_charge_nanos: string;
  customer_charge_currency?: string | null;
  customer_charge_unchanged: boolean;
  latest_detected_at?: string | null;
  provider_completed_requests?: number;
};

export type ProviderKeyAccount = {
  vendor_id: string;
  key_ordinal?: number | null;
  credential_version: number;
  credential_hint?: string | null;
  enabled?: boolean;
  created_at?: string | null;
  account_scope_key?: string;
  account_verified?: boolean;
};

export type ProviderProcurementReadback = {
  payable_bps: number | null;
  payable_percent: string | null;
  zhe_label_zh: string | null;
  example_base: string;
  example_payable: string | null;
  currency: string;
  reference_lookup_status: string;
  unknown_cost_acknowledged?: boolean;
  non_binding_kind?:
    | 'historical_current_unknown'
    | 'historical_only'
    | 'estimate_or_unconfirmed'
    | 'negated_terms'
    | string
    | null;
  historical_rate_bps?: number | null;
  historical_rate_percent?: string | null;
  historical_rate_zhe_zh?: string | null;
  historical_period_zh?: string | null;
  historical_period_en?: string | null;
  dimension_rates?: Array<{
    dimension: 'input' | 'output' | 'cached_input' | 'reasoning_output' | string;
    payable_bps: number | null;
    payable_percent: string | null;
    zhe_label_zh: string | null;
    is_official_list: boolean;
    is_free: boolean;
  }>;
  rebate_hint?: {
    rate_bps: number | null;
    rate_percent: string | null;
    period: 'quarterly' | 'monthly' | 'annual' | 'post_period' | string;
    basis: 'official_list' | 'discounted_net' | 'unspecified' | string;
  } | null;
  has_scheduled_check?: boolean;
  effective_from?: string | null;
  effective_local_date?: string | null;
  effective_from_is_future?: boolean;
  effective_until?: string | null;
  effective_until_inclusive_local_date?: string | null;
  period_label_zh?: string | null;
  period_label_en?: string | null;
  relative_duration?: {
    count: number;
    unit: string;
    label_zh: string;
    label_en: string;
  } | null;
  monthly_minimum?: {
    amount_nanos: string | null;
    amount_display: string;
    currency: string;
    charge_amount_display?: string | null;
    charge_currency?: string | null;
    threshold_charge_mismatch?: boolean;
    has_account_scope: boolean;
    has_post_discount_basis: boolean;
    basis?: string | null;
  } | null;
  resumed_baseline?: {
    term_id: string;
    version: number;
    basis_kind: string;
    discount_bps?: number | null;
    zhe_label_zh?: string | null;
    payable_percent?: string | null;
    resumes_at: string;
  } | null;
  unresolved_qualifiers?: string[];
  has_prior_active_agreement?: boolean;
  limited_tier_label?: string | null;
  addon_fee_breakdown?: {
    base_bps: number;
    fee_bps: number;
    fee_base: 'official' | 'discounted';
    combined_bps: number;
    fee_example_amount: string;
  } | null;
  clarification_en: string | null;
  clarification_zh: string | null;
};

export type WorkspaceSellingTarget = {
  organization_id: string;
  organization_name: string;
  project_id: string;
  project_name: string;
  project_slug: string;
};

export type SellingAuthorizationInput = {
  scope_type: 'workspace' | 'platform_standard';
  workspace_id?: string;
  organization_id?: string;
  scope_kind?: 'models' | 'standard_text';
  models?: string[];
  rule_kind:
    | 'workspace_waiver'
    | 'pass_through_verified_upstream'
    | 'verified_publisher_list'
    | 'fixed_rate';
  prompt_rate_per_million?: string;
  completion_rate_per_million?: string;
  statement_summary?: string;
};

export type SellingAuthorizationProposal = {
  required: boolean;
  recommended_scope_type: 'workspace' | 'platform_standard';
  recommended_scope_kind?: 'models' | 'standard_text';
  recommended_rule_kind:
    | 'workspace_waiver'
    | 'pass_through_verified_upstream'
    | 'verified_publisher_list'
    | 'fixed_rate';
  future_models_included?: boolean;
  currency: string;
  uncovered_models: string[];
  existing_prices_unchanged: boolean;
  customer_prompt_per_million?: string | null;
  customer_completion_per_million?: string | null;
  workspaces: WorkspaceSellingTarget[];
};

export type ProviderProcurementTermsRecord = {
  id: string;
  provider_id: string;
  account_scope_key: string;
  account_verified: boolean;
  scope_key: string;
  version: number;
  status: string;
  basis_kind: string;
  currency: string;
  discount_bps: number | null;
  fixed_prompt_rate: number | null;
  fixed_completion_rate: number | null;
  fixed_cached_prompt_rate?: number | null;
  model_scope: Record<string, unknown>;
  pricing_mode: string;
  effective_from: string;
  effective_until: string | null;
  source_timezone: string;
  clause_text: string;
  parsed_summary?: Record<string, unknown>;
  monthly_minimum_spend_nanos?: number | null;
  monthly_minimum_currency?: string | null;
  monthly_minimum_basis?: string | null;
  unresolved_qualifiers?: unknown;
  authorized_by_actor: string;
  created_at: string;
};

export type ProviderMonthlyMinimumReconciliation = {
  term_id?: string;
  term_version?: number;
  account_scope_key: string;
  billing_month: string;
  period_start?: string;
  period_end?: string;
  source_timezone?: string;
  as_of_contract_date?: string;
  currency: string;
  basis?: string;
  minimum_spend_nanos: string;
  eligible_discounted_spend_nanos: string;
  shortfall_nanos: string | null;
  effective_payable_nanos: string | null;
  met_minimum?: boolean;
  period_closed: boolean;
  pending_reconciliation_count: number;
  status: 'in_progress' | 'pending_reconciliation' | 'final_reconciled' | string;
};

export type ProviderProcurementTermsListResponse = {
  data: ProviderProcurementTermsRecord[];
  discovered_models: Array<{
    vendor_id: string;
    credential_version: number;
    upstream_model: string;
    canonical_model_id: string;
    display_name: string;
    stage: string;
    pricing_status: string;
    error_code?: string | null;
    pricing_checked_at?: string | null;
    pricing_next_check_at?: string | null;
    pricing_attempt_count?: number;
    existing_retail_currency?: string | null;
    existing_retail_prompt_rate?: number | null;
    existing_retail_completion_rate?: number | null;
  }>;
  keys?: ProviderKeyAccount[];
  enabled_keys: ProviderKeyAccount[];
  platform_currency: string;
  monthly_minimum_reconciliations?: ProviderMonthlyMinimumReconciliation[];
};

export type ProviderCurrentActiveAgreement = {
  id: string;
  version: number;
  account_scope_key: string;
  scope_key: string;
  basis_kind: string;
  currency: string;
  discount_bps: number | null;
  zhe_label_zh?: string | null;
  payable_percent?: string | null;
  example_payable?: string | null;
  fixed_prompt_rate_nanos?: string | null;
  fixed_completion_rate_nanos?: string | null;
  fixed_cached_prompt_rate_nanos?: string | null;
  fixed_prompt_per_million?: string | null;
  fixed_completion_per_million?: string | null;
  pricing_mode: string;
  effective_from: string;
  effective_until: string | null;
  source_timezone: string;
  clause_text: string;
  monthly_minimum_spend_nanos?: string | null;
  monthly_minimum_currency?: string | null;
  monthly_minimum_basis?: string | null;
  unresolved_qualifiers?: unknown;
  model_scope?: Record<string, unknown>;
  created_at?: string;
};

export type ProviderProcurementTermsPreviewResponse = {
  data: {
    ready_to_authorize: boolean;
    can_save_draft?: boolean;
    unknown_cost_acknowledged?: boolean;
    reference_status: string;
    preview_digest?: string;
    target_key?: ProviderKeyAccount | null;
    prior_active_term_version?: number | null;
    current_active_agreement?: ProviderCurrentActiveAgreement | null;
    account_scope_key: string;
    account_verified: boolean;
    scope_key: string;
    model_scope: Record<string, unknown>;
    basis_kind: string | null;
    currency: string;
    discount_bps: number | null;
    payable_bps_preview?: number | null;
    fixed_prompt_rate_nanos: string | null;
    fixed_completion_rate_nanos: string | null;
    fixed_prompt_per_million: string | null;
    fixed_completion_per_million: string | null;
    monthly_minimum_spend_nanos?: string | null;
    monthly_minimum_currency?: string | null;
    monthly_minimum_basis?: string | null;
    unresolved_qualifiers?: string[];
    pricing_mode: string;
    source_timezone: string;
    effective_from?: string | null;
    effective_local_date?: string | null;
    effective_from_is_future?: boolean;
    effective_until?: string | null;
    effective_until_inclusive_local_date?: string | null;
    readback?: ProviderProcurementReadback | null;
    missing_facts: Array<{
      field: string;
      code: string;
      message: string;
      message_en?: string;
      message_zh?: string;
    }>;
    covered_models: Array<{
      canonical_model_id: string;
      upstream_model: string;
      display_name: string;
      currency: string;
      procurement_prompt_per_million: string | null;
      procurement_completion_per_million: string | null;
      discount_bps: number | null;
      existing_retail_preserved: boolean;
      existing_retail_currency?: string | null;
      existing_retail_prompt_per_million?: string | null;
      existing_retail_completion_per_million?: string | null;
    }>;
    selling_authorization_proposal?: SellingAuthorizationProposal | null;
  };
};

export type ProviderProcurementTermsInput = {
  clause_text: string;
  vendor_id?: string;
  currency?: string;
  effective_from?: string;
  effective_until?: string;
  source_timezone?: string;
  expected_preview_digest?: string;
  expected_credential_version?: number;
  expected_prior_term_version?: number;
  selling_authorization?: SellingAuthorizationInput;
  save_as_draft?: boolean;
};

export function listProviderProcurementTerms(
  token: string,
  providerId: string,
  signal?: AbortSignal,
): Promise<ProviderProcurementTermsListResponse> {
  return request<ProviderProcurementTermsListResponse>(
    token,
    `/api/v1/admin/providers/${encodeURIComponent(providerId)}/terms`,
    'GET',
    undefined,
    signal,
  );
}

export function previewProviderProcurementTerms(
  token: string,
  providerId: string,
  input: ProviderProcurementTermsInput,
  signal?: AbortSignal,
): Promise<ProviderProcurementTermsPreviewResponse> {
  return request<ProviderProcurementTermsPreviewResponse>(
    token,
    `/api/v1/admin/providers/${encodeURIComponent(providerId)}/terms/preview`,
    'POST',
    input,
    signal,
  );
}

export function authorizeProviderProcurementTerms(
  token: string,
  providerId: string,
  input: ProviderProcurementTermsInput,
  options?: { idempotencyKey?: string; signal?: AbortSignal },
): Promise<{
  data: ProviderProcurementTermsRecord;
  draft_saved?: boolean;
  selling_policy?: CommercialSellingPolicyRecord | null;
  reconcile_queued: boolean;
}> {
  return request(
    token,
    `/api/v1/admin/providers/${encodeURIComponent(providerId)}/terms`,
    'POST',
    input,
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export type CommercialSellingPolicyRecord = {
  id: string;
  scope_type: 'platform_standard' | 'workspace';
  organization_id: string | null;
  organization_name: string | null;
  project_id: string | null;
  project_name: string | null;
  project_slug: string | null;
  provider_id: string | null;
  provider_name: string | null;
  provider_slug: string | null;
  account_scope_key: string | null;
  model_scope_key: string;
  model_scope: Record<string, unknown>;
  rule_kind:
    | 'workspace_waiver'
    | 'pass_through_verified_upstream'
    | 'verified_publisher_list'
    | 'fixed_rate';
  currency: string;
  fixed_prompt_rate: number | null;
  fixed_completion_rate: number | null;
  allow_overwrite_existing: boolean;
  status: string;
  version: number;
  effective_from: string;
  effective_until: string | null;
  statement_summary: string;
  authorized_by_actor: string;
  authorized_at: string;
  effective_state?: 'ready' | 'verifying' | 'active' | string;
  covered_models?: string[];
  callable_models?: string[];
};

export type CommercialSellingPolicyProposal = {
  kind: 'workspace_waiver' | 'standard_text_selling';
  scope_type: 'workspace' | 'platform_standard';
  rule_kind:
    | 'workspace_waiver'
    | 'pass_through_verified_upstream'
    | 'verified_publisher_list'
    | 'fixed_rate';
  currency: string;
  existing_prices_unchanged: boolean;
  models: Array<{
    provider_id: string;
    provider_name: string;
    provider_slug: string;
    canonical_model_id: string;
    display_name: string;
    currency: string;
    offer_prompt_per_million: string;
    offer_completion_per_million: string;
    is_standard_text: boolean;
  }>;
};

export function listCommercialSellingPolicies(
  token: string,
  signal?: AbortSignal,
): Promise<{
  data: CommercialSellingPolicyRecord[];
  proposals: CommercialSellingPolicyProposal[];
  workspaces: WorkspaceSellingTarget[];
  platform_currency: string;
}> {
  return request(token, '/api/v1/admin/pricing/policies', 'GET', undefined, signal);
}

export function createCommercialSellingPolicy(
  token: string,
  input: {
    scope_type: 'workspace' | 'platform_standard';
    workspace_id?: string;
    organization_id?: string;
    provider_id?: string;
    scope_kind?: 'standard_text' | 'models' | 'all_discovered_account';
    models?: string[];
    rule_kind:
      | 'workspace_waiver'
      | 'pass_through_verified_upstream'
      | 'verified_publisher_list'
      | 'fixed_rate';
    currency?: string;
    prompt_rate_per_million?: string;
    completion_rate_per_million?: string;
    statement_summary?: string;
  },
  options?: { idempotencyKey?: string; signal?: AbortSignal },
): Promise<{ data: CommercialSellingPolicyRecord; reconcile_queued: boolean }> {
  return request(
    token,
    '/api/v1/admin/pricing/policies',
    'POST',
    input,
    options?.signal,
    options?.idempotencyKey ? { 'Idempotency-Key': options.idempotencyKey } : undefined,
  );
}

export function revokeCommercialSellingPolicy(
  token: string,
  policyId: string,
  signal?: AbortSignal,
): Promise<{ data: { id: string; status: string } }> {
  return request(
    token,
    `/api/v1/admin/pricing/policies/${encodeURIComponent(policyId)}`,
    'DELETE',
    undefined,
    signal,
  );
}
