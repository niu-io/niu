export type OperatorAccessRole = 'owner' | 'admin' | 'viewer';
/** Exact customer-safe quantities grouped by original unit definition and provenance. */
export type CustomerUnitBalance = {
  billing_mode: 'currency' | 'credits';
  atoms_per_unit: '1000000000';
  balances: Array<{
    definition_revision: string; name: string; display_precision: number;
    provenance: 'purchased' | 'promotional' | 'simulated';
    issued_atoms: string; held_atoms: string; charged_atoms: string;
    restored_atoms: string; expired_atoms: string; available_atoms: string;
  }>;
};
/** Token rates are Credits atoms per million tokens; fixed fees are atoms. */
export type CustomerUnitTextPrice = {
  prompt_rate: string; completion_rate: string;
  cached_prompt_rate?: string | null; cache_write_prompt_rate?: string | null;
  reasoning_completion_rate?: string | null;
  request_fee_atoms: string; minimum_charge_atoms: string;
  context_tiers: ContextPriceTier[];
};
export type CustomerUnitTextTariff = {
  revision: string; definition_revision: string; model_alias: string; price: CustomerUnitTextPrice;
};
export type CustomerUnitTextTariffInput = Omit<CustomerUnitTextTariff, 'revision'> & {
  expected_revision: string; idempotency_key: string;
};
export type CustomerUnitMediaPrice = {
  dimensions: { model: string; channel: string; resolution: string; reference_video: boolean };
  meter: 'video_tokens';
  amount_atoms: string;
  per_quantity: ExactMediaQuantity;
  minimum_quantity: ExactMediaQuantity;
  rounding: 'Down' | 'Up' | 'HalfEven';
};
export type CustomerUnitMediaTariff = {
  revision: string;
  definition_revision: string;
  model_alias: string;
  channel: string;
  resolution: string;
  reference_video: boolean;
  meter: 'video_tokens';
  price: CustomerUnitMediaPrice;
};
export type CustomerUnitMediaTariffInput = {
  model_alias: string;
  definition_revision: string;
  expected_revision: string;
  idempotency_key: string;
  price: CustomerUnitMediaPrice;
};
/** Versioned consumption unit; publication does not activate Credits billing. */
export type CustomerUnitDefinition = {
  revision: string; name: string; display_precision: number; atoms_per_unit: '1000000000';
};
export type CustomerUnitPurchaseRule = {
  revision: string; definition_revision: string; payment_currency: string;
  numerator: string; denominator: string;
};
export type CustomerUnitConfiguration = {
  revision: string; billing_mode: 'currency' | 'credits';
  definition: CustomerUnitDefinition | null; purchase_rules: CustomerUnitPurchaseRule[];
};
/** Advisory snapshot only. It neither activates a mode nor authorizes a switch. */
export type CustomerUnitModePreview = {
  revision: string; billing_mode: 'currency' | 'credits'; target_mode: 'currency' | 'credits';
  change_required: boolean; blockers_empty: boolean; observed_at: string;
  blockers: Array<{
    category: string; record_count: string; organization_count: string; accounts_truncated: boolean;
    accounts: Array<{organization_id: string; name: string; record_count: string}>;
  }>;
  preserved_configuration: {
    monetary_workspace_limits: string; monetary_key_limits: string;
    monetary_text_tariffs: string; monetary_retail_prices: string;
    monetary_media_rate_history: string; credits_text_tariffs: string;
  };
};
export type CustomerUnitModePreviewInput = {
  target_mode: 'currency' | 'credits'; expected_revision: string; idempotency_key: string;
};
export type CustomerUnitSavedModePreview = {
  id: string; expected_revision: string; source_mode: 'currency' | 'credits';
  target_mode: 'currency' | 'credits'; snapshot: CustomerUnitModePreview;
  created_at: string; expires_at: string;
};
export type CustomerUnitModePublication = {
  revision: string; previous_mode: 'currency' | 'credits'; billing_mode: 'currency' | 'credits';
  preview_id: string; created_at: string;
};
export type CustomerUnitDefinitionInput = {
  name: string; display_precision: number; expected_revision: string; idempotency_key: string;
};
export type CustomerUnitPurchaseRuleInput = Omit<CustomerUnitPurchaseRule, 'revision'> & {
  expected_revision: string; idempotency_key: string;
};
/** A pinned preview, not a payment, spendable balance or enabled billing mode. */
export type CustomerUnitQuote = {
  id: string; rule_revision: string; definition_revision: string;
  payment_currency: string; payment_nanos: string; credit_atoms: string;
  name: string; display_precision: number; atoms_per_unit: '1000000000';
  numerator: string; denominator: string; created_at: string; expires_at: string;
};
export type CustomerUnitQuoteInput = {
  rule_revision: string; payment_nanos: string; idempotency_key: string;
};
export type CustomerUnitGrantInput = {
  definition_revision: string; credit_atoms: string; provenance: 'promotional' | 'simulated';
  reason: string; expires_at_ms?: string | null; idempotency_key: string;
};
export type CustomerUnitRefundInput = {
  credit_atoms: string; reason: string; idempotency_key: string;
};
/** Immutable original-range restoration, not an external payment refund. */
export type CustomerUnitRefund = {
  id: string; credit_atoms: string; reason: string; atoms_per_unit: '1000000000'; created_at: string;
  sources: Array<{
    credit_atoms: string; definition_revision: string; name: string; display_precision: number;
    provenance: 'purchased' | 'promotional' | 'simulated'; expires_at_ms: string | null;
  }>;
};
export type CustomerUnitPurchaseReversalRange = {
  first_atom: string;
  end_atom: string;
  credit_atoms: string;
  payment_nanos: string;
  backing_nanos: string;
};
export type ExternalRefundStatus =
  | 'simulated_credits_withdrawn'
  | 'awaiting_external_refund'
  | 'receipt_submitted_pending_verification'
  | 'confirmed_external_refund'
  | 'external_refund_failed'
  | 'external_refund_failed_unfrozen';
export type CustomerUnitPurchaseReversal = {
  id: string;
  order_id: string;
  lot_id: string;
  definition_revision: string;
  name: string;
  display_precision: number;
  atoms_per_unit: '1000000000';
  provenance: 'purchased' | 'simulated';
  cash_backed?: boolean;
  payment_currency: string;
  processor_minor_unit_nanos: '10000000';
  credit_atoms: string;
  refund_payment_nanos: string;
  refund_backing_nanos: string;
  reason: string;
  created_at: string;
  external_refund_status?: ExternalRefundStatus;
  external_refund_executed?: boolean;
  external_refund_terminal?: boolean;
  external_refund_unfrozen?: boolean;
  external_refund_revision?: string;
  external_refund_channel?: string | null;
  external_refund_reference?: string | null;
  external_refund_note?: string | null;
  external_refund_failure_reason?: string | null;
  external_refund_proof_id?: string | null;
  external_refund_updated_at?: string;
  ranges: CustomerUnitPurchaseReversalRange[];
};
export type CustomerUnitPurchaseRefundReceiptInput = {
  external_channel?: string | null;
  external_reference: string;
  note?: string | null;
  expected_revision: string;
  idempotency_key: string;
};
export type UnfreezeFailedPurchaseRefundInput = {
  reason: string;
  expected_revision: string;
  idempotency_key: string;
};
export type CustomerUnitPurchaseReversalPreview = {
  order_id: string;
  lot_id: string;
  definition_revision: string;
  name: string;
  display_precision: number;
  atoms_per_unit: '1000000000';
  provenance: 'purchased' | 'simulated';
  cash_backed?: boolean;
  external_transfer_supported?: boolean;
  payment_notification_verified?: boolean;
  payment_notification_proof_count?: number;
  payment_currency: string;
  processor_minor_unit_nanos: '10000000';
  payment_nanos: string;
  backing_nanos: string;
  issued_atoms: string;
  held_atoms: string;
  charged_atoms: string;
  restored_atoms: string;
  reversed_atoms: string;
  available_atoms: string;
  available_payment_nanos: string;
  available_backing_nanos: string;
  requested_atoms: string;
  reversible_atoms: string;
  refund_payment_nanos: string;
  refund_backing_nanos: string;
  residual_credit_atoms: string;
  residual_payment_nanos: string;
  residual_backing_nanos: string;
  ranges: CustomerUnitPurchaseReversalRange[];
  reversals: CustomerUnitPurchaseReversal[];
};
/** Original issuance; not a current remaining balance or a payment receipt. */
export type CustomerUnitGrant = {
  id: string; definition_revision: string; credit_atoms: string;
  provenance: 'promotional' | 'simulated'; reason: string; expires_at_ms: string | null;
  name: string; display_precision: number; atoms_per_unit: '1000000000'; created_at: string;
};
export type CustomerUnitSpendingLimit = {
  unit: {
    definition_revision: string; name: string; display_precision: number; atoms_per_unit: '1000000000';
  } | null;
  limit_atoms: string | null;
  revision: string | null;
  definition_revision: string | null;
  committed_atoms: string;
  remaining_atoms: string | null;
  monetary_limit_preserved: boolean;
  credits_admission_blocked_by_monetary_limit: boolean;
};
export type CustomerUnitSpendingLimitInput = {
  limit_atoms: string | null;
  expected_revision: string;
  idempotency_key: string;
};
export type CustomerUnitSpendingLimitRevision = {
  revision: string;
  expected_revision: string;
  definition_revision: string;
  limit_atoms: string | null;
  recorded_at: string;
  actor_kind: 'installation' | 'member';
  actor_name: string;
};
export type ProviderServiceDescriptor = {
  id: 'openrouter' | 'fastrouter' | 'babelark' | 'qiniu' | 'deepseek' | 'google' | 'typesafe' | 'openai' | 'anthropic' | 'qwen' | 'qwen-intl' | 'glm' | 'volcengine' | 'minimax' | 'minimax-cn'; name: string; protocol: 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark'; api_base: string; website: string;
  price_support: 'model_catalog' | 'native_ratios' | 'requires_qualification' | 'official_catalog_unqualified' | 'official_markdown' | 'official_page_json';
  price_source: string;
  adapter_version: string; capabilities: string[]; price_currency: string | null;
};
export type ReferenceRate = { tier: string; meter: string; unit: string; amount: string; condition: string; paragraph: number };
export type PriceSourceKind = 'api' | 'doc';
export type ProviderPriceSource = {
  native_documents: string[];
  suggested: {kind:PriceSourceKind;url:string} | null;
  configured: boolean;
  data: null | {
    kind:PriceSourceKind; issue:string|null; url: string; revision: number; daily: boolean; bps: number; checked: string | null;
    status: 'idle' | 'queued' | 'running' | 'failed' | 'partial' | 'ready';
    failures: string[];
    adjustments: Record<string,{currency?:'USD'|'CNY'; bps:number | null; fixed: Omit<ReferenceRate,'paragraph'>[]}>;
    quotes: Record<string, {
      source: string; digest: string; extractor: string; paragraphs: string[];
      currency?:'USD'|'CNY'; incomplete?:boolean; omitted?:number;
      attempts: {model:string; ms:number; cost:number|null; tokens:number|null}[];
      quote: {model:string; rates:ReferenceRate[]; images:{resolution:string; tokens:number; paragraph:number}[]};
    }>;
  };
};
export type ProviderPriceChange =
  | {kind?:PriceSourceKind; url:string; revision:number; daily:boolean; sync:boolean; bps:number}
  | {model:string; revision:number; digest:string; bps:number|null; amounts:(string|null)[]};

export type ProviderPriceEvidence = {
  normalization_version: number; source_digest: string | null; source_version: string | null; conditions: Array<{id:string;description:string}>;
  observed_at_ms: number | null;
  status: 'available' | 'partial' | 'unavailable'; source: string;
  basis: 'advertised' | 'official_list' | 'native_ratios_not_money'; reason: string | null;
  prices: Array<{model: string; source_rules: unknown | null; rates: Array<{meter: string; amount: string; currency: string; per_units: number; unit: string; condition: string | null}>; unsupported_dimensions: string[]}>;
  group_multipliers: Record<string,string>;
  native_ratios: Array<{model: string; eligible_groups: string[]; input_ratio: string | null; output_ratio: string | null; cached_input_ratio: string | null; request_price: string | null; quota_type: number | null; tiered_ratios: unknown | null}>;
  discounts: Array<{model: string | null; kind: string; description: string; source_rules: unknown | null}>;
  ambiguities: Array<{kind: string; detail: string}>;
  recovery: string | null;
};
export type ProviderPriceVersion = { revision: string; adapter: string; integration_revision: number; evidence: ProviderPriceEvidence; captured_at_ms: number };
export type ProviderCostEstimate = { basis:'advertised_quote_estimate'; status:'available'|'partial'|'unavailable'; totals:Array<{currency:string;amount:string}>; unknown_meters:string[]; unsupported_price_dimensions:string[]; complete_for_supplied_meters:boolean; is_actual_provider_charge:false };
export type ProviderIntegrationType = 'openrouter' | 'newapi' | 'litellm' | 'custom' | 'fastrouter' | 'babelark' | 'qiniu' | 'deepseek' | 'google' | 'typesafe' | 'openai' | 'anthropic' | 'qwen' | 'qwen-intl' | 'glm' | 'volcengine' | 'minimax' | 'minimax-cn';
/** Configuration identity only; does not establish upstream capability or pricing. */
export type ProviderIntegration = {
  integration_type: ProviderIntegrationType | null;
  effective_type: ProviderIntegrationType;
  source: 'connection' | 'provider' | 'unspecified';
  revision: number;
};
import { notifyResponse } from './response-metadata.js';
import { iterateCursorItems } from './pagination.js';
export type MemberPasswordConfiguration =
  | { configured: false; email: null; revision: null }
  | { configured: true; email: string; revision: number };
export type MemberPasswordInput = { email: string; password: string; expected_revision?: number | null };
export type PlatformCustomerOnboardingInput = {
  name?: string;
  account_kind?: 'personal' | 'organization';
  create_default_workspace?: boolean;
  owner?: { name?: string | null; email: string; password?: string | null } | null;
  trial_credit_nanos?: string | null;
};
export type OnboardedPlatformCustomer = {
  id: string;
  slug: string;
  name: string;
  account_kind: 'personal' | 'organization' | string;
  currency: string;
  workspace_id: string | null;
  workspace_name: string | null;
  workspace_slug: string | null;
  owner_id: string | null;
  owner_name: string | null;
  owner_email: string | null;
  trial_credit_nanos: string | null;
  password_setup_path?: string | null;
  password_setup_expires_at_unix?: number | null;
  password_setup_email_sent?: boolean;
};
export type PlatformCustomerStatusResult = {
  organization_id: string;
  slug: string;
  name: string;
  active: boolean;
  deactivated_at: string | null;
  deactivated_reason: string | null;
  in_flight_reservations: number;
  unsettled_attempts: number;
};
export type OperatorRoleUpdate = { role: OperatorAccessRole; expected_role: OperatorAccessRole };
export type OperatorAccessView = {
  id: string; name: string; role: OperatorAccessRole;
  organization_id: string | null; project_id: string | null; revoked: boolean;
};

export type MemberInvitationStatus = 'pending' | 'expired' | 'canceled' | 'accepted';
export type MemberInvitationDeliveryState = 'not_configured' | 'sent' | 'failed';
/** Owner-visible invitation metadata. The one-time secret is not part of this view. */
export type MemberInvitation = {
  id: string;
  organization_id: string;
  organization_name: string;
  organization_slug: string;
  project_id: string | null;
  project_name: string | null;
  project_slug: string | null;
  role: OperatorAccessRole;
  recipient_email: string;
  recipient_name: string | null;
  status: MemberInvitationStatus;
  /** Transactional email delivery state for this invitation (`sent`, `failed`, or `not_configured`). */
  delivery: MemberInvitationDeliveryState;
  created_at: string;
  expires_at: string;
  accepted_at: string | null;
  revoked_at: string | null;
  invited_by: string | null;
};
export type MemberInvitationInput = {
  email: string;
  name?: string | null;
  role: OperatorAccessRole;
  project_id?: string | null;
  expires_in_seconds?: number;
};
/** The redemption secret is returned once at creation and can never be read again. */
export type CreatedMemberInvitation = {
  invitation: MemberInvitation;
  token: string;
  accept_path: string;
  delivery: { state: MemberInvitationDeliveryState; email_sent: boolean };
};
export type MemberInvitationPreview = MemberInvitation & {
  caller_email: string | null;
  email_matches: boolean;
  already_accepted_by_caller: boolean;
};
export type AcceptedMemberInvitation = {
  data: unknown;
  invitation: MemberInvitation;
  replayed: boolean;
};

import { createGenerationTaskDiagnosticsClient } from './generation-task-diagnostics.js';
export type { GenerationTaskDiagnostics } from './generation-task-diagnostics.js';
export type { GenerationsVideoIntentReference } from './generations-sessions.js';
import { createGenerationsSessionsClient } from './generations-sessions.js';
import { createGenerationsInventoryClient, type GenerationInventoryQuery, type GenerationArtifactKind } from './generations-inventory.js';
export type { VideoGenerationsSessionSummary, VideoGenerationsSession, VideoGenerationsSessionPage, ChatGenerationsInstruction, ChatGenerationsTaskReference, ChatGenerationsBranch, ChatGenerationsTurn, ChatGenerationsSessionSummary, ChatGenerationsSession, ChatGenerationsSessionPage, GenerationsInstruction, GenerationsTaskReference, GenerationsTurn, GenerationsSessionSummary, GenerationsSession, GenerationsSessionPage, GenerationsSessionPageOptions } from './generations-sessions.js';
export type { GenerationTaskState, GenerationArtifactAvailability, GenerationArtifactKind, GenerationTask, GenerationExecutionContext, GenerationArtifact, GenerationInventoryPage, GenerationInventoryQuery } from './generations-inventory.js';
import { platformAuditQuery, type PlatformAuditQuery, type PlatformAuditPage } from './platform-audit.js';
export type { PlatformAuditCategory, PlatformAuditSource, PlatformAuditEvent, PlatformAuditPage, PlatformAuditQuery } from './platform-audit.js';
import { assetBinaryRequest, type WorkspaceAsset, type WorkspaceAssetPage, type WorkspaceAssetPageOptions } from './workspace-assets.js';
import { nativeCapabilityQuery } from './provider-capabilities.js';
export type { NativeProviderCapabilities, NativeProviderModule } from './provider-capabilities.js';
import type { MediaAssetOperation, MediaAssetPage } from './media-assets.js';
import { createDashboardMediaClient } from './dashboard-media.js';
import { createGenerationArtifactCaptureClient, type GenerationArtifactCaptureInput } from './generation-artifact-capture.js';
export type { GenerationArtifactCapture, GenerationArtifactCaptureInput, GenerationArtifactCaptureFailureCode, GenerationArtifactCaptureClient, GenerationArtifactCaptureSender } from './generation-artifact-capture.js';
import { createGenerationTaskActionsClient } from './generation-task-actions.js';
export type { DashboardMediaClient, DashboardMediaSender } from './dashboard-media.js';
export type { GenerationTaskActionsClient, GenerationTaskActionSender, GenerationTaskActionBinarySender } from './generation-task-actions.js';
import { videoObservationQuery, type VideoQueryObservationPage, type VideoQueryObservationQuery } from './video-query-observations.js';
/** Last committed worker page, not settlement or backlog status. */
export interface FinancialRecoveryDiagnostics {
  observed_at: string;
  data: Array<{
    stage: 'balance_release' | 'customer_charge' | 'customer_media_charge' | 'media_completion' | 'supplier_earning' | 'upstream_cost';
    last_step_at: string | null;
    last_candidate_count: number | null;
    last_failure_count: number | null;
    has_cursor: boolean;
  }>;
}

/** Explicit saved-operation scope; no active key or default account is inferred. */
export type MediaOperationHistoryContext = { keyId: string; model: string; contextGroupId?: string };
export type MediaOperationHistoryQuery = { limit?: number; after?: string };

/** Authorized identity for a canonical route; never display the routing reference as a name. */
export type WorkspaceRoute = { id: string; organization_id: string; name: string; slug: string; slug_aliases: string[]; /** @deprecated Use slug. */ route_slug: string };
export type Workspace = WorkspaceRoute & {
  organization_name: string; is_default: boolean; created_at_ms: number;
  active_key_count: number; requests_30d: number;
  requests_by_day: Array<{ start_ms: number; request_count: number }>;
  last_request_at_ms: number | null;
  deactivated_at?: string | null;
  deactivated_reason?: string | null;
};
/** Current authenticated member only; installation tokens have no member profile. */
export type MemberProfile = { name: string; email: string | null; avatar_data_url: string | null; revision: number };
export type MemberProfileUpdate = { name: string; avatar_data_url?: string | null; expected_revision: number };
export type MemberPreferences = { color_mode: 'system' | 'light' | 'dark' };

export interface WorkspaceStatusResult {
  organization_id: string;
  project_id: string;
  slug: string;
  name: string;
  active: boolean;
  deactivated_at: string | null;
  deactivated_reason: string | null;
  in_flight_reservations: number;
  unsettled_attempts: number;
}

export type WorkspaceInput = { name: string; slug?: string; spending_limit?: { currency: string; limit_nanos: string }; organization_id?: string | null };
export type WorkspaceCreateOptions = RequestOptions & { idempotencyKey?: string };
export type CustomerAccountKind = 'personal' | 'organization';
export type CompanyMetadata = { id: string; slug?: string; name: string; account_kind?: CustomerAccountKind };
export type CompanyPage = { data: CompanyMetadata[]; next_cursor: string | null };
export type CompanyPageOptions = { after?: string; limit?: number };
export type CompanyCreationInput = {
  name: string;
  slug?: string;
  currency?: string;
  account_kind?: CustomerAccountKind;
  attach_creator?: boolean;
};
export type CreatedCompany = {
  id: string;
  slug?: string;
  name: string;
  currency: string;
  account_kind?: CustomerAccountKind;
};
export type CompanyCreateOptions = RequestOptions & { idempotencyKey?: string };


export type ProviderModelAccessMode = 'all' | 'allowlist' | 'blocklist';

/** Platform-only credential configuration metadata. Secret values are never returned. */
export type ProviderBusiness = {
  slug: string;
  logo_url?: string;
  model_access_mode?: ProviderModelAccessMode;
  default_discount_bps?: number;
  offers?: number;
  ready_offers?: number;
  isolated_offers?: number;
  id: string; name: string; api_keys: number; models: number; members: number;
  /** Connections holding a stored non-empty credential (enabled or disabled). */
  configured_api_keys?: number;
  /** Enabled saved configurations and mappings; not upstream verification. */
  enabled_api_keys?: number; enabled_model_routes?: number;
  internal_api_keys?: number; internal_model_routes?: number;
};
export type SupplierBusiness = ProviderBusiness;

export type ProviderBusinessCreate = {
  name: string;
  description?: string;
  website_url?: string;
  logo_url?: string;
};

export type ProviderProfile = {
  slug: string;
  id: string; name: string; description: string; website_url: string; logo_url: string;
  model_access_mode?: ProviderModelAccessMode;
  default_discount_bps?: number;
  allowlisted_models?: string[];
  blocklisted_models?: string[];
  revision: number;
};
export type SupplierProfile = ProviderProfile;
export type ProviderProfileUpdate = {
  name: string; description?: string | null; website_url?: string | null;
  logo_url?: string | null;
  model_access_mode?: ProviderModelAccessMode | null;
  default_discount_bps?: number | null;
  allowlisted_models?: string[] | null;
  blocklisted_models?: string[] | null;
  expected_revision?: number | null;
};
export type SupplierProfileUpdate = ProviderProfileUpdate;

export type VendorCredentialIdentity = {
  vendor_id: string;
  provider_id: string | null;
  short_label: string;
  key_alias: string | null;
  key_last4: string | null;
  same_last4_disambiguator: number;
  account_scope_key: string | null;
  added_at: string;
  last_rotated_at: string | null;
  paused_at: string | null;
  retired_at: string | null;
  last_verified_at: string | null;
  last_verified_revision: number | null;
  last_verification_status: string | null;
  last_verification_summary: string | null;
  active_vendor_revision: number;
};
export type VendorOnboardingJob = {
  id: string;
  vendor_id: string;
  provider_id: string | null;
  job_kind: 'connect' | 'rotate_candidate' | 'reverify' | 'refresh_pricing';
  expected_vendor_revision: number;
  candidate_revision: number | null;
  candidate_last4: string | null;
  candidate_account_scope_key: string | null;
  status: 'queued' | 'running' | 'waiting_pricing' | 'waiting_verification' | 'waiting_confirmation' | 'succeeded' | 'failed' | 'cancelled';
  phase: 'auth_check' | 'catalog_discovery' | 'pricing_evidence' | 'bounded_probe' | 'coverage_diff' | 'atomic_swap' | 'done';
  claim_generation: number;
  probe_budget_authorized: boolean;
  probe_budget_currency?: string;
  probe_budget_cap_nanos: number;
  probe_spent_nanos: number;
  probe_payer: 'platform' | 'owner_account';
  auto_publish_standard_price: boolean;
  retail_publication_consent: boolean;
  auto_publish_retail_margin_bps: number;
  retail_publication_policy: Record<string, unknown>;
  discovered_count: number;
  priced_count: number;
  verified_count: number;
  ready_count: number;
  missing_pricing_count: number;
  error_code: string | null;
  error_category: string | null;
  error_message: string | null;
  coverage_diff: Record<string, unknown>;
  attempt_count: number;
  next_retry_at: string | null;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
};
export type VendorModelReadinessRecord = {
  vendor_id: string;
  model_alias: string;
  upstream_model: string;
  vendor_revision: number;
  discovery_status: string;
  pricing_status: string;
  pricing_source_url: string | null;
  pricing_source_digest: string | null;
  pricing_observed_at: string | null;
  pricing_basis: string | null;
  pricing_details: Record<string, unknown>;
  probe_status: string;
  probe_response_model: string | null;
  probe_usage: Record<string, unknown> | null;
  probe_http_status: number | null;
  probe_verified_at: string | null;
  probe_cost_nanos: number;
  callable_ready: boolean;
  operator_disabled?: boolean;
  health_isolated?: boolean;
  health_issue?: string | null;
  route_served_by_sibling?: boolean;
  next_check_at: string | null;
  updated_at: string;
};
export type PlatformProbeExpenseRecord = {
  id: string;
  job_id: string;
  vendor_id: string;
  provider_id: string | null;
  vendor_revision: number;
  model_alias: string;
  upstream_model: string;
  payer: 'platform' | 'owner_account';
  currency: string;
  reserved_bound_nanos: number;
  actual_cost_nanos: number | null;
  prompt_tokens: number | null;
  cached_input_tokens: number | null;
  completion_tokens: number | null;
  reasoning_tokens: number | null;
  settlement_status: 'settled' | 'reconciliation_required' | 'released_not_executed';
  created_at: string;
  settled_at: string | null;
};
export type OnboardProviderCredentialInput = {
  preset_id?: string;
  provider_id?: string;
  name?: string;
  key_alias?: string;
  adapter?: 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark';
  api_base?: string;
  api_key: string;
  account_scope_key?: string;
  probe_budget_authorized?: boolean;
  probe_budget_currency?: 'USD' | 'CNY';
  probe_budget_cap_nanos?: number;
  auto_publish_standard_price?: boolean;
  retail_publication_consent?: boolean;
  auto_publish_retail_margin_bps?: number;
  idempotency_key?: string;
  /** @deprecated Omit this legacy field. A direct owner is rejected before saving the key. */
  personal_organization_id?: string;
  /** Omit or specify commercial. Shared Provider onboarding rejects legacy direct account scopes. */
  access_scope?: 'commercial' | 'personal' | 'internal';
};
export type VerifyProviderCredentialInput = {
  upstream_models?: string[];
  expected_revision: number;
  probe_budget_authorized?: boolean;
  probe_budget_currency?: 'USD' | 'CNY';
  probe_budget_cap_nanos?: number;
  auto_publish_standard_price?: boolean;
  retail_publication_consent?: boolean;
  auto_publish_retail_margin_bps?: number;
  idempotency_key?: string;
};
export type OnboardProviderCredentialResult = {
  deduplicated: boolean;
  vendor: Omit<ProviderCredential, 'supplier'>;
  identity: VendorCredentialIdentity;
  provider_id: string | null;
  provider_slug: string | null;
  provider_name: string | null;
  job: VendorOnboardingJob | null;
};
export type ProviderCredentialOnboardingState = {
  vendor: Omit<ProviderCredential, 'supplier'>;
  identity: VendorCredentialIdentity | null;
  latest_job: VendorOnboardingJob | null;
  active_rotation: VendorOnboardingJob | null;
  recent_jobs: VendorOnboardingJob[];
  models: VendorModelReadinessRecord[];
  probe_expenses: PlatformProbeExpenseRecord[];
  active_offers_count: number;
  configured_offers_count?: number;
  isolated_offers_count?: number;
};
export type RotateProviderCredentialCandidateInput = {
  api_key: string;
  expected_revision: number;
  candidate_account_scope_key?: string;
  probe_budget_authorized?: boolean;
  probe_budget_currency?: 'USD' | 'CNY';
  probe_budget_cap_nanos?: number;
  idempotency_key?: string;
};
export type ConfirmRotateProviderCredentialInput = {
  approved_lost_models?: string[];
  allow_unproven_account_deactivation?: boolean;
};
export type ProviderCredentialPauseImpact = {
  vendor_id: string;
  vendor_name: string;
  vendor_revision: number;
  enabled: boolean;
  identity: VendorCredentialIdentity | null;
  affected_models: Array<{
    alias: string;
    upstream_model: string;
    remaining_healthy_sources: number;
    active_offers: number;
    loses_all_coverage: boolean;
  }>;
  affected_model_count: number;
  models_losing_all_coverage: number;
};
export type ProviderCredential = {
  id: string; name: string; adapter: string; api_base: string;
  enabled: boolean; revision: number; has_credential: boolean;
  cooling_down?: boolean; cooldown_until?: string | null;
  owner_funded: boolean; access_scope: 'commercial' | 'personal' | 'internal'; supplier: { id: string; name: string } | null;
  identity?: VendorCredentialIdentity | null;
};
export type SupplierCredential = ProviderCredential;
/** Write-only secret input; creation does not establish upstream or commercial qualification. */
export type ProviderCredentialCreateInput = {
  name: string; adapter: 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark'; api_base: string; api_key: string;
  enabled?: boolean; create_supplier?: boolean; supplier_id?: string;
  /** @deprecated Omit this legacy field on shared Provider connections. */
  personal_organization_id?: string;
  /** @deprecated Omit this legacy field. New connections are shared. */
  access_scope?: 'personal' | 'internal';
};
export type SupplierCredentialCreateInput = ProviderCredentialCreateInput;
export type ProviderCredentialUpdateInput = {
  name: string; api_base: string; enabled: boolean; expected_revision: number;
  /** Omit for metadata updates. Only allowed when attaching a key to a credential-less connection (`has_credential=false`); active connections MUST use `rotateProviderCredential` (`POST /rotate`). */
  api_key?: string;
};
export type SupplierCredentialUpdateInput = ProviderCredentialUpdateInput;
export type ProviderModelInput = {
  alias: string; upstream_model: string; public_catalog?: boolean; enabled?: boolean;
  capabilities?: Record<string, unknown>;
  /** Omit on update to preserve pricing; null explicitly clears it. */
  pricing?: Record<string, unknown> | null;
  expected_revision?: number;
};
export type SupplierModelInput = ProviderModelInput;
export type ProviderModel = {
  alias: string; vendor_id: string; upstream_model: string; public_catalog: boolean;
  enabled: boolean; capabilities: Record<string, unknown>;
  pricing: Record<string, unknown> | null; revision: number;
};
export type SupplierModel = ProviderModel;
export type ProviderModelAvailability = ProviderModel & { public_model_id?: string | null; available: boolean; owner_funded: boolean; has_text_offer?: boolean };
export type SupplierModelAvailability = ProviderModelAvailability;
/** Catalog reachability only; this does not prove inference or billing readiness. */
export type ProviderModelCheck = {
  status: 'connected' | 'credentials_rejected' | 'account_chat_banned' | 'endpoint_unavailable' | 'private_endpoint_blocked'
    | 'invalid_endpoint' | 'redirect_blocked' | 'provider_rate_limited' | 'provider_error'
    | 'model_catalog_unavailable' | 'model_catalog_too_large' | 'invalid_model_catalog';
  model: 'listed' | 'not_listed' | 'unknown'; http_status: number | null;
  duration_ms: number; checked_at_ms: number;
};
export type SupplierModelCheck = ProviderModelCheck;
/** Platform catalog metadata. Advertised USD/token prices never configure Niu billing. */
export type ProviderCatalogMetadata = {
  readonly name_pinned?: boolean;
  name: string | null; description: string | null;
  context_length: number | null; max_completion_tokens: number | null;
  input_modalities: string[]; output_modalities: string[]; supported_parameters?: string[];
  input_price: string | null; output_price: string | null;
};
export type SupplierCatalogMetadata = ProviderCatalogMetadata;
export type ProviderCatalogModel = {
  /** Public text rates before agreements, in nanounits per million tokens. */
  openrouter_text_price?: ProviderCatalogModel['public_text_price'];
  public_text_price?: { source: string; currency: string; bands: ContextPriceTier[]; effective_until_epoch?: number | null; write_ceiling: boolean };
  id: string; name: string; context_length: number | null; catalog: ProviderCatalogMetadata;
};
export type ProviderDiscovery = {
  data: ProviderCatalogModel[];
  discovery: {
    integration: ProviderIntegration;
    inventory_scope: 'credential_filtered' | 'instance_reported';
    credential_access: 'catalog_read_succeeded';
    inference_verified: false;
    management_access: 'not_checked';
    prices: 'advertised_only';
  };
};
export type SupplierCatalogModel = ProviderCatalogModel;
export type ProviderCooldown = {
  policy_revision: 'openrouter-auth-cooldown-v1' | 'gateway-safe-cooldown-v2' | 'gateway-safe-cooldown-v3';
  failure_threshold: 3;
  window_seconds: 60;
  cooldown_seconds: 60;
  active: boolean;
  cooling_down?: boolean;
  awaiting_verification?: boolean;
  recovery_required?: boolean;
  cooldown_until: string | null;
  retry_after_until?: string | null;
  retry_after_remaining_seconds?: number | null;
  tripped_at?: string | null;
  last_failure_http_status?: number | null;
  last_failure_kind?: string | null;
  recovered_at?: string | null;
  recovery_evidence_source?: string | null;
  auto_recheck_state?: string;
  auto_recheck_blocked_reason?: string | null;
  qualifying_failures: number;
};
export type VendorCooldown = ProviderCooldown;
export type ProviderRateRecovery = {
  version: number;
  active: boolean;
  expires_at: string | null;
  currency: 'USD' | 'CNY' | null;
  cap_nanos: number;
  allocated_nanos: number;
};
export type ProviderRateRecoveryInput = {
  expected_revision: number;
  expected_version: number;
  authorize_rate_recovery: boolean;
  currency: 'USD' | 'CNY';
  cap_nanos: number;
};
export type VendorModelHealthEntry = {
  vendor_id: string;
  model_alias: string;
  status: 'healthy' | 'refused' | 'not_found' | 'region_unavailable' | 'rate_limited';
  http_status: number | null;
  consecutive_failures: number;
  last_checked_at: string;
  last_failure_at?: string | null;
  unhealthy_until: string | null;
  retry_after_seconds?: number | null;
  retry_after_until?: string | null;
  retry_after_remaining_seconds?: number | null;
  active_unhealthy: boolean;
  cooling_down?: boolean;
  awaiting_verification?: boolean;
  recovered_at?: string | null;
  recovery_evidence_source?: string | null;
  auto_recheck_state?: string;
  auto_recheck_blocked_reason?: string | null;
};
export type ProviderProbeExpense = {
  id: string;
  job_id: string;
  job_kind: string;
  job_status: string;
  vendor_revision: number;
  model_alias: string;
  upstream_model: string;
  currency: string;
  reserved_bound_nanos: string;
  actual_cost_nanos: string | null;
  settlement_status: 'reconciliation_required' | 'settled' | 'released_not_executed';
  client_request_id: string | null;
  receipt_sha256: string | null;
  created_at: string;
  settled_at: string | null;
};
export type ProviderProbeReceipt = Pick<ProviderProbeExpense, 'job_id' | 'vendor_revision' | 'model_alias' | 'upstream_model' | 'currency'> & {
  client_request_id: string;
  provider_request_id_sha256: string;
  receipt_sha256: string;
  provider_confirmed: true;
} & ({
  outcome: 'executed';
  actual_cost_nanos: string;
  usage: {
    prompt_tokens: number;
    cached_input_tokens: number;
    cache_write_tokens: number;
    completion_tokens: number;
    reasoning_tokens: number;
  };
} | {
  outcome: 'not_executed';
  actual_cost_nanos: '0';
  usage: null;
});
export type ProviderProbeReconciliation = {
  id: string;
  job_id: string;
  settlement_status: 'settled' | 'released_not_executed';
  currency: string;
  actual_cost_nanos: string;
  receipt_sha256: string;
  replayed: boolean;
};

export type ProbeVendorModelHealthInput = {
  /** Revision of the one explicitly named model. expected_revision refers to the credential. */
  expected_model_revision?: number;
  aliases?: string[];
  limit?: number;
  expected_revision?: number;
  probe_budget_authorized: boolean;
  probe_budget_currency?: 'USD' | 'CNY';
  probe_budget_cap_nanos?: number;
  idempotency_key: string;
};
export type ProbeVendorModelHealthResult = {
  job_id: string;
  replayed: boolean;
  probed: number;
  healthy: number;
  unhealthy: number;
  skipped: number;
  probe_budget_cap_nanos: number;
  probe_spent_nanos: number;
  results: Array<{
    alias: string;
    upstream_model: string;
    /** skipped_changed means this target changed before dispatch and incurred no charge. */
    status: string;
    http_status: number | null;
    duration_ms: number;
    reserved_bound_nanos?: number | null;
    actual_cost_nanos?: number | null;
    retry_after_seconds?: number | null;
    retry_after_until?: string | null;
  }>;
};
export type ProviderConnectionIncident = {
  reference: string;
  model: string;
  cause: 'account_restricted' | 'authentication_rejected' | 'repeated_upstream_failures';
  status: 'active' | 'resolved';
  first_observed_at: string;
  last_observed_at: string;
  observations: string;
  recovered_at: string | null;
  notifications: ConnectionIncidentNotifications;
};
/** Truthful per-workspace incident notification state. A 2xx receiver acknowledgement is not processing or task success. */
export type IncidentNotification = {
  state: 'not_configured' | 'authority_inactive' | 'queued' | 'sending' | 'delivered' | 'failed' | 'partial';
  event: 'opened' | 'resolved';
  subscribers: number;
  authorized: number;
  delivered: number;
  failed: number;
  cancelled: number;
  queued: number;
  sending: number;
  last_attempt_at: string | null;
};
export type WorkspaceIncidentNotifications = {
  state: 'none' | 'not_configured' | 'authority_inactive' | 'queued' | 'sending' | 'delivered' | 'failed';
  incidents: number;
  subscribers: number;
  authorized: number;
  delivered: number;
  failed: number;
  cancelled: number;
  queued: number;
  sending: number;
  not_configured: number;
  authority_inactive: number;
};
export type ConnectionIncidentNotifications = {
  state: 'delivered' | 'incomplete' | 'failed' | 'sending' | 'queued' | 'no_recipients';
  workspaces: number;
  delivered: number;
  failed: number;
  cancelled: number;
  queued: number;
  sending: number;
  not_configured: number;
  authority_inactive: number;
};
export type PlatformConnectionIncident = ProviderConnectionIncident & {
  connection_name: string;
  provider: { name: string; slug: string } | null;
};
export type ProviderRequestRateLimit = { requests_per_minute: number | null; revision: string };
export type VendorRequestRateLimit = ProviderRequestRateLimit;
export type ProviderRequestRateLimitRevision = ProviderRequestRateLimit & { recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
export type VendorRequestRateLimitRevision = ProviderRequestRateLimitRevision;
export type KeyTokenRateLimit = { snapshot_at: string; known_tokens: string; reserved_tokens: string; unbounded_requests: number; committed_tokens: string | null; tokens_per_minute: number | null; revision: string | null };
export type KeyTokenRateLimitRevision = Omit<KeyTokenRateLimit, 'snapshot_at' | 'known_tokens' | 'reserved_tokens' | 'unbounded_requests' | 'committed_tokens'> & { revision: string; recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
export type KeyTokenUsageWindow = { window_seconds: 60; window_end: string; requests: number; known_usage_requests: number; unknown_usage_requests: number; known_prompt_tokens: string; known_completion_tokens: string };
export type KeyCapacityRequest = { attempt_id: string; model_alias: string; key_name: string; created_at: string; dispatched_at: string; completed_at: string | null; execution: 'may_have_executed' | 'confirmed_completed'; reserved_tokens: string | null };
export type KeyCapacityPage = { data: KeyCapacityRequest[]; total: number; snapshot_at: string; next_after: string | null };
export type KeyConcurrencyLimit = { active_requests: number; max_concurrent_requests: number | null; revision: string | null };
export type KeyConcurrencyLimitRevision = Omit<KeyConcurrencyLimit, 'active_requests'> & { revision: string; recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
export type KeyRequestRateLimit = { requests_per_minute: number | null; revision: string | null };
export type KeyRequestRateLimitRevision = KeyRequestRateLimit & { revision: string; recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
import { NiuAPIError, type RequestOptions, type VideoModelList, type VideoResultAvailability, type VideoCreateRequest, type VideoCreateOptions, type VideoEstimate, type VideoJobHistory, type VideoJobHistoryQuery, type VideoJobState, type VideoJobBilling, type VideoTransportTimings } from './index.js';

/** Operator identity and optional HTTPS policy and support links. */
export type ServicePolicySettings = {
  company_name_en: string;
  company_name_zh: string;
  address: string;
  email: string;
  privacy_url: string;
  terms_url: string;
  support_url: string;
};

export type ServicePolicyAction = 'draft' | 'publish' | 'withdraw';
export type ServicePolicyConfiguration = {
  data: {
    revision: string;
    published_revision: string | null;
    updated_at: string | null;
    edition: string;
    settings: ServicePolicySettings;
    payload_capture: 'default' | 'opt-in' | 'disabled';
  };
};

/** Deployment display settings only; no credentials or procurement configuration. */
export type BrandingSettings = {
  display_name: string; default_appearance: 'system' | 'light' | 'dark';
  logo_data_url?: string | null; favicon_data_url?: string | null;
  light: Partial<Record<BrandingColorToken, string>>;
  dark: Partial<Record<BrandingColorToken, string>>;
};
export type BrandingColorToken = 'background' | 'foreground' | 'primary' | 'primary-foreground' | 'sidebar' | 'sidebar-foreground' | 'accent' | 'accent-foreground';
/** Platform-only metadata; the merchant secret is write-only. */
export type EPayConfiguration = {
  revision: string; enabled: boolean; merchant_id: string; has_key: boolean;
  endpoint: string; notify_url: string; return_url: string; methods: string[];
};
export type EPayConfigurationInput = {
  expected_revision: string; enabled: boolean; merchant_id: string;
  /** An empty string preserves the existing merchant key. */
  key: string; endpoint: string; notify_url: string; return_url: string;
  methods: Array<'alipay' | 'wxpay'>;
};
export type NativeProtocolKind = 'messages' | 'responses';
export type QualifyProviderModelProtocolsInput = {
  /** Credential revision. expected_revision refers to the saved model. A protocol_apply_conflict means checks ran without applying the new capabilities. Review expenses before authorizing another job. */
  expected_vendor_revision?: number;
  probe_budget_currency?: 'USD' | 'CNY';
  alias: string;
  protocols?: NativeProtocolKind[];
  apply_verified?: boolean;
  expected_revision?: number;
  probe_budget_authorized: boolean;
  probe_budget_cap_nanos?: number;
  idempotency_key: string;
};
export type NativeProtocolQualificationOutcome = {
  verified: boolean;
  streaming_verified?: boolean;
  http_status: number | null;
  has_native_structure: boolean;
  has_usage: boolean;
  settlement_status: 'settled' | 'reconciliation_required' | 'released_not_executed';
  reserved_bound_nanos: number;
  actual_cost_nanos: number | null;
  detail: string | null;
};
export type QualifyProviderModelProtocolsResult = {
  job_id: string;
  replayed: boolean;
  vendor_id: string;
  alias: string;
  upstream_model: string;
  currency: string;
  probe_payer: 'platform' | 'owner_account';
  probe_budget_cap_nanos: number;
  reserved_bound_nanos: number;
  actual_cost_nanos: number | null;
  has_uncertain_expense: boolean;
  applied: boolean;
  model_revision: number;
  results: {
    messages?: NativeProtocolQualificationOutcome;
    responses?: NativeProtocolQualificationOutcome;
  };
  capabilities: Record<string, unknown>;
};
export type PlatformBankPaymentDetails = {
  beneficiary: string;
  bank: string;
  account: string;
  currency: string;
};
export type PlatformBankPaymentDetailsState = {
  revision: string;
  details: PlatformBankPaymentDetails | null;
};
export type PlatformBankPaymentDetailsInput = {
  revision: string;
  details: PlatformBankPaymentDetails | null;
};
export type CustomerBankPaymentDetails = PlatformBankPaymentDetails & {
  memo: string;
};

export type BrandingConfiguration = { data: { revision: string; settings: BrandingSettings } };

export type ModelRoutePoolCandidate = { alias: string; priority: number; weight: number; enabled: boolean };
export type ModelRoutePoolRuleConditions = {
  protocol?: 'chat' | 'responses' | 'messages' | 'embeddings' | 'generate_content' | null;
  streaming?: boolean | null;
  tools?: boolean | null;
  structured_output?: boolean | null;
  vision?: boolean | null;
  reasoning?: boolean | null;
  min_input_tokens?: number | null;
  max_input_tokens?: number | null;
  min_output_tokens?: number | null;
  max_output_tokens?: number | null;
};
export type ModelRoutePoolRule = {
  id: string;
  name: string;
  enabled: boolean;
  conditions: ModelRoutePoolRuleConditions;
  candidates: ModelRoutePoolCandidate[];
};
export type ModelRoutePoolDefaultAction = 'candidates' | 'reject';
export type ModelRoutePoolBillingMode = 'pool_tariff' | 'candidate_tariff';
export type ModelRoutePool = {
  provider_managed?: boolean;
  alias: string;
  display_name?: string | null;
  description?: string | null;
  slug?: string;
  organization_id: string | null;
  project_id?: string | null;
  public_catalog?: boolean;
  billing_mode?: ModelRoutePoolBillingMode;
  enabled: boolean;
  revision: number;
  candidates: ModelRoutePoolCandidate[];
  rules?: ModelRoutePoolRule[];
  default_action?: ModelRoutePoolDefaultAction;
  selling_price_ready?: boolean;
  callable_status?: 'ready' | 'missing_selling_price' | 'no_active_candidates' | 'disabled';
};
export type ModelRoutePoolInput = {
  alias: string;
  display_name?: string | null;
  description?: string | null;
  slug?: string;
  organization_id: string | null;
  project_id?: string | null;
  public_catalog?: boolean;
  billing_mode?: ModelRoutePoolBillingMode;
  enabled: boolean;
  expected_revision: number;
  candidates: ModelRoutePoolCandidate[];
  rules?: ModelRoutePoolRule[];
  default_action?: ModelRoutePoolDefaultAction;
};
export type ModelRoutePoolRevision = ModelRoutePool & { recorded_at: string };
export type ModelRoutePoolPreviewInput = {
  protocol: 'chat' | 'responses' | 'messages' | 'embeddings' | 'generate_content';
  streaming?: boolean;
  tools?: boolean;
  structured_output?: boolean;
  vision?: boolean;
  reasoning?: boolean;
  estimated_input_tokens?: number | null;
  requested_output_tokens?: number | null;
};
export type ModelRoutePoolPreviewResult = {
  pool_alias: string;
  pool_slug: string;
  billing_mode: ModelRoutePoolBillingMode;
  pricing_ready?: boolean;
  blocking_reason?: string | null;
  routable?: boolean;
  matched_rule: { id: string; name: string } | null;
  used_default_action: ModelRoutePoolDefaultAction | null;
  eligible_candidates: Array<{
    alias: string;
    priority: number;
    weight: number;
    winning_tier: boolean;
    traffic_share_percent: number;
  }>;
  ineligible_candidates: Array<{
    alias: string;
    reason: 'disabled_in_pool' | 'route_unavailable' | 'capability_or_token_mismatch';
  }>;
};
export type ModelRoutePoolAuditCandidate = {
  alias: string;
  enabled: boolean;
  priority: number;
  weight: number;
  winning_tier: boolean;
  configured_share_percent: number;
  has_retail_tariff: boolean;
  retail_currency: string | null;
  retail_prompt_rate: string | null;
  retail_completion_rate: string | null;
  has_credits_tariff: boolean;
  qualified_offer_count: number;
  min_supplier_prompt_rate: string | null;
  min_supplier_completion_rate: string | null;
  margin_status: 'healthy' | 'inverted_margin' | 'unpriced_customer' | 'no_qualified_supply';
  observed_attempts: number;
  observed_share_percent: number;
  completed_attempts: number;
  failed_attempts: number;
  avg_duration_ms: number | null;
  p95_duration_ms: number | null;
  customer_charge_nanos: string;
  supplier_cost_nanos: string;
  net_margin_nanos: string;
};
export type ModelRoutePoolAudit = {
  alias: string;
  display_name: string | null;
  slug: string;
  billing_mode: ModelRoutePoolBillingMode;
  public_catalog: boolean;
  enabled: boolean;
  revision: number;
  days: number;
  from: string;
  until: string;
  pool_tariff: {
    has_retail_tariff: boolean;
    currency: string | null;
    prompt_rate: string | null;
    completion_rate: string | null;
    has_credits_tariff: boolean;
  };
  totals: {
    observed_attempts: number;
    completed_attempts: number;
    failed_attempts: number;
    customer_charge_nanos: string;
    supplier_cost_nanos: string;
    net_margin_nanos: string;
  };
  findings: Array<{
    severity: 'critical' | 'warning' | 'healthy';
    code: string;
    message: string;
  }>;
  candidates: ModelRoutePoolAuditCandidate[];
};

/** Retained drafts keep typed Niu material references; explicit submission rechecks
 * current binding and inspection. URL, inline and short-lived ingestion drafts
 * remain unsupported. Controls must match the discovered model schema. */
export type VideoIntentRequest = Omit<VideoCreateRequest, 'content' | 'model'> & {
  model: string;
  content: Array<Extract<VideoCreateRequest['content'][number], { type: 'text' | 'provider_asset' | 'workspace_asset' }>>;
};
export type VideoIntentIndexEntry = {
  reference?: string;
  id: string; revision: number; expires_at_ms: string;
  content_state: 'retained' | 'deleted' | 'expired';
};
export type VideoSubmissionIntent = VideoIntentIndexEntry & {
  /** Original actor-private routing binding. IDs are not display labels. Missing
   * on older gateways is unknown, never permission to create a replacement. */
  session_binding?: {session_id: string; turn_id: string} | null;
  original_key_id: string; key_id: string; model: string;
  funding_mode: 'owner_funded' | 'customer'; request: VideoIntentRequest | null;
  submission_state: 'saved' | 'not_dispatched' | 'dispatched'; job: VideoJobState | null;
};
export type VideoIntentIndex = { data: VideoIntentIndexEntry[]; has_more: boolean; next_before: string | null };
export type VideoIntentDeletion = { data: { id: string; revision: number; deleted: true } };

export type TenantScope = { organizationId: string; projectId: string };
/** Workspace-only scope; legacy TenantScope remains accepted for migrated methods. */
export type WorkspaceScope = { workspaceId: string };
function workspaceId(scope: TenantScope | WorkspaceScope): string {
  return uuid('workspaceId' in scope ? scope.workspaceId : scope.projectId);
}
function poolReference(alias: string): string {
  if (!/^[!-~]{1,200}$/.test(alias)) throw new TypeError('Pool alias must contain 1–200 visible ASCII characters');
  return btoa(alias).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
}
/** Customer limits share history across secret rotation; null means unlimited. */
export type KeyIpPolicy = { allowed_cidrs: string[] | null; revision: string | null };
export type KeyIpPolicyRevision = KeyIpPolicy & { revision: string; recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
/** Remaining key allowance only; company/workspace admission constraints still apply. */
export type KeySpendingAccount = WorkspaceSpendingAccount & { remaining_nanos: string | null };
export type KeySpendingLimitRevision = { currency: string; limit_nanos: string | null; revision: string; recorded_at: string; actor_kind: 'installation' | 'member'; actor_name: string };
export type WorkspaceSpendingLimit = {
  currency: string;
  limit_nanos: string | null;
  monthly_limit_nanos: string | null;
  monthly_timezone: string;
  monthly_period_start: string;
  monthly_resets_at: string;
  committed_nanos: string;
  monthly_committed_nanos: string;
  revision: string;
};
export type WorkspaceSpendingAccount = {
  currency: string;
  limit_nanos: string | null;
  monthly_limit_nanos: string | null;
  monthly_timezone: string;
  monthly_period_start: string;
  monthly_resets_at: string;
  committed_nanos: string;
  monthly_committed_nanos: string;
  revision: string | null;
};
export type WorkspaceSpendingLimitRevision = {
  currency: string;
  limit_nanos: string | null;
  monthly_limit_nanos: string | null;
  monthly_timezone: string;
  revision: string;
  recorded_at: string | null;
  source: 'configuration' | 'migration_baseline';
  actor_kind: 'unknown' | 'installation' | 'member' | 'platform_admin';
  actor_name: string | null;
};
/** Agreed Provider rates in currency nanounits per million tokens. */
export type ProviderRateInput = {
  purchase_request_fee_nanos?: string;
  context_tiers?: ContextPriceTier[];
  model_alias: string; currency: string; prompt_rate: string; completion_rate: string;
  expected_revision: string | null;
  cached_prompt_rate?: string | null;
  reasoning_completion_rate?: string | null;
  cache_write_prompt_rate?: string | null;
};
export type SupplierRateInput = ProviderRateInput;
/** Customer selling rates, independent from Provider procurement prices. */
export type ContextPriceTier = {
  minimum_input_tokens: string; prompt_rate: string; completion_rate: string;
  cached_prompt_rate?: string | null; cache_write_prompt_rate?: string | null; reasoning_completion_rate?: string | null;
};
export type CustomerTariffInput = Omit<ProviderRateInput, 'purchase_request_fee_nanos'> & { discount_baseline_revision?: string | null; minimum_charge_nanos?: string; request_fee_nanos?: string };
export type CustomerTariff = Omit<CustomerTariffInput, 'expected_revision'> & {
  revision: string;
  /** Present on effective billing/model prices; publication history can omit it. */
  pricing_source?: 'workspace' | 'platform';
  promotion_scope?: 'customer' | 'global' | null;
  price_version?: string;
  selected_at?: string;
};
export type CustomerTariffHistoryEntry = CustomerTariff & { created_at: string; is_current: boolean };
export type CustomerTariffHistory = { current_revision: string | null; data: CustomerTariffHistoryEntry[]; has_more: boolean; next_before: string | null };
/** Optional versioned output mapping inside model capabilities.video_schema. Estimates are not liability bounds. */
export type VideoOutputSchema = {
  observed_frames_per_second?: number; allow_unmapped_output?: boolean;
  specifications: Array<{ resolution: string; ratio: string; width: number; height: number }>;
  estimator: 'SeedancePixelsV1' | 'OutputSecondsV1'; estimator_revision: string;
};
export type ExactMediaQuantity = { numerator: string; denominator: string };
export type MediaBillingDimensions = { model: string; channel: string; resolution: string; reference_video: boolean };
/** Customer selling configuration; Provider purchase prices do not belong here. */
export type CustomerMediaRateCard = {
  revision: string; vendor_id: string; vendor_revision: number; model_revision: number;
  schema_revision: string; offer_revision: string;
  tariff: {
    revision: string; dimensions: MediaBillingDimensions; meter: string; currency: string;
    decimal_places: number; amount_units: number; per_quantity: ExactMediaQuantity;
    minimum_quantity: ExactMediaQuantity; rounding: 'Down' | 'Up' | 'HalfEven';
    effective_from: number; effective_until: number | null;
  };
  discounts: Array<{
    revision: string; dimensions: MediaBillingDimensions | null; offer: string | null; customer: string | null;
    effective_from: number; effective_until: number | null; priority: number;
    stacking: 'Exclusive' | 'Multiply'; multiplier: ExactMediaQuantity;
  }>;
  maximum_quantity: ExactMediaQuantity; liability_qualification_revision: string;
};
/** Confidential Provider purchase card; never submit to customer selling configuration. */
export type ProviderMediaRateCard = Omit<CustomerMediaRateCard, 'vendor_id' | 'maximum_quantity' | 'liability_qualification_revision'>;
export type SupplierMediaRateCard = ProviderMediaRateCard;
export type ProviderMediaRateRecord = {
  card: Omit<ProviderMediaRateCard, 'vendor_revision' | 'model_revision' | 'tariff' | 'discounts'> & {
    vendor_revision: string; model_revision: string;
    tariff: Omit<ProviderMediaRateCard['tariff'], 'amount_units' | 'effective_from' | 'effective_until'> & {
      amount_units: string; effective_from: string; effective_until: string | null;
    };
    discounts: Array<Omit<ProviderMediaRateCard['discounts'][number], 'effective_from' | 'effective_until'> & {
      effective_from: string; effective_until: string | null;
    }>;
  };
  retirement_effective_until: string | null; created_at: string | null;
};
export type SupplierMediaRateRecord = ProviderMediaRateRecord;
/** Platform-administrator selling history, with exact amounts and timestamps. */
export type CustomerMediaRateRecord = Omit<ProviderMediaRateRecord, 'card'> & {
  card: ProviderMediaRateRecord['card'] & Pick<CustomerMediaRateCard, 'vendor_id' | 'maximum_quantity' | 'liability_qualification_revision'>;
};
/** Platform-administrator current qualified offer bindings for media pricing configuration. */
export type ProviderMediaRateModel = {
  model_alias: string; api_key_name: string; offer_revision: string;
  vendor_revision: string; model_revision: string; schema_revision: string;
  channel: string; resolutions: string[]; reference_video: boolean;
  /** Billing unit derived from the model's validated output estimator; null when unavailable. */
  meter: string | null;
};
export type SupplierMediaRateModel = ProviderMediaRateModel;
/** Platform-administrator choices; vendor_id binds configuration and is never a display label. */
export type CustomerMediaRateModel = ProviderMediaRateModel & { vendor_id: string };
export type CustomerInvoiceInput = { from_ms: number; to_ms: number; currency: string; idempotency_key: string };
export type CustomerInvoiceLine = {
  discount_baseline_revision?: string | null;
  model_alias: string; revision: string; currency: string; requests: string;
  prompt_tokens: string; completion_tokens: string; prompt_rate: string; completion_rate: string; amount_nanos: string;
  cached_prompt_tokens?: string | null; cached_prompt_rate?: string | null;
  reasoning_completion_tokens?: string | null; reasoning_completion_rate?: string | null;
  cache_write_prompt_tokens?: string | null; cache_write_prompt_rate?: string | null;
  context_minimum_input_tokens?: string | null;
  minimum_charge_nanos?: string; request_fee_nanos?: string;
};
/** Customer media receipts, separate from text-token line groups. */
export type CustomerInvoiceMediaLine = {
  model_alias: string; currency: string; amount_nanos: string;
  tariff_revision: string; meter: string;
  measured_quantity: { numerator: string; denominator: string };
  billable_quantity: { numerator: string; denominator: string };
  discount_revisions: string[]; bound_exceeded: boolean;
};
/** Open holds are not charges and are not evidence that inference can be retried. */
export type CustomerBalanceReservation = {
  attempt_id: string; workspace_id: string; workspace_name: string;
  api_key_id: string | null; api_key_name: string | null; model: string;
  currency: string; reserved_nanos: string; outstanding_nanos: string;
  execution: string; usage_confidence: string; created_at: string; observed_at: string;
  status: 'preparing' | 'in_progress' | 'execution_unknown' | 'usage_unknown' | 'settlement_pending';
  /** Pinned customer tariff requirements. Null means unavailable; empty does not mean settled. */
  missing_usage_categories: ('cached_input_tokens' | 'cache_write_input_tokens' | 'reasoning_output_tokens')[] | null;
};
export type RequestUsageReconciliation = { status: 'recorded'; source_version: 'openrouter-native-generation-v1' | 'openrouter-native-generation-v2'; original_execution: 'confirmed_completed' | 'may_have_executed'; upstream_finish_reason: 'stop' | 'length' | 'tool_calls' | null; upstream_cancelled: false | null; recorded_at: string; prompt_tokens: string; completion_tokens: string; cached_input_tokens: string | null; reasoning_output_tokens: string | null; cache_write_input_tokens: null };
export type CustomerBalanceReservationQuery = { before?: string; currency?: string; limit?: number };

export type CustomerChargeReconciliation = {
  currency: string; observed_at: string; charge_records: string;
  /** Completed prepaid-bound attempts awaiting a charge record; not proof of missing money. */
  completed_unaccrued_attempts: string;
  expected_charge_nanos: string; posted_charge_nanos: string;
  missing_charge_entries: string; mismatched_charge_entries: string;
  unexpected_charge_entries: string; duplicate_charge_sources: string;
  settled_open_reservations: string;
};
export type CustomerBalance = {
  currency: string; balance_nanos: string; reserved_nanos: string; available_nanos: string;
  /** Outstanding holds including known unsettled media overruns; absent on older gateways. */
  outstanding_nanos?: string;
  credit_limit_nanos: string;
  /** True when continuous negative-balance arrears are allowed without a numeric credit ceiling. */
  unlimited_credit?: boolean;
  warning_threshold_nanos: string | null; policy_revision: string;
  low_balance: boolean; posted_credit_exhausted: boolean;
};
/** Standard-unit display summary for one customer, with no atoms, lots or provenance. */
export type PlatformCustomerCreditSummary = {
  name: string; display_precision: number; available: string; additional_units: number;
};
export type PlatformCustomerServiceReadiness = {
  ready: boolean;
  reason: 'currency_required' | 'payment_setup_required' | null;
  has_funding_arrangement: boolean;
  online_checkout_ready: boolean;
};
export type PlatformCustomerReadinessSummary = {
  /** Compatibility field. Current installations report resale and use account credit policies. */
  operating_mode: 'internal' | 'resale';
  currency_configured: boolean;
  online_checkout_ready: boolean;
  blocked_customer_count: number;
};
/** Platform account discovery row; credits is null when no Credits lots exist. */
export type PlatformCustomerAccount = {
  organization_id: string; organization_name: string;
  slug?: string;
  accounts: CustomerBalance[]; credits: PlatformCustomerCreditSummary | null;
  service_readiness?: PlatformCustomerServiceReadiness;
};
export type CustomerTopupInput = {
  /** Required in Credits mode; forbidden for a new currency-mode checkout. */
  quote_id?: string;
  currency?: string;
  /** Use the gateway returned by payment-method discovery. Stripe handles new hosted orders; legacy values support historical replay. */
  payment_gateway?: 'epay' | 'stripe' | 'zhifux';
  amount_nanos: string; payment_method: string; idempotency_key: string;
};
export type CustomerPaymentMethods = {
  currency: string; available: boolean; payment_methods: string[];
  /** Selected integration; forward with currency to bind initiation to discovery. */
  payment_gateway: 'epay' | 'stripe' | 'zhifux' | null;
  unavailable_reason: 'integration_unavailable' | 'currency_account_missing' | null;
};
/** Saved customer payment status. IDs are routing references, not display labels. */
export type CustomerTopup = {
  id: string; currency: string; amount_nanos: string; payment_method: string;
  status: 'reconciliation_required' | 'pending' | 'paid' | 'closed'; checkout_url: string | null;
  /** True for simulated funding, including Stripe sandbox payments. */
  simulated?: boolean;
  /** Original pinned purchase quantity; null for monetary wallet funding. */
  credits?: {
    credit_atoms: string; definition_revision: string; rule_revision: string;
    name: string; display_precision: number; atoms_per_unit: '1000000000';
  } | null;
};
/** Customer-safe immutable credit and warning policy history. */
export type CustomerBalancePolicyHistory = {
  current_revision: string; next_before: string | null;
  data: Array<{ revision: string; credit_limit_nanos: string; unlimited_credit?: boolean; warning_threshold_nanos: string | null; created_at: string; is_current: boolean }>;
};
/** Durable intent; prepared does not prove an in-flight publication failed. */
export type PreparedCustomerBalanceGrant = {
  id: string; idempotency_key: string; currency: string; amount_nanos: string; reason: string;
  application_policy: 'future_only' | 'unpaid_credit_first'; created_at: string; status: 'prepared' | 'issued';
  result: { id: string; application_policy: 'future_only' | 'unpaid_credit_first'; applied_to_credit_nanos: string; retained_for_future_consumption_nanos: string } | null;
};
/** Full original amount only; correction is neither a cash refund nor revenue adjustment. */
export type CustomerBalanceGiftCorrectionInput = { amount_nanos: string; reason: string; idempotency_key: string };
export type IssuedCustomerBalanceGrant = {
  id: string; amount_nanos: string; reason: string; currency: string; created_at: string;
  correction: { id: string; amount_nanos: string; reason: string; created_at: string; actor_kind: 'installation' | 'operator'; actor_label: string } | null;
};
/** Atomic cross-currency balance conversion request; retain idempotency_key on retries. */
export type CustomerBalanceConversionInput = {
  source_currency: string;
  target_currency: string;
  source_amount_nanos?: string | null;
  exchange_rate: string;
  reason: string;
  idempotency_key: string;
};

/** Immutable audited receipt returned by convertCustomerBalance and listCustomerBalanceConversions. */
export type CustomerBalanceConversionReceipt = {
  id: string;
  organization_id: string;
  source_currency: string;
  target_currency: string;
  source_amount_nanos: string;
  target_amount_nanos: string;
  exchange_rate: string;
  reason: string;
  idempotency_key: string;
  debit_entry_id: string;
  credit_entry_id: string;
  source_balance_after_nanos?: string;
  target_balance_after_nanos?: string;
  created_at: string;
};

/** Noncash gift; issuance is neither a receipt nor revenue. */
export type CustomerBalanceGrantInput = { amount_nanos: string; reason: string; idempotency_key: string; application_policy?: 'future_only' | 'unpaid_credit_first' };
function checkedBalanceGrantInput(currency: string, input: CustomerBalanceGrantInput): CustomerBalanceGrantInput {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    if (typeof input.amount_nanos !== 'string' || !/^[1-9][0-9]{0,18}$/.test(input.amount_nanos)
      || BigInt(input.amount_nanos) > 9223372036854775807n) throw new TypeError('Use an exact positive amount');
    if (typeof input.reason !== 'string' || input.reason !== input.reason.trim() || [...input.reason].length < 1
      || [...input.reason].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(input.reason)) throw new TypeError('Use a trimmed justification without control characters');
    if (input.application_policy !== undefined && !['future_only', 'unpaid_credit_first'].includes(input.application_policy)) throw new TypeError('Use a supported gift application policy');
    return {
      amount_nanos: input.amount_nanos, reason: input.reason, idempotency_key: uuid(input.idempotency_key),
      ...(input.application_policy === undefined ? {} : { application_policy: input.application_policy }),
    };
}


/** Exact nonnegative nanounits and optimistic revision for installation credit policy. */
export type CustomerBalancePolicyInput = {
  credit_limit_nanos: string; unlimited_credit?: boolean; warning_threshold_nanos: string | null; expected_revision: string;
};
/** Platform-recorded settled customer account top-up (idempotent on channel + payment_reference). */
export type SettledCustomerFundingInput = {
  currency: string; amount_nanos: string; channel: string; payment_reference: string;
};
/** Exact positive nanounits; retain the same identity when replaying an uncertain write. */
export type CustomerBalanceReversalInput = { amount_nanos: string; idempotency_key: string };

/** Append-only company ledger entry; signed currency nanounits remain exact strings. */
export type CustomerBalanceTransaction = {
  id: string; kind: 'funding' | 'charge' | 'refund' | 'funding_reversal' | 'adjustment';
  currency: string; amount_nanos: string; created_at: string; reverses_entry_id: string | null;
};
export type CustomerInvoicePage = { data: CustomerBilling['invoices']; next_cursor: string | null };
export type CustomerBilling = {
  balances: Array<{ currency: string; charged_nanos: string; unbilled_nanos: string; due_nanos: string; paid_nanos: string }>;
  unresolved: string; unpriced: string; tariffs: CustomerTariff[];
  invoices: Array<{ id: string; from_ms: number; to_ms: number; currency: string; amount_nanos: string; created_at: string; status: 'issued' | 'paid'; payment_reference: string | null }>;
};
/** `qualified` is a compatibility readiness field, not proof of evidence review or live access. */
export type ProviderOffer = {
  purchase_request_fee_nanos?: string;
  context_tiers?: ContextPriceTier[];
  id: string; model_alias: string; public_model_id?: string | null; revision: string; active: boolean; qualified: boolean; route_ready: boolean;
  route_configured_enabled?: boolean;
  upstream_isolated?: boolean;
  health_issue?: string | null;
  cached_prompt_rate?: string | null;
  reasoning_completion_rate?: string | null;
  cache_write_prompt_rate?: string | null;
} & ({ rate_kind?: 'text'; currency: string; prompt_rate: string; completion_rate: string }
  | { rate_kind: 'media'; currency: null; prompt_rate: null; completion_rate: null });
export type SupplierOffer = ProviderOffer;
/** Immutable procurement quote; media prices are in the separate media rate card. */
export type ProviderOfferRevision = {
  purchase_request_fee_nanos?: string;
  revision: string; model_alias: string; created_at: string;
} & ({ rate_kind: 'text'; currency: string; prompt_rate: string; completion_rate: string; cached_prompt_rate: string | null; reasoning_completion_rate: string | null; cache_write_prompt_rate: string | null; context_tiers: ContextPriceTier[] }
  | { rate_kind: 'media'; currency: null; prompt_rate: null; completion_rate: null; cached_prompt_rate: null; reasoning_completion_rate: null; cache_write_prompt_rate: null });
export type SupplierOfferRevision = ProviderOfferRevision;
/** Payment-record metadata only; never contains customer or request identities. */
export type ProviderSettlement = { id: string; currency: string; amount_nanos: string; payment_reference: string; created_at: string };
export type SupplierSettlement = ProviderSettlement;
/** Immutable Provider earning attribution; null quantities remain unknown or unpriced. */
export type ProviderEarning = { revision: string; offer_id: string; context_minimum_input_tokens: string | null;
  prompt_tokens: string | null; completion_tokens: string | null; cached_prompt_tokens: string | null;
  cache_write_prompt_tokens: string | null; reasoning_completion_tokens: string | null; id: string; model_alias: string; currency: string; amount_nanos: string; billing_meter: string; created_at: string; status: 'accrued' | 'paid' };
export type SupplierEarning = ProviderEarning;
export type ProviderEarningPage = { data: ProviderEarning[]; next_cursor: string | null };
export type SupplierEarningPage = ProviderEarningPage;
export type ProviderSettlementInput = {
  idempotency_key: string;
  payment_reference: string;
  attempt_ids?: string[];
  currency?: string;
  from_ms?: number;
  cutoff_ms?: number;
  amount_nanos?: string;
};
export type SupplierSettlementInput = ProviderSettlementInput;
export type ProviderSettlementPreview = {
  currency: string;
  from_ms: number | null;
  cutoff_ms: number;
  entry_count: number;
  amount_nanos: string;
  remaining_unpaid_nanos: string;
  remaining_entry_count: number;
};
export type SupplierSettlementPreview = ProviderSettlementPreview;
export type ProviderSettlementPage = { data: ProviderSettlement[]; next_cursor: string | null };
export type SupplierSettlementPage = ProviderSettlementPage;
export type ProviderSettlementQuery = LedgerHistoryQuery;
export type SupplierSettlementQuery = ProviderSettlementQuery;
export type LedgerHistoryQuery = { before?: string; currency?: string; fromMs?: number; toMs?: number; limit?: number };
/** Provider procurement history, never customer workspace billing data. */
export type ProviderOfferHistory = {
  current_revision: string | null;
  data: (ProviderOfferRevision & { is_current: boolean })[];
  has_more: boolean;
  next_before: string | null;
};
export type SupplierOfferHistory = ProviderOfferHistory;
/** Draft media model bindings. Availability and purchase-rate qualification are separate. */
export type ProviderMediaOfferModel = {
  model_alias: string; api_key_name: string; vendor_id: string;
  vendor_revision: string; model_revision: string; schema_revision: string;
  channel: string; offer_revision: string | null; offer_id: string | null;
  offer_active: boolean; offer_qualified: boolean; offer_current: boolean;
  route_ready: boolean; resolutions: string[]; reference_video: boolean;
  meter: string | null;
};
export type SupplierMediaOfferModel = ProviderMediaOfferModel;
/** Client-owned immutable receipt; explicitly replay the same document after uncertainty. */
export type ProviderMediaOfferInput = {
  revision: string; model_alias: string; vendor_id: string; vendor_revision: number | string;
  model_revision: number | string; schema_revision: string; expected_revision: string | null;
};
export type SupplierMediaOfferInput = ProviderMediaOfferInput;
export type GuardrailAccessRule = { mode: 'inherit' | 'allow_all' | 'deny_all' } | { mode: 'allow_list'; values: string[] };
export type WorkspaceDetectorDescription = {
  detector: string; schema_version: 1; detector_revision: string; configuration_fingerprint: string;
  recipient: string; region: string; retention: string; processing_guarantees: 'declared_unverified';
  content_sent: 'request_text_after_local_redaction'; credential_source: 'server_environment'; timeout_ms: number;
  concurrency: number; max_text_bytes: number; max_response_bytes: 4096;
  external_charge: 'unknown' | 'declared_unmetered'; customer_billing: 'not_integrated'; policy_activation: boolean;
};
export type GuardrailDetectorDescription = Omit<WorkspaceDetectorDescription, 'detector' | 'content_sent'> & { content_sent: 'synthetic_text' };
export type GuardrailDetectorPreviewInput = { configuration_fingerprint: string; text: string; consent_to_external_processing: true };
export type GuardrailDetectorPreviewResult = { outcome: 'clear' | 'matched' | 'indeterminate'; reason: string; synthetic: true; enforcement: false };

export type WorkspaceMediaDetectorDescription = {
  detector: string; schema_version: 3; kind: 'audio' | 'video'; detector_revision: string;
  configuration_fingerprint: string; recipient: string; region: string; retention: string;
  content_sent: 'exact_encoded_media_with_embedded_tracks'; processing_guarantees: 'declared_unverified';
  timeout_ms: number; maximum_encoded_bytes: number; concurrency: number; declared_unmetered: boolean;
  policy_activation: false; requires_supported_presentation_facts: true;
};
export type WorkspaceImageDetectorDescription = {
  detector: string; schema_version: 2; detector_revision: string; configuration_fingerprint: string;
  recipient: string; region: string; retention: string; processing_guarantees: 'declared_unverified';
  content_sent: 'exact_encoded_image'; timeout_ms: number; maximum_encoded_bytes: number;
  maximum_width: number; maximum_height: number; maximum_decoded_bytes: number;
  concurrency: number; declared_unmetered: boolean; policy_activation: false;
};
export type ImageDetectorPreviewInput = {
  consent: { configuration_fingerprint: string; consent_to_image_processing: true };
  image: string;
};
export type ImageDetectorPreviewResult = {
  outcome: 'clear' | 'matched' | 'indeterminate';
  reason: 'inspected_image' | 'image_match' | 'inspection_unavailable';
  synthetic: true; enforcement: false; policy_activation: false;
};
export type KeyGuardrailMode = 'fixed' | 'active';
export type GuardrailPolicy = { schema_version: 1; name: string; models: GuardrailAccessRule; providers: GuardrailAccessRule; input_rules?: GuardrailInputTest['rules']; input_detectors?: Array<{ detector: string; configuration_fingerprint: string; consent_to_external_processing: true }>; image_detectors?: Array<{ detector: string; configuration_fingerprint: string; consent_to_image_processing: true }>; output?: { mode: 'buffered_full' | 'observe_only'; rules: GuardrailInputTest['rules'] } };
export type RequestGuardrailDecision = {
  stage: 'dispatch'; outcome: 'allowed'; coverage: 'model_provider_access'; enforcer_version: 'access-v1';
  output_inspection: { outcome: 'allowed' | 'redacted' | 'blocked' | 'indeterminate'; reason: 'inspected_text' | 'pattern_denial' | 'unsupported_content' | 'resource_limit' | 'inspection_unavailable'; mode: 'buffered_full'; coverage: 'local_text'; enforcer_version: 'local-output-v1'; elapsed_ms: number } | null;
  output_observation: { outcome: 'clear' | 'matched' | 'indeterminate'; reason: 'inspected_text' | 'pattern_match' | 'unsupported_content' | 'resource_limit' | 'inspection_unavailable'; mode: 'observe_only'; enforcement: false; coverage: 'local_text'; enforcer_version: 'local-output-v1'; elapsed_ms: number } | null;
  input_detectors: Array<{ detector: string; configuration_fingerprint: string; stage: 'input'; coverage: 'local_text'; outcome: 'clear' | 'matched' | 'indeterminate'; reason: string; elapsed_ms: number }>;
  input_inspection: { outcome: 'allowed' | 'redacted'; coverage: 'local_text'; enforcer_version: 'local-input-v1'; elapsed_ms: number } | null;
  workspace_revision: number | null; workspace_policy_name: string | null;
  key_policy_revision: number | null; key_policy_name: string | null;
  key_assignment_revision: number | null; recorded_at: string;
};
export type GuardrailPreparationDenial = {
  stage: 'preparation'; outcome: 'blocked'; coverage: 'model_provider_access' | 'local_input' | 'external_input' | 'output_configuration'; enforcer_version: 'access-v1' | 'local-input-v1' | 'external-input-v1' | 'buffer-mode-v1';
  reason: 'model_denied' | 'provider_denied' | 'unsupported_policy' | 'input_blocked' | 'input_unsupported' | 'input_resource_limit' | 'input_unavailable' | 'output_incompatible' | 'detector_blocked' | 'detector_unavailable' | 'detector_unsupported';
  key_name: string; workspace_policy_name: string | null; key_policy_name: string | null;
  workspace_revision: number | null; key_policy_revision: number | null; key_assignment_revision: number | null;
  recorded_at: string;
};
export type GuardrailInputTest = {
  protocol: 'chat' | 'responses' | 'embeddings';
  rules: Array<({ pattern: string; preset?: never } | { preset: 'email_v1' | 'api_key_prefix_v1' | 'niu_api_key_v1'; pattern?: never }) & { action: 'block' | 'redact' }>;
  request: unknown;
};
export type GuardrailInputTestResult = {
  outcome: 'allowed' | 'blocked' | 'indeterminate';
  reason: 'inspected_text' | 'pattern_denial' | 'unsupported_content' | 'resource_limit' | 'invalid_pattern';
  redacted: boolean;
  synthetic: true;
  enforcement: false;
};
export type GuardrailOutputTest = { mode?: 'buffered_full' | 'observe_only'; protocol: 'chat' | 'responses'; rules: GuardrailInputTest['rules']; response: unknown };
export type GuardrailOutputTestResult = (GuardrailInputTestResult & { mode: 'buffered_full'; coverage: 'local_text' }) | { outcome: 'clear' | 'matched' | 'indeterminate'; reason: 'inspected_text' | 'pattern_match' | 'unsupported_content' | 'resource_limit' | 'invalid_pattern'; redacted: false; synthetic: true; enforcement: false; mode: 'observe_only'; coverage: 'local_text' };
export type GuardrailPreview = { allowed: boolean; coverage: 'model_provider_access'; route_availability_checked: false };
export type ChatResult = {
  model: string; content: string; elapsedMs: number;
  phase: 'connecting' | 'streaming' | 'complete' | 'failed' | 'cancelled';
  promptTokens?: number | null; completionTokens?: number | null; totalTokens?: number | null;
  attemptId?: string | null; attemptReference?: string | null; error?: string | null;
  customerChargeNanos?: string | null; customerChargeCurrency?: string | null;
  customerChargeStatus?: 'charged' | 'owner_funded' | 'pending' | 'unpriced' | 'not_charged' | 'unknown';
};
/** Workspace draft persisted by the backend for the current authenticated owner. */
export type ChatDraftPayload = {
  /** Workspace key selection only; revoked selections require explicit recovery. */
  keyId?: string | null;
  sessionId: string | null;
  prompt: string;
  models: string[];
  attachments: Array<{ name: string; type: 'image' | 'text'; content: string }>;
  settings: { systemPrompt: string; maxTokens: number | null; temperature: number; logPayloads: boolean };
};
/** Mutable actor-private composition only. Partial controls are saved verbatim;
 * current model/key eligibility and media inspection remain explicit-submit work.
 * Raw URLs, inline media and short-lived ingestion references are not supported. */
export type VideoComposerDraftPayload = {
  keyId: string | null;
  sessionId: string | null;
  model: string | null;
  prompt: string;
  controls: Partial<{
    duration: string | number; seed: string | number; frames_per_second: string | number;
    resolution: string; ratio: string; omni_reference_task_type: string;
    watermark: boolean; camera_fixed: boolean; return_last_frame: boolean;
  }>;
  references: Array<Extract<VideoIntentRequest['content'][number], {type:'provider_asset'|'workspace_asset'}>>;
};
export type VideoComposerDraftState = {data:{
  payload: VideoComposerDraftPayload | null;
  revision: number;
  expires_at_ms: string | null;
  content_state: 'empty' | 'retained' | 'expired';
}};
export type ChatDraftState = { data: { payload: ChatDraftPayload | null; revision: number } };
export type ChatSessionPage = { data: ChatSession[]; next_cursor: string | null };
export type ChatSessionPageQuery = { archived?: boolean; limit?: number; after?: string };
export type ChatAttachment = { name: string; type: "image" | "text"; content: string };
export type ChatTurn = { prompt: string; results: ChatResult[]; attachments?: ChatAttachment[] };
/** Reconstruct completed text exchanges for one comparison branch. */
export function chatBranchMessages(turns: readonly ChatTurn[], model: string): Array<{ role: 'user' | 'assistant'; content: string }> {
  if (!model.trim()) throw new Error('A branch model is required');
  const messages: Array<{ role: 'user' | 'assistant'; content: string }> = [];
  for (const turn of turns) {
    const matching = turn.results.filter(result => result.model === model);
    if (matching.length > 1) throw new Error('Duplicate model results in a Chat turn');
    const result = matching[0];
    if (result?.phase !== 'complete') continue;
    messages.push({ role: 'user', content: turn.prompt }, { role: 'assistant', content: result.content });
  }
  return messages;
}
export type ChatSession = ChatTurn & {
  reference?: string;
  id?: string; title?: string; createdAt: number; turns?: ChatTurn[];
  attachments?: ChatAttachment[];
  settings?: { systemPrompt?: string; maxTokens?: number | null; temperature?: number; logPayloads?: boolean };
};
/** Portable conversation content; excludes internal IDs, errors and accounting. */
export type ChatExport = {
  format: 'niu-chat'; version: 1; title?: string; createdAt?: number;
  turns: Array<{prompt: string; results: Array<Pick<ChatResult, 'model' | 'content' | 'phase'>>; attachments?: ChatAttachment[]}>;
};
export type ProviderAccountInput = {
  provider: string; plan: string;
  authentication_mode: 'api_key' | 'oauth_refresh';
  billing_mode: 'metered_api' | 'subscription';
  credential_reference: string;
  concurrency_limit: number;
};
export type SupplierAccountInput = ProviderAccountInput;
export type ProviderAccount = Omit<ProviderAccountInput, 'credential_reference'> & {
  id: string; credential_revision: number; health: string; refreshing: boolean;
};
export type SupplierAccount = ProviderAccount;
export type NiuAdminOptions = {
  adminToken: string;
  /** Administration API base; defaults to http://localhost:2555/api/v1. */
  baseURL?: string;
  fetch?: typeof globalThis.fetch;
};
export type WorkspaceKeySpendingLimitPatch = {
  currency: string;
  limit_nanos: string | null;
  expected_revision?: string;
};
export type WorkspaceKeyRequestRateLimitPatch = {
  requests_per_minute: number | null;
  expected_revision?: string;
};
export type WorkspaceKeyTokenRateLimitPatch = {
  tokens_per_minute: number | null;
  expected_revision?: string;
};
export type WorkspaceKeyConcurrencyLimitPatch = {
  max_concurrent_requests: number | null;
  expected_revision?: string;
};
export type WorkspaceKeyIpPolicyPatch = {
  /** Empty array denies all sources; null permits any source. */
  allowed_cidrs: string[] | null;
  expected_revision?: string;
};
export type WorkspaceKeyDetail = WorkspaceKey & {
  spending_limits: KeySpendingAccount[];
  request_rate_limit: KeyRequestRateLimit;
  /** Budget snapshot fields are absent if the key disappears during enrichment. */
  token_rate_limit: Pick<KeyTokenRateLimit, 'tokens_per_minute' | 'revision'> & Partial<Omit<KeyTokenRateLimit, 'tokens_per_minute' | 'revision'>>;
  concurrency_limit: KeyConcurrencyLimit;
  token_usage_window: KeyTokenUsageWindow | null;
  ip_policy: KeyIpPolicy;
};
export type WorkspaceKeyPage = { data: WorkspaceKey[]; next_cursor: string | null };
export type WorkspaceKeyDetailPage = { data: WorkspaceKeyDetail[]; next_cursor: string | null };

/** Explicit null opts into no automatic expiration; omission is invalid. */
export type WorkspaceKeyCreateInput = {
  name: string;
  ttl_seconds: number | null;
  allowed_models?: string[];
  spending_limit?: Omit<WorkspaceKeySpendingLimitPatch, 'expected_revision'>;
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrent_requests?: number | null;
  /** Empty array denies all sources; null or omission leaves sources unrestricted. */
  allowed_cidrs?: string[] | null;
};
export type WorkspaceKeyMetadataInput = {
  name: string;
  allowed_models: string[];
  /** Integer metadata revision, distinct from decimal-string policy revisions. */
  expected_revision: number;
};
export type WorkspaceKeyUpdateInput = {
  name?: string;
  allowed_models?: string[];
  expected_revision?: number;
  spending_limit?: WorkspaceKeySpendingLimitPatch;
  request_rate_limit?: WorkspaceKeyRequestRateLimitPatch;
  token_rate_limit?: WorkspaceKeyTokenRateLimitPatch;
  concurrency_limit?: WorkspaceKeyConcurrencyLimitPatch;
  ip_policy?: WorkspaceKeyIpPolicyPatch;
};
/** Secret is returned only by creation or rotation. Store it securely. */
export type IssuedWorkspaceKey = { id: string; token: string };
export type WorkspaceKeyMutationResult =
  | {id: string; token: string; secret_available: true; key: WorkspaceKeyDetail | null}
  | {id: string; secret_available: false; key: WorkspaceKeyDetail | null};
export type WorkspaceKeyRequestStatus = {data: {action: 'create' | 'rotate'; key: WorkspaceKeyDetail} | null};


export type WorkspaceKey = {
  slug: string;
  id: string;
  revision: number;
  name: string;
  allowed_models: string[];
  /** False for management-only keys, irrespective of their model scope. */
  invocation_allowed: boolean;
  /** Exact approved model interfaces; absent on older deployments. */
  invocation_protocols?: string[];
  /** Null means no automatic expiration. */
  expires_at_ms: number | null;
  /** Latest durable dispatch intent; null means no recorded dispatch, not no authentication. */
  last_used_at_ms: number | null;
  revoked: boolean;
  expired: boolean;
};
export type GatewayActivityOutcome = {
  authority: 'agent_claim' | 'deterministic_validator' | 'human_acceptance';
  result: 'accepted' | 'rejected' | 'inconclusive';
};
export type GatewayTaskEvidence = {
  execution_id: string;
  source: string;
  record_id: string;
  coverage: 'complete' | 'partial' | 'unknown';
  outcomes: GatewayActivityOutcome[];
};
export type GatewayAdmissionDenial = { kind: 'key_request_rate_disabled' | 'key_request_rate_exceeded'; http_status: 429; requested_key_name: string; key_name_source: 'captured_at_admission'; recorded_at: string };
export type GatewayActivityEntry = {
  reference?: string;
  attempt_id: string;
  operation_id: string;
  /** Absent on older servers; null means no bounded retry policy was selected. */
  retry?: { ordinal: number; predecessor_attempt_id: string | null; maximum_attempts: number; policy_revision: string } | null;
  api_key_id: string | null;
  key_name: string | null;
  /** Checked pre-dispatch rejection, separate from upstream failure and billing authority. */
  admission_denial?: GatewayAdmissionDenial | null;
  provider_model: string | null;
  timing: RequestTiming | null;
  task_id: string | null;
  task_evidence: GatewayTaskEvidence | null;
  /** Durable video route identity; absent on older servers. */
  request_kind?: 'video' | 'inference';
  model: string;
  created_at: string;
  dispatched_at: string | null;
  completed_at: string | null;
  /** Legacy dispatch-to-completion interval; null for completion first confirmed by reconciliation. Complete timing.total_ms is the independently observed gateway interval. */
  duration_ms: number | null;
  execution: string;
  /** Recorded output inspection only; null does not establish delivery or protection. */
  output_guardrail_outcome: 'allowed' | 'redacted' | 'blocked' | 'indeterminate' | null;
  usage_confidence: string;
  prompt_tokens: string | null;
  completion_tokens: string | null;
  cache_write_input_tokens: string | null;
  cached_input_tokens: string | null;
  reasoning_output_tokens: string | null;
  /** Explicit terminal observations; Chat choice indexes, or index zero for a
   * whole Responses interruption. Null means unknown, not successful completion. */
  finish_reasons: Array<{ index: number; reason: 'stop' | 'length' | 'tool_calls' | 'content_filter' | 'function_call' }> | null;
  customer_charge_currency: string | null;
  customer_charge_nanos: string | null;
  /** Current reservation, independent of settlement. Absent on earlier servers. */
  customer_hold_status?: 'active' | 'closed' | 'none';
  customer_charge_status: 'charged' | 'owner_funded' | 'pending' | 'unpriced' | 'not_charged';
  /** Absent on older servers; null means no recorded classification. */
  failure?: RequestFailure | null;
};
/** Content-free gateway diagnosis; it does not establish usage or execution certainty. */
export type RequestFailure = {
  kind: 'upstream_http_error' | 'upstream_region_unavailable' | 'upstream_timeout'
    | 'upstream_connection_error' | 'upstream_transport_error' | 'upstream_invalid_response' | 'response_stream_cancelled';
  upstream_http_status: number | null;
  transport_phase?: 'connection' | 'request' | null;
};
export type RequestTiming = {
  dispatch_ms: number | null; headers_ms: number | null; first_output_ms: number | null;
  total_ms: number; complete: boolean; http_status: number | null;
};
export type RequestPayload = {
  request: unknown; response: string; content_type: string;
  complete: boolean; truncated: boolean; expires_at: string;
  /** True when a truncated JSON response is withheld; response is an empty string. */
  response_omitted?: boolean;
};
export type GatewayUsageSummary = {
  request_count: number; usage_count: number; prompt_tokens: string;
  completion_tokens: string; unknown_usage_count: number;
};
export type GatewayActivitySummary = {
  /** Reported subsets only; coverage counts prevent treating partial sums as complete totals. */
  token_categories: {
    cache_write_input_tokens: string | null; cache_write_input_requests: number; cache_write_input_unknown_requests: number;
    cached_input_tokens: string | null; cached_input_requests: number; cached_input_unknown_requests: number;
    reasoning_output_tokens: string | null; reasoning_output_requests: number; reasoning_output_unknown_requests: number;
  };
  charges_by_model: Array<GatewayChargeSummary & { model_alias: string }>;
  charges_by_key: Array<GatewayChargeSummary & { api_key_id: string | null; key_name: string | null }>;
  delivery_statuses: Array<{http_status: number | null; request_count: number}>;
  latency_percentiles: { boundary: 'gateway_body_ms'; sample_count: number; p50_ms: number | null; p95_ms: number | null; p99_ms: number | null };
  request_histogram: Array<{ start_ms: number; end_ms: number; request_count: number }>;
  request_count: number; usage_count: number; prompt_tokens: string; completion_tokens: string;
  /** Completed gateway body-consumption totals only; missing/incomplete timing is excluded. */
  timing_count: number; average_duration_ms: number | null;
  unresolved_customer_charge_count: number; unpriced_request_count: number; owner_funded_request_count: number;
  customer_charges: Array<{ currency: string; amount_nanos: string; charged_requests: number }>;
  usage_by_model: Array<GatewayUsageSummary & { model_alias: string }>;
  usage_by_key: Array<GatewayUsageSummary & { api_key_id: string | null; key_name: string | null }>;
};
export type GatewayChargeSummary = {
  currency: string | null; amount_nanos: string | null; request_count: number;
  charged_requests: number; unresolved_requests: number; owner_funded_requests: number;
  unpriced_requests: number; not_charged_requests: number;
};
export type GatewayActivityPage = { data: GatewayActivityEntry[]; next_cursor: string | null; summary: GatewayActivitySummary };
export type GatewayActivityQuery = {
  pendingSettlement?: boolean;
  /** Case-insensitive search of customer-visible request metadata. */
  q?: string;
  limit?: number; after?: string; fromMs?: number; toMs?: number;
  sort?: 'time_desc' | 'time_asc' | 'latency_desc' | 'input_desc' | 'output_desc';
  modelAlias?: string; operationId?: string; httpStatus?: number | 'unknown';
  /** Dispatched key or captured requested key for an unsent recorded admission denial; never changes billing attribution. */
  apiKeyId?: string;
  /** recorded_failure requires saved upstream failure or unsent Gateway denial evidence; unknown execution alone is insufficient. */
  status?: 'not_sent' | 'may_have_executed' | 'confirmed_completed' | 'confirmed_not_executed' | 'output_withheld' | 'delivery_failed' | 'recorded_failure';
};

/** Full filtered range; pagination is intentionally unavailable. */
export type GatewayActivityExportQuery = Omit<GatewayActivityQuery, 'limit' | 'after'>;

/** Server-side bootstrap administration. Never expose the admin token to clients.
 * No implicit retries: a collector explicitly resubmits identical observations.
 */
/** Reviewed evidence references; creating this record does not enable dispatch. */
export interface OrdinaryAssetGroupInput {
  organization_id: string;
  project_id: string;
  idempotency_key: string;
  vendor_revision: number;
  credential_revision: number;
  name: string;
  description?: string;
}

/** Preparation only; no mutation dispatch or automatic retry. */
export interface OrdinaryAssetGroupDeletionConsentInput {
  organization_id: string;
  project_id: string;
  intent_id: string;
  consent_id: string;
  authorization_id: string;
  valid_for_seconds: number;
  confirm_cascade: true;
}
export interface OrdinaryAssetGroupDeletionConsentStatus {
  status: 'consented' | 'expired' | 'revoked' | 'unresolved' | 'acknowledged' | 'uncertain';
  created_at: string;
  expires_at: string;
  reason: string | null;
  duration_ms: number | null;
  dispatch_available: false;
}
export interface OrdinaryAssetGroupUpdateInput {
  organization_id: string;
  project_id: string;
  intent_id: string;
  update_id: string;
  name?: string;
  description?: string;
}
export interface OrdinaryAssetGroupUpdatePreparation {
  update_id: string;
  prepared: true;
  dispatch_available: false;
}

export interface OrdinaryAssetGroupUpdateAudit {
  update_id: string;
  intent_id: string;
  status: 'prepared' | 'unresolved' | 'acknowledged' | 'uncertain' | 'reconciled';
  created_at: string;
  completed_at: string | null;
  duration_ms: number | null;
  reason: string | null;
  patch_status: 'retained' | 'erased' | 'expired';
  reconciliation_required: boolean;
}

export interface OrdinaryAssetGroupReadInput {
  organization_id: string;
  project_id: string;
  intent_id: string;
  read_id: string;
}

export interface OrdinaryAssetListingInput {
  organization_id: string;
  project_id: string;
  intent_id: string;
  listing_id: string;
  maximum_items: number;
  previous_listing_id?: string;
}
export interface OrdinaryAssetListing {
  listing_id: string;
  items: Array<{name: string; status: 'Active' | 'Processing' | 'Failed'; asset_type: 'Image' | 'Video' | 'Audio'; created_at: string; updated_at: string; last_inference_at: string | null}>;
  has_more: boolean;
}

/** Platform audit metadata, independently retained from descriptive page content. */
export interface OrdinaryAssetLookupInput {
  organization_id: string; project_id: string; listing_id: string; lookup_id: string; item_index: number;
}
export interface OrdinaryAssetLookupResult {
  lookup_id: string;
  asset: {name: string; status: 'Active' | 'Processing' | 'Failed'; asset_type: 'Image' | 'Video' | 'Audio'; created_at: string; updated_at: string; last_inference_at: string | null};
}
export interface OrdinaryAssetLookupAudit {
  lookup_id: string; listing_id: string; status: 'unresolved' | 'succeeded' | 'failed';
  asset_status: 'Active' | 'Processing' | 'Failed' | null;
  started_at: string; completed_at: string | null; duration_ms: number | null; reason: string | null;
}
export interface OrdinaryAssetListingAudit {
  listing_id: string;
  previous_listing_id: string | null;
  page_number: number;
  status: 'unresolved' | 'succeeded' | 'failed';
  started_at: string;
  completed_at: string | null;
  duration_ms: number | null;
  reason: string | null;
  item_count: number | null;
  has_more: boolean | null;
}

export interface AssetOperationAuthorizationInput {
  /** Omitted means creation only; read rights must be reviewed separately. */
  operation?: 'CreateAssetGroup' | 'GetAssetGroup' | 'ListAssets' | 'GetAsset' | 'UpdateAssetGroup' | 'DeleteAssetGroup' | 'CreateAsset';
  organization_id: string;
  project_id: string;
  vendor_revision: number;
  credential_revision: number;
  rights_sha256: string;
  protocol_sha256: string;
  data_handling_sha256: string;
  free_operation_sha256: string;
  valid_for_seconds: number;
}
export interface AssetOperationAuthorization extends Omit<AssetOperationAuthorizationInput, 'valid_for_seconds'> {
  id: string;
  operation: 'CreateAssetGroup' | 'GetAssetGroup' | 'ListAssets' | 'GetAsset' | 'UpdateAssetGroup' | 'DeleteAssetGroup' | 'CreateAsset';
  created_at: string;
  expires_at: string;
  revoked: boolean;
}

export interface AssetManagementConfiguration {
  revision: number;
  upstream_project: string;
  configured: boolean;
  dispatch_available: false;
}

export interface AssetManagementConfigurationInput {
  expected_revision: number;
  upstream_project: string;
  access_key: string;
  secret_key: string;
}

export type PaymentIntegration = {
  id: 'epay' | 'stripe' | 'zhifux';
  name: string;
  configuration: 'administration_api' | 'server_environment' | 'server_file';
  checkout: boolean;
  signed_notifications: boolean;
  query_recovery: 'unsupported' | 'bound_session' | 'saved_order';
  /** Local checkout configuration only; no merchant or payment qualification. */
  checkout_enabled: boolean;
  /** Deployment method identifiers; company currency eligibility is separate. */
  enabled_methods: string[];
  /** Whether this adapter can initiate refunds. */
  refunds: boolean;
};

export type ProviderMember = {
  operator_id: string; name: string; role: 'manager' | 'viewer'; active: boolean; revoked: boolean;
};
export type SupplierMember = ProviderMember;
export type ProviderMemberUpdate = { role: 'manager' | 'viewer'; active: boolean };
export type SupplierMemberUpdate = ProviderMemberUpdate;

export type ProviderMembership = { id: string; slug: string; name: string; role: 'manager' | 'viewer' };
export type SupplierMembership = ProviderMembership;

/** Platform-only status; route definitions and procurement details are not returned. */
export interface RoutingRegistryStatus {
  generation: string;
  format_version: 1;
  local_static_configuration_matches: boolean;
}

/** Confidential platform comparison. Customer charge is not an external cash receipt. */
export type CommercialPositionRow = {
  matched_request_examples?: Array<{ attempt: string; workspace_id: string; reference: string | null }>;
  pending_attempts?: Array<{ attempt: string; workspace_id?: string; reference?: string | null; execution: string; usage_confidence: string; charge_missing: boolean; revenue_source_missing?: boolean; payable_missing: boolean }>;
  supplier_id: string; supplier_name: string; model_alias: string; currency: string;
  offers: Array<{
    offer_id: string; route_alias: string; revision: string; rate_kind: 'text' | 'media';
    prompt_rate: string | null; completion_rate: string | null;
    state: 'paused' | 'unqualified' | 'qualified';
    media_rates: Array<Pick<ProviderMediaRateRecord['card'], 'revision' | 'tariff' | 'discounts'>>;
  }>;
  customer_charge_nanos: string | null; earning_nanos: string | null;
  /** Verified wallet cash attributed to this cohort, net of cash balance restorations; not period receipts. */
  customer_cash_applied_nanos: string | null;
  /** Remaining wallet credit for the cohort after repayments, gifts and credit refunds; not invoice receivables. */
  customer_outstanding_credit_nanos: string | null;
  cash_source_uncovered_attempts: string;
  settled_earning_nanos: string | null; unsettled_earning_nanos: string | null;
  cost_nanos: string | null;
  /** Recorded cost subtotal in this currency; never a full expense/coverage claim. */
  known_upstream_cost_subtotal_nanos: string | null;
  upstream_cost_recorded_attempts: string;
  /** Legacy nominal charge minus earning; not net income or profit. */
  margin_nanos: string | null;
  /** Recorded balance-credit refunds, not external cash refund transfers. */
  customer_refunds_nanos: string | null;
  /** Dispatch-cohort revenue net of consumed gifts/refunds, not cash receipts. */
  net_customer_revenue_nanos: string | null;
  consumed_gift_allowance_nanos: string | null;
  net_contribution_nanos: string | null;
  revenue_uncovered_attempts: string;
  unresolved_attempts: string; matched_attempts: string; cost_known_attempts: string;
};
/** All rows share one database snapshot and UTC dispatch interval [from, until). */
export type CommercialPosition = {
  currency: string; days: number; from: string; until: string;
  data: CommercialPositionRow[];
};

/** Posting interval; nullable totals are unavailable, and known subtotals are partial. */
export type CustomerFinancialSummary = {
  currency: string; days: number; from: string; until: string;
  nominal_consumption_nanos: string;
  customer_refunds_nanos: string;
  known_revenue_subtotal_nanos: string;
  known_gift_allowance_subtotal_nanos: string;
  uncovered_entries: string;
  uncovered_nominal_nanos: string;
  balance_funding_receipts_nanos: string;
  /** Simulated checkout receipts; excluded from verified cash. */
  simulated_funding_receipts_nanos: string;
  external_invoice_receipts_nanos: string;
  cash_receipt_reference_conflicts: string;
  recorded_funding_reversals_nanos: string;
  /** Verified confirmed external cash refunds in this interval. */
  verified_external_cash_refunds_nanos?: string;
  /** Purchased credit value frozen pending external refund verification; excluded from confirmed cash refunds. */
  pending_external_refund_freezes_nanos?: string;
  /** Failed refund requests unfrozen back to the customer account after confirmed non-execution. */
  unfrozen_failed_refund_requests_nanos?: string;
  unfrozen_failed_refund_count?: string;
  /** Non-cash withdrawals of simulated or zero-cash-backed credits. */
  simulated_credit_withdrawals_nanos?: string;
  issued_gifts_nanos: string;
  corrected_unused_gifts_nanos: string;
  recognized_revenue_nanos: string | null;
  consumed_gift_allowance_nanos: string | null;
  verified_cash_receipts_nanos: string | null;
  /** Current wallet provenance at as_of, distinct from posting-period revenue. */
  balance_credit_sources: {
    as_of: string; uncovered_accounts: string;
    /** Wallets whose historical allocation mixes simulated and real funding. */
    simulated_funding_accounts: string;
    prepaid_cash_nanos: string | null; outstanding_credit_nanos: string | null;
    known_prepaid_cash_subtotal_nanos: string;
    known_outstanding_credit_subtotal_nanos: string;
  };
};

/** Explicit maximum billed quantity evidence; independent of prices and output estimates. */
export type MediaLiabilityIdentity = {
  supplier_id: string; offer_id: string; offer_revision: string;
  vendor_id: string; vendor_revision: string; model_alias: string; model_revision: string;
  schema_revision: string; dimensions: MediaBillingDimensions; meter: string;
};
export type MediaLiabilityPublication = {
  identity: MediaLiabilityIdentity; maximum_quantity: ExactMediaQuantity;
  evidence_revision: string; evidence_sha256: string;
  effective_from: string; effective_until: string; expected_version: string;
  idempotency_key: string; reason: string;
};
export type MediaLiabilityRevocation = {
  effective_until: string; expected_version: string; idempotency_key: string; reason: string;
};
export type MediaLiabilityPublicationResult = { qualification_id: string; revision: string; version: string };
export type MediaLiabilityQualificationRecord = MediaLiabilityPublicationResult & {
  current_version: string; identity: MediaLiabilityIdentity; maximum_quantity: ExactMediaQuantity;
  evidence_revision: string; evidence_sha256: string; effective_from: string; effective_until: string;
  revocation_effective_until: string | null; revocation_revision: string | null;
  revocation_reason: string | null; revocation_actor_kind: 'installation' | 'operator' | null;
  revocation_actor_operator_id: string | null; revocation_created_at: string | null; reason: string;
  actor_kind: 'installation' | 'operator'; actor_operator_id: string | null; created_at: string;
};
export type MediaLiabilityQualificationPage = { data: MediaLiabilityQualificationRecord[]; next_after: string | null };


/** Explicit customer selling terms; amounts and quantities remain decimal strings. */
export type RetailSchedule = {
  kind: 'text'; prompt_rate: string; completion_rate: string;
  cached_prompt_rate: string | null; cache_write_prompt_rate: string | null; reasoning_completion_rate: string | null;
  minimum_charge_nanos: string; request_fee_nanos: string; context_tiers: ContextPriceTier[];
} | {
  kind: 'media'; dimensions: MediaBillingDimensions; meter: string; decimal_places: number;
  amount_units: string; per_quantity: ExactMediaQuantity; minimum_quantity: ExactMediaQuantity; rounding: 'Down' | 'Up' | 'HalfEven';
};
export type RetailMediaEnrollmentPublication = { dimensions: MediaBillingDimensions; meter: string; price_id: string | null; expected_version: string; idempotency_key: string; reason: string };
export type RetailMediaEnrollment = { dimensions: MediaBillingDimensions; meter: string; price_id: string | null; version: string; pricing_source: 'platform' | 'workspace'; effective_price: RetailSelection | null };
export type RetailMediaEnrollmentResult = { revision: string; version: string; dimensions: MediaBillingDimensions; meter: string; price_id: string | null };
export type RetailTextEnrollmentPublication = { model_alias: string; price_id: string | null; expected_version: string; idempotency_key: string; reason: string };
export type RetailTextEnrollment = { model_alias: string; price_id: string | null; version: string; pricing_source: 'platform' | 'workspace'; effective_price: RetailSelection | null };
export type RetailPublicationResult = { price_id: string; revision: string; version: string };
export type RetailStandardPublication = {
  model_alias: string; currency: string; schedule: RetailSchedule;
  expected_version: string; idempotency_key: string; reason?: string;
};
export type RetailPromotionPublication = {
  baseline_revision: string; customer_organization_id: string | null; schedule: RetailSchedule;
  effective_from: string; effective_until: string; expected_version: string; idempotency_key: string; reason: string;
};
export type RetailPromotionRetirement = { effective_until: string; expected_version: string; idempotency_key: string; reason: string };
/** Confidential platform-only advice; never a realized margin or dispatch authorization. */
type ComparableMediaAmount = { amount_units: string; decimal_places: number; per_quantity: { numerator: string; denominator: string } };
export type StructuredProcurementTerm = {
  term_kind: 'multiplier' | 'dimension_override' | 'tiered_cap' | 'monthly_minimum' | 'quarterly_rebate' | 'free_allowance' | 'fixed_fee' | 'surcharge_threshold';
  applies_to_dimension?: string | null;
  multiplier_num?: number | null;
  multiplier_den?: number | null;
  threshold_nanos?: number | null;
  extra_amount_nanos?: number | null;
  cap_tokens?: number | null;
  cap_months?: number | null;
  minimum_spend_nanos?: number | null;
  account_shared?: boolean;
  effective_from: string;
  effective_until?: string | null;
  metadata?: Record<string, unknown>;
};
export type ParsedProcurementExpression = {
  raw_expression: string;
  intent: 'create_or_update' | 'cancel_target' | 'draft_only';
  parse_status: 'deterministic' | 'draft_ambiguous' | 'draft_unsupported';
  terms: StructuredProcurementTerm[];
  parse_gaps: string[];
  requires_verified_official_basis: boolean;
  computation_tree: Record<string, unknown>;
};
export type ProcurementAgreementRecord = {
  id: string;
  provider_id: string;
  vendor_id: string | null;
  vendor_revision: number | null;
  account_scope_key: string | null;
  scope_kind: 'account' | 'credential' | 'model';
  model_aliases: string[];
  basis_kind: 'official_list' | 'channel_advertised' | 'custom_net';
  currency: string;
  timezone: string;
  effective_from: string;
  effective_until: string | null;
  status: 'draft' | 'active' | 'scheduled' | 'superseded' | 'cancelled';
  pricing_wait_status: 'resolved' | 'awaiting_official_reference' | 'missing_agreement';
  revision: number;
  raw_expression: string | null;
  parse_status: 'deterministic' | 'draft_ambiguous' | 'draft_unsupported';
  parse_gaps: string[];
  terms_json: StructuredProcurementTerm[];
  computation_tree: Record<string, unknown>;
  created_by_kind: 'installation' | 'operator';
  created_by_id: string | null;
  created_at: string;
  updated_at: string;
  cancelled_at: string | null;
};
export type UpsertProcurementAgreementInput = {
  verify_model?: boolean;
  settlement_quote?: { purchase_request_fee_nanos?: string; currency: 'CNY' | 'USD'; rate: string; confirmed: true; bands: ContextPriceTier[] };
  publish_at_cost_consent?: boolean;
  vendor_id?: string | null;
  vendor_revision?: number | null;
  account_scope_key?: string | null;
  scope_kind: 'account' | 'credential' | 'model';
  model_aliases?: string[];
  basis_kind: 'official_list' | 'channel_advertised' | 'custom_net';
  currency: string;
  timezone?: string;
  effective_from: string;
  effective_until?: string | null;
  status?: 'draft' | 'active' | 'scheduled';
  pricing_wait_status?: 'resolved' | 'awaiting_official_reference' | 'missing_agreement';
  expected_revision?: number | null;
  raw_expression?: string | null;
  terms?: StructuredProcurementTerm[];
  idempotency_key?: string;
};
export type ProviderEarningBreakdownRecord = {
  attempt_id: string;
  provider_id: string;
  vendor_id: string | null;
  vendor_revision: number | null;
  account_scope_key: string | null;
  model_alias: string;
  offer_revision_id: string;
  agreement_id: string | null;
  agreement_revision: number | null;
  currency: string;
  timezone: string;
  applied_time_band: string;
  context_minimum_input_tokens: number | null;
  reserved_bound_nanos: number | null;
  base_unadjusted_nanos: number | null;
  settled_payable_nanos: number | null;
  settlement_certainty: 'verified' | 'pending_reconciliation' | 'uncertain';
  supported_dimensions: Array<Record<string, unknown>>;
  unsupported_dimensions: Array<Record<string, unknown>>;
  reconciliation_status: 'not_required' | 'pending_reconciliation' | 'reconciled' | 'disputed';
  reconciled_amount_nanos: number | null;
  variance_nanos: number | null;
  variance_reason: string | null;
  reconciled_by_kind: 'installation' | 'operator' | null;
  reconciled_by_id: string | null;
  reconciled_at: string | null;
  computation_tree: Record<string, unknown>;
  created_at: string;
};
export type PlatformPricingHealthPendingSource = {
  route?: string | null;
  vendor_id?: string | null;
  provider?: string | null;
  provider_id?: string | null;
  key_short_label?: string | null;
  key_last4?: string | null;
  same_last4_disambiguator?: number | null;
  account_scope_key?: string | null;
  pricing_wait_status: 'awaiting_official_reference' | 'missing_agreement';
  pricing_observed_at?: string | null;
  next_check_at?: string | null;
};
export type PlatformPricingHealth = {
  advisory: boolean;
  supply_status?: 'active' | 'inactive' | 'unconfigured';
  active_supply_routes?: number;
  active_providers?: string[];
  pending_sources?: PlatformPricingHealthPendingSource[];
  checks: Array<{
    route?: string | null; vendor_id?: string | null; provider?: string | null;
    key_short_label?: string | null;
    key_last4?: string | null;
    same_last4_disambiguator?: number | null;
    account_scope_key?: string | null;
    pricing_observed_at?: string | null;
    status: 'below_cost' | 'missing_provider_price' | 'comparison_unavailable' | 'no_lower_unit_rates';
    message?: string;
    dimensions: Array<{ dimension: string; minimum_input_tokens: string }>;
    rates?: Array<{ dimension: string; minimum_input_tokens: string; selling: string; purchase: string }>;
    media_rates?: { meter: string; selling: ComparableMediaAmount; purchase: ComparableMediaAmount };
  }>;
};
export type RetailPriceRecord = RetailPublicationResult & { model_alias: string; currency: string; schedule: RetailSchedule; published_at: string; pricing_health?: PlatformPricingHealth };
/** Advice only; request admission must select and pin again under its transaction. */
export type RetailSelection = {
  price_id: string; model_alias: string; currency: string; version: string; current_standard_revision: string;
  baseline_revision: string; promotion_revision: string | null; promotion_scope: 'customer' | 'global' | null;
  selected_at: string; schedule: RetailSchedule;
};
export type RetailPriceHistory = {
  price_id: string; model_alias: string; currency: string; current_version: string; current_revision: string | null;
  next_before: string | null;
  data: Array<{
    revision: string; version: string; action: 'standard_published' | 'promotion_published' | 'promotion_retired'; reason: string; created_at: string;
    standard_schedule: RetailSchedule | null;
    promotion: { baseline_revision: string; scope: 'customer' | 'global'; customer_organization_id: string | null; customer_name: string | null; effective_from: string; effective_until: string; schedule: RetailSchedule } | null;
    retirement: { promotion_revision: string; effective_until: string } | null;
  }>;
};

/** Temporal eligibility only; global rules can be overridden for a customer. */
export type RetailPromotionPage = {
  price_id: string; model_alias: string; currency: string; current_version: string; as_of: string; standard: RetailPriceRecord; next_before: string | null;
  data: Array<{
    revision: string; version: string; created_at: string; reason: string;
    baseline_revision: string; baseline_version: string; baseline_published_at: string;
    original_schedule: RetailSchedule; schedule: RetailSchedule; scope: 'global' | 'customer';
    customer_organization_id: string | null; customer_name: string | null; customer_created_at: string | null;
    effective_from: string; effective_until: string; retirement_effective_until: string | null; eligibility_until: string;
    state: 'scheduled' | 'within_period' | 'ended'; pricing_health?: PlatformPricingHealth;
  }>;
};

function reviewSlug(value: string): string {
  if (typeof value !== 'string' || value.length > 80 || !/^[a-z0-9]+(-[a-z0-9]+)*$/.test(value)) throw new TypeError('Use a readable resource slug');
  return value;
}
export class NiuAdminClient {
  /** Read-only member review; no workspace API key or agent delegation required. */
  listWorkspaceReviewPools(workspace: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').WorkspaceModelPool>> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing${after === undefined ? '' : `?after=${reviewSlug(after)}`}`, undefined, options);
  }
  /** Read-only member preview of a workspace routing policy without saving or dispatching inference. */
  previewWorkspaceReviewPool(
    workspace: string,
    configuration: import('./index.js').WorkspaceModelPool,
    context?: import('./index.js').WorkspacePoolPreviewContext,
    options?: RequestOptions,
  ): Promise<{ data: import('./index.js').WorkspacePoolPreview }> {
    return this.apiRequest(
      `/workspaces/${uuid(workspace)}/routing/preview`,
      { configuration, ...(context === undefined ? {} : { context }) },
      options,
      'POST',
    );
  }
  getWorkspaceReviewPool(workspace: string, slug: string, options?: RequestOptions): Promise<{data: import('./index.js').WorkspaceModelPool}> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing/${reviewSlug(slug)}`, undefined, options);
  }
  setWorkspaceReviewPool(workspace: string, slug: string, configuration: import('./index.js').WorkspaceModelPool, options?: RequestOptions): Promise<{data: import('./index.js').WorkspaceModelPool}> {
    if (!configuration || configuration.slug !== reviewSlug(slug)) throw new TypeError('Pool slug must match its URL');
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing/${reviewSlug(slug)}`, configuration, options, 'PUT');
  }
  deleteWorkspaceReviewPool(workspace: string, slug: string, revision: number, options?: RequestOptions): Promise<void> {
    if (!Number.isSafeInteger(revision) || revision < 1) throw new TypeError('Use the current pool revision');
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing/${reviewSlug(slug)}?revision=${revision}`, undefined, options, 'DELETE');
  }
  getWorkspaceReviewPoolHistory(workspace: string, slug: string, before?: number, options?: RequestOptions): Promise<{data: import('./index.js').WorkspaceModelPool[]; next_before: number | null}> {
    if (before !== undefined && (!Number.isSafeInteger(before) || before < 1)) throw new TypeError('Use a positive revision cursor');
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing/${reviewSlug(slug)}/history${before === undefined ? '' : `?before=${before}`}`, undefined, options);
  }
  getWorkspaceReviewPoolSelections(workspace: string, slug: string, options?: RequestOptions): Promise<{data: import('./index.js').WorkspacePoolSelection[]}> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/routing/${reviewSlug(slug)}/selections`, undefined, options);
  }
  listWorkspaceReviewSubscriptions(workspace: string, options?: RequestOptions): Promise<{data: import('./index.js').EventSubscription[]; limit: 32}> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/events`, undefined, options);
  }
  getWorkspaceReviewSubscription(workspace: string, slug: string, options?: RequestOptions): Promise<{data: import('./index.js').EventSubscription; processed_cursor: string; authorization_active: boolean}> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/events/${reviewSlug(slug)}`, undefined, options);
  }
  getWorkspaceReviewDeliveries(workspace: string, slug: string, options?: RequestOptions): Promise<{data: import('./index.js').EventDelivery[]; limit: 100}> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/events/${reviewSlug(slug)}/deliveries`, undefined, options);
  }
  listWorkspaceReviewEvaluations(workspace: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').EvaluationDefinition>> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations${after === undefined ? '' : `?after=${reviewSlug(after)}`}`, undefined, options);
  }
  getWorkspaceReviewEvaluation(workspace: string, slug: string, revision?: number, options?: RequestOptions): Promise<import('./index.js').EvaluationDefinition> {
    if (revision !== undefined && (!Number.isSafeInteger(revision) || revision < 1)) throw new TypeError('Use a positive definition revision');
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations/${reviewSlug(slug)}${revision === undefined ? '' : `?revision=${revision}`}`, undefined, options);
  }
  setWorkspaceReviewEvaluation(workspace: string, slug: string, definition: import('./index.js').EvaluationDefinition, options?: RequestOptions): Promise<import('./index.js').EvaluationDefinition> {
    if (!definition || definition.slug !== reviewSlug(slug)) throw new TypeError('Path and definition slug must match');
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations/${reviewSlug(slug)}`, definition, options, 'PUT');
  }
  listWorkspaceReviewEvaluationRuns(workspace: string, slug: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').EvaluationRunBrief>> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations/${reviewSlug(slug)}/runs${after === undefined ? '' : `?after=${reviewSlug(after)}`}`, undefined, options);
  }
  getWorkspaceReviewEvaluationRun(workspace: string, slug: string, run: string, options?: RequestOptions): Promise<import('./index.js').EvaluationReceipt> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations/${reviewSlug(slug)}/runs/${reviewSlug(run)}`, undefined, options);
  }
  compareWorkspaceReviewEvaluationRuns(workspace: string, slug: string, left: string, right: string, options?: RequestOptions): Promise<import('./index.js').EvaluationComparison> {
    return this.apiRequest(`/workspaces/${uuid(workspace)}/evaluations/${reviewSlug(slug)}/compare?left=${reviewSlug(left)}&right=${reviewSlug(right)}`, undefined, options);
  }

  /** Owner-only scoped role change. Preserves sessions/scope; reload after a stale-role409.
   * Rejects self changes and protected actors. Never issues a replacement token.
   */
  /** Durable identity-only creation (with optional atomic sign-in email/password). Replay returns the same user, never a new session or token. */
  createOperatorIdentity(input: { organization_id: string; project_id?: string | null; name: string; role: OperatorAccessRole; email?: string; password?: string }, options: RequestOptions & { idempotencyKey: string }): Promise<{ operator: OperatorAccessView; session: null; token: null }> {
    if (!options.idempotencyKey) throw new TypeError('An idempotency key is required for user creation');
    const body: Record<string, unknown> = { organization_id: uuid(input.organization_id), project_id: input.project_id ? uuid(input.project_id) : null, name: input.name, role: input.role, issue_session: false };
    if (input.email !== undefined) body.email = input.email;
    if (input.password !== undefined) body.password = input.password;
    return this.request('/members', body, options, 'POST');
  }

  /** Create a one-time invitation and return its link secret exactly once. */
  createMemberInvitation(organizationId: string, input: MemberInvitationInput, options?: RequestOptions): Promise<CreatedMemberInvitation> {
    const email = typeof input.email === 'string' ? input.email.trim().toLowerCase() : '';
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email) || email.length > 254) throw new TypeError('Use a valid recipient email');
    if (!['owner', 'admin', 'viewer'].includes(input.role)) throw new TypeError('A supported invitation role is required');
    if (input.expires_in_seconds !== undefined && (!Number.isInteger(input.expires_in_seconds) || input.expires_in_seconds < 3600 || input.expires_in_seconds > 2592000)) throw new RangeError('Invitation expiry must be between 1 hour and 30 days');
    return this.request(`/organizations/${uuid(organizationId)}/invitations`, {
      email,
      ...(input.name === undefined ? {} : {name: input.name}),
      role: input.role,
      project_id: input.project_id == null ? input.project_id : uuid(input.project_id),
      ...(input.expires_in_seconds === undefined ? {} : {expires_in_seconds: input.expires_in_seconds}),
    }, options, 'POST');
  }

  /** Owner-only invitation directory; never returns redemption secrets. */
  listMemberInvitations(organizationId: string, options?: RequestOptions): Promise<{data: MemberInvitation[]}> {
    return this.request(`/organizations/${uuid(organizationId)}/invitations`, undefined, options);
  }

  /** Cancel a pending invitation. Repeated cancellation is idempotent. */
  cancelMemberInvitation(invitationId: string, options?: RequestOptions): Promise<void> {
    return this.request(`/invitations/${uuid(invitationId)}`, undefined, options, 'DELETE');
  }

  /** Inspect a signed-in recipient's invitation before acceptance. */
  previewMemberInvitation(token: string, options?: RequestOptions): Promise<{data: MemberInvitationPreview}> {
    if (typeof token !== 'string' || !token.startsWith('niu_invite_') || token.length > 512) throw new TypeError('Use the one-time invitation token');
    return this.request('/invitations/preview', {token}, options, 'POST');
  }

  /** Accept an invitation for the signed-in account and switch to its exact role/scope. */
  acceptMemberInvitation(token: string, options?: RequestOptions): Promise<AcceptedMemberInvitation> {
    if (typeof token !== 'string' || !token.startsWith('niu_invite_') || token.length > 512) throw new TypeError('Use the one-time invitation token');
    return this.request('/session/invitations', {token}, options, 'POST');
  }

  /** Scope is enforced before pagination; follow next_cursor to avoid incomplete user recovery. */
  listOperatorsPage(query: { organizationId?: string; after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: OperatorAccessView[]; next_cursor: string | null }> {
    const parameters = new URLSearchParams();
    if (query.organizationId !== undefined) parameters.set('organization_id', uuid(query.organizationId));
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 1000) throw new RangeError('User page limit must be between 1 and 1000');
      parameters.set('limit', String(query.limit));
    }
    return this.request(`/members?${parameters}`, undefined, options);
  }

  /** Read saved sign-in metadata; this does not establish browser sign-in availability. */
  getMemberPasswordConfiguration(operatorId: string, options?: RequestOptions): Promise<MemberPasswordConfiguration> {
    return this.request(`/members/${uuid(operatorId)}/password`, undefined, options);
  }

  /** Provision or explicitly reset a member password. Refresh the revision after an uncertain outcome; never blindly retry. */
  setMemberPassword(operatorId: string, input: MemberPasswordInput, options?: RequestOptions): Promise<{ revision: number }> {
    return this.request(`/members/${uuid(operatorId)}/password`, input, options, 'PUT');
  }

  /** Issue a single-use, one-hour password reset secret. Set `sendEmail: true` to email the link directly when email delivery is configured. */
  issueMemberPasswordReset(
    operatorId: string,
    options?: RequestOptions & { sendEmail?: boolean },
  ): Promise<{ token: string; expires_at_unix: number; emailed: boolean }> {
    const body = options?.sendEmail ? { send_email: true } : undefined;
    return this.request(`/members/${uuid(operatorId)}/password/reset`, body, options, 'POST');
  }

  updateOperatorRole(operatorId: string, input: OperatorRoleUpdate, options?: RequestOptions): Promise<{ data: OperatorAccessView }> {
    const roles = ['owner', 'admin', 'viewer'];
    if (!roles.includes(input.role) || !roles.includes(input.expected_role)) throw new TypeError('A supported role and expected_role are required');
    return this.request(`/members/${uuid(operatorId)}`, input, options, 'PATCH');
  }

  /** Read the current member; this never selects a caller-supplied operator ID. */
  getMemberProfile(options?: RequestOptions): Promise<{ data: MemberProfile }> {
    return this.request('/auth/profile', undefined, options);
  }

  /** Omitted/null avatar clears it. Stale revision returns 409; reload before retry. */
  updateMemberProfile(input: MemberProfileUpdate, options?: RequestOptions): Promise<{ data: MemberProfile }> {
    return this.request('/auth/profile', input, options, 'PUT');
  }

  /** A missing saved preference resolves to the deployment default appearance. */
  getMemberPreferences(options?: RequestOptions): Promise<{ data: MemberPreferences }> {
    return this.request('/auth/preferences', undefined, options);
  }

  /** Saves the current member's preference in backend storage. */
  updateMemberPreferences(input: MemberPreferences, options?: RequestOptions): Promise<{ data: MemberPreferences }> {
    return this.request('/auth/preferences', input, options, 'PUT');
  }


  /** Platform-only membership history, including inactive and revoked members. */
  listProviderMembers(providerId: string, options?: RequestOptions): Promise<{ data: ProviderMember[] }> {
    return this.request(`/admin/providers/${uuid(providerId)}/members`, undefined, options);
  }
  listSupplierMembers(supplierId: string, options?: RequestOptions): Promise<{ data: SupplierMember[] }> {
    return this.listProviderMembers(supplierId, options);
  }

  /** Grant/change/revoke a membership; Provider roles do not grant platform configuration authority. */
  setProviderMember(providerId: string, operatorId: string, input: ProviderMemberUpdate, options?: RequestOptions): Promise<{ data: { active: boolean } }> {
    return this.request(`/admin/providers/${uuid(providerId)}/members/${uuid(operatorId)}`, input, options, 'PUT');
  }
  setSupplierMember(supplierId: string, operatorId: string, input: SupplierMemberUpdate, options?: RequestOptions): Promise<{ data: { active: boolean } }> {
    return this.setProviderMember(supplierId, operatorId, input, options);
  }

  /** Platform directory; configuration counts include retained disabled configurations. */
  listProviderBusinesses(options?: RequestOptions): Promise<{ data: ProviderBusiness[] }> {
    return this.request('/admin/providers', undefined, options);
  }
  listSupplierBusinesses(options?: RequestOptions): Promise<{ data: SupplierBusiness[] }> {
    return this.listProviderBusinesses(options);
  }

  /** Create a business identity; this does not qualify supply or publish an offer. */
  createProviderBusiness(input: string | ProviderBusinessCreate, options?: RequestOptions): Promise<{ data: { id: string; slug: string } }> {
    return this.request('/admin/providers', typeof input === 'string' ? { name: input } : input, options);
  }
  createSupplierBusiness(input: string | ProviderBusinessCreate, options?: RequestOptions): Promise<{ data: { id: string; slug: string } }> {
    return this.createProviderBusiness(input, options);
  }

  /** Only an unconfigured Provider can be removed; dependent configurations/offers/memberships return 409. */
  deleteProviderBusiness(providerId: string, options?: RequestOptions): Promise<{ data: { deleted: true } }> {
    return this.request(`/admin/providers/${uuid(providerId)}`, undefined, options, 'DELETE');
  }
  deleteSupplierBusiness(supplierId: string, options?: RequestOptions): Promise<{ data: { deleted: true } }> {
    return this.deleteProviderBusiness(supplierId, options);
  }

  /** Platform administration only; metadata contains no credentials or procurement prices. */
  getProviderProfile(providerId: string, options?: RequestOptions): Promise<{ data: ProviderProfile }> {
    return this.request(`/admin/providers/${uuid(providerId)}`, undefined, options);
  }
  /** Platform-only Provider integration default, independent of inference formats. */
  /** Supported service implementations, separate from wire formats and saved connections. */
  listProviderPresets(options?: RequestOptions): Promise<{data: ProviderServiceDescriptor[]}> {
    return this.request('/admin/providers/presets', undefined, options);
  }
  getProviderPriceSource(providerId:string, options?:RequestOptions):Promise<ProviderPriceSource> {
    return this.request(`/admin/providers/${uuid(providerId)}/prices`, undefined, options);
  }
  updateProviderPriceSource(providerId:string, change:ProviderPriceChange, options?:RequestOptions):Promise<ProviderPriceSource> {
    return this.request(`/admin/providers/${uuid(providerId)}/prices`, change, options, 'POST');
  }
  /** Advertised evidence only. Partial ratios are not a monetary quote or customer tariff. */
  discoverProviderPricing(providerId: string, options?: RequestOptions): Promise<{data: ProviderPriceEvidence; integration: ProviderIntegration}> {
    return this.request(`/admin/providers/${uuid(providerId)}/pricing`, undefined, options);
  }
  discoverProviderMetadata(providerId: string, credentialId: string, options?: RequestOptions): Promise<{data: ProviderCatalogModel[]; discovery: ProviderDiscovery; pricing?: ProviderPriceEvidence | null}> {
    return this.request(`/admin/providers/${uuid(providerId)}/metadata?credential=${uuid(credentialId)}`, undefined, options);
  }
  /** Explicit source refresh; persist the returned revision. No automatic write retry. */
  captureProviderPriceEvidence(providerId: string, options?: RequestOptions): Promise<{data:ProviderPriceVersion}> {
    return this.request(`/admin/providers/${uuid(providerId)}/pricing`, {}, options);
  }
  listProviderPriceHistory(providerId: string, query: {after?:string;limit?:number} = {}, options?:RequestOptions): Promise<{data:Array<{revision:string;adapter:string;status:string;source:string;captured_at_ms:number}>;next_after:string|null}> {
    const params=new URLSearchParams();
    if(query.after!==undefined){if(!/^[1-9][0-9]*$/.test(query.after))throw new TypeError('Invalid price cursor');params.set('after',query.after);}
    if(query.limit!==undefined){if(!Number.isInteger(query.limit)||query.limit<1||query.limit>50)throw new TypeError('Invalid price page size');params.set('limit',String(query.limit));}
    return this.request(`/admin/providers/${uuid(providerId)}/pricing/history${params.size ? '?'+params.toString() : ''}`,undefined,options);
  }
  getProviderPriceEvidence(providerId: string, revision: string, options?: RequestOptions): Promise<{data:ProviderPriceVersion}> {
    if(!/^[1-9][0-9]*$/.test(revision))throw new TypeError('Invalid price revision');
    return this.request(`/admin/providers/${uuid(providerId)}/pricing/${revision}`, undefined, options);
  }
  estimateProviderQuoteCost(providerId: string, input: {revision:string;model:string;quantities:Array<{meter:string;units:string;condition?:string}>}, options?: RequestOptions): Promise<{data:ProviderCostEstimate;quote_revision:string;adapter:string}> {
    return this.request(`/admin/providers/${uuid(providerId)}/estimate`, input, options);
  }
  getProviderIntegration(providerId: string, options?: RequestOptions): Promise<{ data: ProviderIntegration }> {
    return this.request(`/admin/providers/${uuid(providerId)}/integration`, undefined, options);
  }
  /** Platform-only configuration. Does not enable Credits or change existing balances. */
  getCustomerUnitConfiguration(options?: RequestOptions): Promise<{ data: CustomerUnitConfiguration }> {
    return this.request('/admin/units', undefined, options);
  }
  getCustomerUnitModePreview(target: 'currency' | 'credits', options?: RequestOptions): Promise<{ data: CustomerUnitModePreview }> {
    if (!['currency', 'credits'].includes(target)) throw new TypeError('Choose currency or credits');
    return this.request(`/admin/units/mode?${new URLSearchParams({target})}`, undefined, options);
  }
  prepareCustomerUnitMode(input: CustomerUnitModePreviewInput, options?: RequestOptions): Promise<{data: CustomerUnitSavedModePreview}> {
    if (!['currency', 'credits'].includes(input.target_mode)) throw new TypeError('Choose currency or credits');
    unitInteger(input.expected_revision); uuid(input.idempotency_key);
    return this.request('/admin/units/mode/previews', input, options, 'POST');
  }
  getSavedCustomerUnitModePreview(previewId: string, options?: RequestOptions): Promise<{data: CustomerUnitSavedModePreview}> {
    return this.request(`/admin/units/mode/previews/${uuid(previewId)}`, undefined, options);
  }
  publishCustomerUnitMode(input: {preview_id: string; expected_revision: string; idempotency_key: string}, options?: RequestOptions): Promise<{data: CustomerUnitModePublication}> {
    uuid(input.preview_id); uuid(input.idempotency_key); unitInteger(input.expected_revision);
    return this.request('/admin/units/mode', input, options, 'PUT');
  }
  getCustomerUnitBalance(organizationId: string, options?: RequestOptions): Promise<{ data: CustomerUnitBalance }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/units`, undefined, options);
  }
  refundCustomerUnitCharge(organizationId: string, attemptId: string, input: CustomerUnitRefundInput, options?: RequestOptions): Promise<{ data: CustomerUnitRefund }> {
    unitInteger(input.credit_atoms, true); uuid(input.idempotency_key);
    if (typeof input.reason !== 'string' || !input.reason.length || input.reason !== input.reason.trim()
      || [...input.reason].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(input.reason)) throw new TypeError('Use a trimmed refund reason');
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/charges/${uuid(attemptId)}/refunds`, input, options, 'POST');
  }
  previewCustomerUnitPurchaseReversal(organizationId: string, orderId: string, query: { creditAtoms?: string } = {}, options?: RequestOptions): Promise<{ data: CustomerUnitPurchaseReversalPreview }> {
    const params = new URLSearchParams();
    if (query.creditAtoms !== undefined) {
      unitInteger(query.creditAtoms, true);
      params.set('credit_atoms', query.creditAtoms);
    }
    const suffix = params.size ? `?${params}` : '';
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/purchases/${uuid(orderId)}/reversals${suffix}`, undefined, options);
  }
  reverseCustomerUnitPurchase(organizationId: string, orderId: string, input: CustomerUnitRefundInput, options?: RequestOptions): Promise<{ data: CustomerUnitPurchaseReversal }> {
    unitInteger(input.credit_atoms, true); uuid(input.idempotency_key);
    if (typeof input.reason !== 'string' || !input.reason.length || input.reason !== input.reason.trim()
      || [...input.reason].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(input.reason)) throw new TypeError('Use a trimmed reversal reason');
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/purchases/${uuid(orderId)}/reversals`, input, options, 'POST');
  }
  recordCustomerUnitPurchaseRefundReceipt(organizationId: string, orderId: string, reversalId: string, input: CustomerUnitPurchaseRefundReceiptInput, options?: RequestOptions): Promise<{ data: CustomerUnitPurchaseReversal }> {
    unitInteger(input.expected_revision, true); uuid(input.idempotency_key);
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/purchases/${uuid(orderId)}/reversals/${uuid(reversalId)}/receipt`, input, options, 'POST');
  }
  unfreezeFailedCustomerUnitPurchaseRefund(organizationId: string, orderId: string, reversalId: string, input: UnfreezeFailedPurchaseRefundInput, options?: RequestOptions): Promise<{ data: CustomerUnitPurchaseReversal }> {
    unitInteger(input.expected_revision, true); uuid(input.idempotency_key);
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/purchases/${uuid(orderId)}/reversals/${uuid(reversalId)}/unfreeze`, input, options, 'POST');
  }
  getCustomerUnitTextTariff(model: string, options?: RequestOptions): Promise<{ data: CustomerUnitTextTariff }> {
    if (!model || model !== model.trim() || [...model].length > 200 || /[\u0000-\u001f\u007f-\u009f]/.test(model)) throw new TypeError('Use a nonempty model alias');
    return this.request(`/admin/units/tariffs?${new URLSearchParams({model})}`, undefined, options);
  }
  publishCustomerUnitTextTariff(input: CustomerUnitTextTariffInput, options?: RequestOptions): Promise<{ data: CustomerUnitTextTariff }> {
    unitInteger(input.definition_revision, true); unitInteger(input.expected_revision); uuid(input.idempotency_key);
    const price = input.price;
    for (const value of [price.prompt_rate, price.completion_rate, price.request_fee_atoms, price.minimum_charge_atoms]) retailInteger(value, 1000000000000000n);
    for (const value of [price.cached_prompt_rate, price.cache_write_prompt_rate, price.reasoning_completion_rate]) if (value != null) retailInteger(value, 1000000000000000n);
    if (!Array.isArray(price.context_tiers) || price.context_tiers.length > 32) throw new TypeError('Use at most 32 context tiers');
    for (const tier of price.context_tiers) {
      unitInteger(tier.minimum_input_tokens, true);
      for (const value of [tier.prompt_rate, tier.completion_rate]) retailInteger(value, 1000000000000000n);
      for (const value of [tier.cached_prompt_rate, tier.cache_write_prompt_rate, tier.reasoning_completion_rate]) if (value != null) retailInteger(value, 1000000000000000n);
    }
    return this.request('/admin/units/tariffs', input, options, 'POST');
  }
  listCustomerUnitMediaTariffs(model?: string, options?: RequestOptions): Promise<{ data: CustomerUnitMediaTariff[] }> {
    const params = new URLSearchParams();
    if (model !== undefined) {
      if (!model || model !== model.trim() || [...model].length > 200 || /[\u0000-\u001f\u007f-\u009f]/.test(model)) throw new TypeError('Use a nonempty model alias');
      params.set('model', model);
    }
    const suffix = params.size ? `?${params}` : '';
    return this.request(`/admin/units/media/tariffs${suffix}`, undefined, options);
  }
  publishCustomerUnitMediaTariff(input: CustomerUnitMediaTariffInput, options?: RequestOptions): Promise<{ data: CustomerUnitMediaTariff }> {
    if (!input.model_alias || input.model_alias !== input.model_alias.trim() || [...input.model_alias].length > 200 || /[\u0000-\u001f\u007f-\u009f]/.test(input.model_alias)) throw new TypeError('Use a nonempty model alias');
    unitInteger(input.definition_revision, true); unitInteger(input.expected_revision); uuid(input.idempotency_key);
    const price = input.price;
    if (!price?.dimensions || price.dimensions.model !== input.model_alias || !price.dimensions.channel || !price.dimensions.resolution || typeof price.dimensions.reference_video !== 'boolean') {
      throw new TypeError('Media tariff dimensions must match model_alias and declare channel, resolution and reference_video');
    }
    if (price.meter !== 'video_tokens') throw new TypeError('Credits media tariffs require video_tokens meter');
    retailInteger(price.amount_atoms, 1000000000000000n);
    for (const quantity of [price.per_quantity, price.minimum_quantity]) {
      unitInteger(quantity?.numerator);
      unitInteger(quantity?.denominator, true);
    }
    if (BigInt(price.per_quantity.numerator) === 0n) throw new TypeError('Price unit quantity must be positive');
    if (!['Down', 'Up', 'HalfEven'].includes(price.rounding)) throw new TypeError('Invalid rounding mode');
    return this.request('/admin/units/media/tariffs', input, options, 'POST');
  }
  issueCustomerUnitGrant(organizationId: string, input: CustomerUnitGrantInput, options?: RequestOptions): Promise<{ data: CustomerUnitGrant }> {
    unitInteger(input.definition_revision, true); unitInteger(input.credit_atoms, true); uuid(input.idempotency_key);
    if (!['promotional', 'simulated'].includes(input.provenance) || typeof input.reason !== 'string'
      || !input.reason.length || input.reason !== input.reason.trim() || [...input.reason].length > 500
      || /[\u0000-\u001f\u007f-\u009f]/.test(input.reason)) throw new TypeError('Choose a noncash provenance and a trimmed grant reason');
    if (input.expires_at_ms != null) {
      unitInteger(input.expires_at_ms, true);
      if (BigInt(input.expires_at_ms) > 253402300799000n) throw new TypeError('Choose a supported expiry date');
    }
    return this.request(`/organizations/${uuid(organizationId)}/billing/units/grants`, input, options, 'POST');
  }
  /** Platform-only exact purchase preview. Retried intent retains its original expiry. */
  prepareCustomerUnitQuote(organizationId: string, input: CustomerUnitQuoteInput, options?: RequestOptions): Promise<{ data: CustomerUnitQuote }> {
    unitInteger(input.rule_revision, true); unitInteger(input.payment_nanos, true); uuid(input.idempotency_key);
    return this.request(`/organizations/${uuid(organizationId)}/billing/quotes`, input, options, 'POST');
  }
  getCustomerUnitQuote(organizationId: string, quoteId: string, options?: RequestOptions): Promise<{ data: CustomerUnitQuote }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/quotes/${uuid(quoteId)}`, undefined, options);
  }
  publishCustomerUnitDefinition(input: CustomerUnitDefinitionInput, options?: RequestOptions): Promise<{ data: CustomerUnitDefinition }> {
    unitInteger(input.expected_revision); uuid(input.idempotency_key);
    if (typeof input.name !== 'string' || !input.name.length || input.name !== input.name.trim()
      || [...input.name].length > 80 || /[\u0000-\u001f\u007f-\u009f]/.test(input.name)
      || !Number.isInteger(input.display_precision) || input.display_precision < 0 || input.display_precision > 9) {
      throw new TypeError('Use a trimmed unit name and a display precision from zero through nine');
    }
    return this.request('/admin/units/definitions', input, options, 'POST');
  }
  publishCustomerUnitPurchaseRule(input: CustomerUnitPurchaseRuleInput, options?: RequestOptions): Promise<{ data: CustomerUnitPurchaseRule }> {
    unitInteger(input.expected_revision); unitInteger(input.definition_revision, true);
    unitInteger(input.numerator, true); unitInteger(input.denominator, true); uuid(input.idempotency_key);
    if (!/^[A-Z]{3}$/.test(input.payment_currency)) throw new TypeError('Use an uppercase payment currency');
    return this.request('/admin/units/rules', input, options, 'POST');
  }
  setProviderIntegration(providerId: string, input: { integration_type: ProviderIntegrationType; expected_revision: number }, options?: RequestOptions): Promise<{ data: ProviderIntegration }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 0) throw new TypeError('Choose a nonnegative safe integer integration revision');
    return this.request(`/admin/providers/${uuid(providerId)}/integration`, input, options, 'PUT');
  }
  /** Null selection inherits the owning Provider default; no default means unspecified Custom. */
  getConnectionIntegration(connectionId: string, options?: RequestOptions): Promise<{ data: ProviderIntegration }> {
    return this.request(`/admin/providers/connections/${uuid(connectionId)}/integration`, undefined, options);
  }
  setConnectionIntegration(connectionId: string, input: { integration_type: ProviderIntegrationType | null; expected_revision: number }, options?: RequestOptions): Promise<{ data: ProviderIntegration }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 0) throw new TypeError('Choose a nonnegative safe integer integration revision');
    return this.request(`/admin/providers/connections/${uuid(connectionId)}/integration`, input, options, 'PUT');
  }
  getSupplierProfile(supplierId: string, options?: RequestOptions): Promise<{ data: SupplierProfile }> {
    return this.getProviderProfile(supplierId, options);
  }

  /** Empty strings clear optional metadata; omission/null preserves it. Retain the last read revision. */
  updateProviderProfile(providerId: string, input: ProviderProfileUpdate, options?: RequestOptions): Promise<{ data: ProviderProfile }> {
    if (input.expected_revision != null && (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1)) throw new TypeError('Choose a positive safe integer Provider profile revision');
    return this.request(`/admin/providers/${uuid(providerId)}`, input, options, 'PATCH');
  }
  updateSupplierProfile(supplierId: string, input: SupplierProfileUpdate, options?: RequestOptions): Promise<{ data: SupplierProfile }> {
    return this.updateProviderProfile(supplierId, input, options);
  }

  /** Read the current publication for diagnostics or an explicit static replacement. */
  getRoutingRegistryStatus(options?: RequestOptions): Promise<{ data: RoutingRegistryStatus }> {
    return this.request('/admin/routing/registry', undefined, options);
  }

  private readonly token: string;
  private readonly base: string;
  private readonly apiBase: string;
  private readonly v1Base: string;
  private readonly requestFetch: typeof globalThis.fetch;

  /** A bounded directory page. Keep credentials fixed while following next_cursor. */
  listWorkspacesPage(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: Workspace[]; next_cursor: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 1000) throw new RangeError('Workspace page limit must be between 1 and 1000');
      query.set('limit', String(page.limit));
    }
    return this.request(`/workspaces?${query}`, undefined, options);
  }

  /** Traverse the complete authorized directory; errors never return a partial result. */
  async listWorkspaces(options?: RequestOptions): Promise<{ data: Workspace[] }> {
    const data: Workspace[] = [];
    for await (const workspace of this.iterateWorkspaces({}, options)) data.push(workspace);
    return { data };
  }

  /** Iterate the live directory. Errors propagate; stale cursors are never silently restarted. */
  iterateWorkspaces(query: { after?: string; limit?: number } = {}, options: RequestOptions = {}): AsyncGenerator<Workspace> {
    return iterateCursorItems(async after => {
      const page = await this.listWorkspacesPage({ ...query, after }, options);
      return { data: page.data, nextCursor: page.next_cursor };
    }, query.after, options.signal);
  }

  /** Read a scoped page; a missing or foreign cursor returns 409. */
  listCompaniesPage(page: CompanyPageOptions = {}, options?: RequestOptions): Promise<CompanyPage> {
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 1000) throw new RangeError('Company page limit must be between 1 and 1000');
      query.set('limit', String(page.limit));
    }
    return this.request(`/organizations?${query}`, undefined, options);
  }

  /** Traverse every authorized page; never return partial results after an error. */
  async listCompanies(options?: RequestOptions): Promise<{ data: CompanyMetadata[] }> {
    const data: CompanyMetadata[] = [];
    let after: string | undefined;
    do {
      const page = await this.listCompaniesPage({ after }, options);
      data.push(...page.data);
      after = page.next_cursor ?? undefined;
    } while (after);
    return { data };
  }

  /** Atomic company/account creation; retain idempotencyKey on uncertain responses. */
  createCompany(input: CompanyCreationInput, options?: CompanyCreateOptions): Promise<CreatedCompany> {
    return this.request('/organizations', input, options, 'POST');
  }

  /** Atomically onboard a customer account, Default workspace, optional owner sign-in or one-time self-set-password setup link, and optional trial credit in one transaction. */
  onboardPlatformCustomer(input: PlatformCustomerOnboardingInput, options?: CompanyCreateOptions): Promise<{ data: OnboardedPlatformCustomer }> {
    return this.apiRequest('/admin/customers', input, options, 'POST');
  }

  /** Pre-check whether an owner email is available before submitting customer onboarding. */
  checkCustomerEmailAvailability(email: string, options?: RequestOptions): Promise<{ data: { email: string; available: boolean } }> {
    return this.apiRequest(`/admin/customers/availability?email=${encodeURIComponent(email)}`, undefined, options, 'GET');
  }

  /** Suspend or reactivate a customer organization while preserving financial history and in-flight settlements. */
  setPlatformCustomerStatus(
    customer: string,
    input: { active: boolean; reason?: string | null },
    options?: RequestOptions,
  ): Promise<{ data: PlatformCustomerStatusResult }> {
    return this.apiRequest(`/admin/customers/${encodeURIComponent(customer)}/status`, input, options, 'PUT');
  }

  /** Read Platform Admin overview snapshot (deduplicated today's requests, recent evidence, pending decisions). */
  getPlatformOverview(query: { timezone?: string } = {}, options?: RequestOptions): Promise<{ data: Record<string, unknown> }> {
    const suffix = query.timezone ? `?timezone=${encodeURIComponent(query.timezone)}` : '';
    return this.apiRequest(`/admin/overview${suffix}`, undefined, options);
  }

  /** List deduplicated customer requests across all workspaces as Platform Administrator (no message content or raw UUIDs). */
  listAdminRequests(
    query: { workspace?: string; customer?: string; outcome?: string; model?: string; before?: string; limit?: number } = {},
    options?: RequestOptions,
  ): Promise<{ summary: Record<string, unknown>; workspaces: Array<Record<string, unknown>>; data: Array<Record<string, unknown>>; next_before: string | null }> {
    const params = new URLSearchParams();
    if (query.workspace) params.set('workspace', query.workspace);
    if (query.customer) params.set('customer', query.customer);
    if (query.outcome) params.set('outcome', query.outcome);
    if (query.model) params.set('model', query.model);
    if (query.before) params.set('before', query.before);
    if (query.limit !== undefined) params.set('limit', String(query.limit));
    const suffix = params.toString() ? `?${params.toString()}` : '';
    return this.apiRequest(`/admin/requests${suffix}`, undefined, options);
  }

  /** Read routing, token, customer billing, and provider payable evidence by public run reference (e.g. run-1). */
  getAdminRequestEvidence(reference: string, options?: RequestOptions): Promise<{ data: Record<string, unknown> }> {
    return this.apiRequest(`/admin/requests/${encodeURIComponent(reference)}`, undefined, options);
  }

  /** Read a customer workspace's spending limits as Platform Administrator without workspace membership impersonation. */
  adminListWorkspaceSpendingLimits(
    workspaceId: string,
    options?: RequestOptions & { timezone?: string },
  ): Promise<{ data: WorkspaceSpendingAccount[] }> {
    const query = options?.timezone ? `?timezone=${encodeURIComponent(options.timezone)}` : '';
    return this.apiRequest(`/admin/workspaces/${uuid(workspaceId)}/limits${query}`, undefined, options);
  }

  /** Set a customer workspace's cumulative and/or monthly spending limit as Platform Administrator guarded by expected_revision. */
  adminSetWorkspaceSpendingLimit(
    workspaceId: string,
    currency: string,
    input: { limit_nanos?: string; monthly_limit_nanos?: string; monthly_timezone?: string; expected_revision: string },
    options?: RequestOptions,
  ): Promise<{ data: { revision: string } }> {
    return this.apiRequest(`/admin/workspaces/${uuid(workspaceId)}/limits/${encodeURIComponent(currency)}`, input, options, 'PUT');
  }

  /** Suspend or reactivate an individual workspace independently without affecting sibling workspaces. */
  setWorkspaceStatus(
    workspace: string,
    input: { active: boolean; reason?: string | null },
    options?: RequestOptions,
  ): Promise<{ data: WorkspaceStatusResult }> {
    return this.apiRequest(`/workspaces/${encodeURIComponent(workspace)}/status`, input, options, 'PUT');
  }

  /** Rename an organization while preserving its immutable slug and UUID. */
  renameCompany(organizationId: string, name: string, options?: RequestOptions): Promise<CompanyMetadata> {
    return this.request(`/organizations/${uuid(organizationId)}`, { name }, options, 'PATCH');
  }

  /** Switch the active organization for the current authenticated member session by UUID or slug. */
  switchSessionOrganization(organization: string, options?: RequestOptions): Promise<{ data: unknown }> {
    return this.request('/session/organization', { organization }, options, 'PUT');
  }

  /** Link an issued member access token to the signed-in account and switch to that organization. */
  claimSessionMembership(token: string, options?: RequestOptions): Promise<{ data: unknown }> {
    return this.request('/session/memberships', { token }, options, 'POST');
  }

  /** Read the installation-wide currency; null means setup is incomplete. */
  getPlatformCurrency(options?: RequestOptions): Promise<{data: {currency: string | null}}> {
    return this.apiRequest('/admin/currency', undefined, options);
  }
  configurePlatformCurrency(currency: string, options?: RequestOptions): Promise<{data: {currency: string}}> {
    return this.apiRequest('/admin/currency', {currency}, options, 'PUT');
  }

  /** Use options.idempotencyKey for safe replay and pass organizationId for an existing company. */
  createWorkspace(input: WorkspaceInput, options?: WorkspaceCreateOptions): Promise<Workspace> {
    return this.request('/workspaces', {
      name: input.name,
      ...(input.slug === undefined ? {} : {slug:input.slug}),
      ...(input.spending_limit === undefined ? {} : {spending_limit:input.spending_limit}),
      organization_id: input.organization_id == null ? input.organization_id : uuid(input.organization_id),
    }, options, 'POST');
  }

  /** Renaming preserves the backend-assigned routing reference. */
  /** Workspace-id alias; the legacy company/workspace method remains available. */
  renameWorkspaceById(workspaceId: string, name: string, options?: RequestOptions): Promise<{ id: string; name: string }> {
    return this.request(`/workspaces/${uuid(workspaceId)}`, { name }, options, 'PATCH');
  }

  /** Deletes only an empty workspace under the existing company-owner restrictions. */
  deleteWorkspaceById(workspaceId: string, options?: RequestOptions): Promise<void> {
    return this.request(`/workspaces/${uuid(workspaceId)}`, undefined, options, 'DELETE');
  }

  /** Accept workspace IDs for current callers and scoped legacy references for compatibility. */
  renameWorkspace(scope: TenantScope | string, name: string, options?: RequestOptions): Promise<{ id: string; name: string }> {
    if (typeof scope === 'string') return this.renameWorkspaceById(scope, name, options);
    return this.request(`/workspaces/${uuid(scope.projectId)}`, { name }, options, 'PATCH');
  }

  /** Only eligible empty workspaces may be deleted; existing business data is protected. */
  deleteWorkspace(scope: TenantScope | string, options?: RequestOptions): Promise<void> {
    if (typeof scope === 'string') return this.deleteWorkspaceById(scope, options);
    return this.request(`/workspaces/${uuid(scope.projectId)}`, undefined, options, 'DELETE');
  }

  /** Exact persisted workspace UUID or slug lookup; missing and out-of-scope workspaces both return 404. */
  resolveWorkspaceRoute(routeSlug: string, options?: RequestOptions): Promise<WorkspaceRoute> {
    if (typeof routeSlug !== 'string' || !routeSlug.trim() || routeSlug !== routeSlug.trim() || routeSlug === '.' || routeSlug.includes('..') || /[/?#\\\x00-\x1f\x7f]/.test(routeSlug)) {
      throw new TypeError('Provide a valid workspace route slug');
    }
    return this.request(`/workspaces/${encodeURIComponent(routeSlug)}`, undefined, options);
  }

  /** Read customer-facing balance summary for the active or selected organization. */
  getCredits(organizationId?: string, options?: RequestOptions): Promise<{ data: CustomerBalance[] }> {
    const query = organizationId ? `?organization_id=${encodeURIComponent(uuid(organizationId))}` : '';
    return this.request(`/credits${query}`, undefined, options);
  }

  /** Complete active Provider grants for the signed-in operator; installation sessions return an empty list. */
  listProviderMemberships(options?: RequestOptions): Promise<{ data: ProviderMembership[] }> {
    return this.request('/admin/providers/memberships', undefined, options);
  }
  listSupplierMemberships(options?: RequestOptions): Promise<{ data: SupplierMembership[] }> {
    return this.listProviderMemberships(options);
  }

  /** Platform-only committed recovery progress; null fields mean no recorded worker step. */
  getFinancialRecoveryDiagnostics(options?: RequestOptions): Promise<FinancialRecoveryDiagnostics> {
    return this.request('/admin/finance/recovery', undefined, options);
  }

  /** Platform administrator inventory; does not imply merchant activation or enabled checkout. */
  listPaymentIntegrations(options?: RequestOptions): Promise<{ data: PaymentIntegration[] }> {
    return this.request('/admin/payments/integrations', undefined, options);
  }

  /** Platform administrator read. Public display settings also exist at GET /api/v1/public/branding. */
  getPlatformEPayConfiguration(options?: RequestOptions): Promise<{ data: EPayConfiguration }> {
    return this.request('/admin/payments/epay', undefined, options);
  }

  /** Revision checked; no implicit retry or merchant activation claim. */
  savePlatformEPayConfiguration(input: EPayConfigurationInput, options?: RequestOptions): Promise<{ data: EPayConfiguration }> {
    return this.request('/admin/payments/epay', input, options, 'PUT');
  }

  /** Platform administrator read of offline bank transfer details. */
  getBankPaymentDetails(options?: RequestOptions): Promise<{ data: PlatformBankPaymentDetailsState }> {
    return this.apiRequest('/admin/payments/bank', undefined, options);
  }

  /** Revision-checked update or clearing (details: null) of offline bank transfer details. */
  saveBankPaymentDetails(
    input: PlatformBankPaymentDetailsInput,
    options?: RequestOptions,
  ): Promise<{ data: PlatformBankPaymentDetailsState }> {
    if (!/^(0|[1-9][0-9]*)$/.test(input.revision)) {
      throw new TypeError('Provide the current bank payment details revision');
    }
    return this.apiRequest('/admin/payments/bank', input, options, 'PUT');
  }

  /** Read customer-facing bank transfer instructions and per-organization payment memo. */
  getCustomerBankPaymentDetails(
    organizationId: string,
    options?: RequestOptions,
  ): Promise<{ data: CustomerBankPaymentDetails | null }> {
    return this.apiRequest(`/organizations/${uuid(organizationId)}/billing/bank`, undefined, options);
  }

  /** Platform-only durable operation metadata. Reads never modify configuration. */
  listPlatformAuditEvents(query: PlatformAuditQuery = {}, options?: RequestOptions): Promise<PlatformAuditPage> {
    return this.request('/admin/audit' + platformAuditQuery(query), undefined, options);
  }

  /** Saved Chat/Video timelines. Category is always explicit on the wire; never dispatches inference. */
  sessions(workspace: string) {
    return createGenerationsSessionsClient(
      <T>(path: string, body?: unknown, options?: RequestOptions, method?: string) => this.apiRequest<T>(path, body, options, method),
      uuid(workspace),
    );
  }

  /** Compatibility facade for saved timelines, tasks and artifacts. Prefer sessions(workspace) for timelines. */
  generations(scope: TenantScope | WorkspaceScope) {
    const captures = createGenerationArtifactCaptureClient(
      <T>(path: string, method: 'GET' | 'POST', body: GenerationArtifactCaptureInput | undefined, options?: RequestOptions) => this.apiRequest<T>(path, body, options, method),
      workspaceId(scope),
    );
    const actions = createGenerationTaskActionsClient(
      <T>(path: string, method: 'POST', body: undefined, options?: RequestOptions) => this.apiRequest<T>(path, body, options, method),
      (path, method, body, options) => this.raw(path, body, options ?? {}, method, 'video/mp4,video/webm,image/png,image/jpeg', this.apiBase),
      workspaceId(scope),
    );
    const inventory = createGenerationsInventoryClient(
      <T>(path: string, method: 'GET', body: undefined, options?: RequestOptions) => this.apiRequest<T>(path, body, options, method),
      (path, options) => assetBinaryRequest(this.requestFetch, this.apiBase, this.token, path, options ?? {}),
    );
    const diagnostics = createGenerationTaskDiagnosticsClient(
      <T>(path: string, body: undefined, options?: RequestOptions) => this.apiRequest<T>(path, body, options),
      workspaceId(scope),
    );
    return {
      sessions: this.sessions(workspaceId(scope)),
      tasks: {
        diagnostics: diagnostics.retrieve,
        ...actions,
        list: (query?: GenerationInventoryQuery, options?: RequestOptions) => inventory.tasks.list(workspaceId(scope), query, options),
        retrieve: (task: string, options?: RequestOptions) => inventory.tasks.retrieve(workspaceId(scope), task, options),
      },
      artifacts: {
        ...captures,
        list: (query?: GenerationInventoryQuery, options?: RequestOptions) => inventory.artifacts.list(workspaceId(scope), query, options),
        retrieve: (task: string, kind: GenerationArtifactKind, options?: RequestOptions) => inventory.artifacts.retrieve(workspaceId(scope), task, kind, options),
        content: (task: string, kind: GenerationArtifactKind, options?: RequestOptions) => inventory.artifacts.content(workspaceId(scope), task, kind, options),
      },
    };
  }

  /** Platform only. A private draft may be newer than the published revision. */
  getServicePolicies(options?: RequestOptions): Promise<ServicePolicyConfiguration> {
    return this.request('/admin/policies', undefined, options);
  }

  /** Publishing confirms this edition and the operator details for public display. */
  saveServicePolicies(current: Pick<ServicePolicyConfiguration['data'], 'revision' | 'edition'>,
    settings: ServicePolicySettings, action: ServicePolicyAction, options?: RequestOptions,
  ): Promise<ServicePolicyConfiguration> {
    return this.request('/admin/policies', {
      expected_revision: current.revision, edition: current.edition, action, settings,
    }, options, 'PUT');
  }

  getBranding(options?: RequestOptions): Promise<BrandingConfiguration> {
    return this.request('/admin/branding', undefined, options);
  }

  /** Read Limited Preview registration policy (platform administration). */
  getRegistrationPolicy(options?: RequestOptions): Promise<{ data: PlatformRegistrationPolicy }> {
    return this.apiRequest('/admin/registration', undefined, options);
  }

  /** Switch registration policy between disabled, Limited Preview approval, and open self-serve (platform administration). */
  saveRegistrationPolicy(
    input: { mode: import('./auth.js').RegistrationMode; expected_revision: string },
    options?: RequestOptions,
  ): Promise<{ data: PlatformRegistrationPolicy }> {
    if (!/^[1-9][0-9]*$/.test(input.expected_revision)) throw new TypeError('Provide the current registration policy revision');
    if (input.mode !== 'disabled' && input.mode !== 'approval_required' && input.mode !== 'open') {
      throw new TypeError('Choose disabled, approval_required, or open registration mode');
    }
    return this.apiRequest('/admin/registration', input, options, 'PUT');
  }

  /** List Limited Preview registration requests (platform administration). */
  listRegistrations(query: PlatformRegistrationQuery = {}, options?: RequestOptions): Promise<PlatformRegistrationQueuePage> {
    const params = new URLSearchParams();
    if (query.status !== undefined) {
      if (!['pending', 'approved', 'rejected'].includes(query.status)) throw new TypeError('Choose pending, approved, or rejected status');
      params.set('status', query.status);
    }
    if (query.cursor !== undefined) params.set('cursor', uuid(query.cursor));
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Registration limit must be between 1 and 100');
      params.set('limit', String(query.limit));
    }
    const suffix = params.size ? `?${params}` : '';
    return this.apiRequest(`/admin/registrations${suffix}`, undefined, options);
  }

  /** Atomically approve a pending Limited Preview registration and provision workspace owner access. */
  approveRegistration(
    registrationId: string,
    input: { expected_revision: string; organization_name?: string; workspace_name?: string; note?: string },
    options?: RequestOptions,
  ): Promise<{ data: RegistrationRequestRecord; notification_sent?: boolean }> {
    if (!/^[1-9][0-9]*$/.test(input.expected_revision)) throw new TypeError('Provide the current registration revision');
    return this.apiRequest(`/admin/registrations/${uuid(registrationId)}/approve`, input, options, 'POST');
  }

  /** Reject a pending Limited Preview registration without provisioning an account. A non-empty note explaining the rejection reason is required. */
  rejectRegistration(
    registrationId: string,
    input: { expected_revision: string; note: string },
    options?: RequestOptions,
  ): Promise<{ data: RegistrationRequestRecord; notification_sent?: boolean }> {
    if (!/^[1-9][0-9]*$/.test(input.expected_revision)) throw new TypeError('Provide the current registration revision');
    if (typeof input.note !== 'string' || !input.note.trim()) throw new TypeError('Provide a non-empty rejection reason note');
    return this.apiRequest(`/admin/registrations/${uuid(registrationId)}/reject`, input, options, 'POST');
  }

  /** Revision-checked save. Empty palettes inherit Niu theme defaults. */
  saveBranding(expectedRevision: string, settings: BrandingSettings, options?: RequestOptions): Promise<BrandingConfiguration> {
    if (!/^(0|[1-9][0-9]*)$/.test(expectedRevision) || BigInt(expectedRevision) > 9223372036854775807n) throw new TypeError('A canonical branding revision is required');
    return this.request('/admin/branding', { expected_revision: expectedRevision, settings: {
      display_name: settings.display_name, default_appearance: settings.default_appearance,
      logo_data_url: settings.logo_data_url, favicon_data_url: settings.favicon_data_url,
      light: settings.light, dark: settings.dark,
    } }, options, 'PUT');
  }

  private videoIntentPath(scope: TenantScope | WorkspaceScope, intentId?: string): string {
    return `/workspaces/${workspaceId(scope)}/video/intents${intentId === undefined ? '' : `/${uuid(intentId)}`}`;
  }

  /** Actor-owned metadata only; retained request content requires retrieve permission. */
  listVideoIntents(scope: TenantScope | WorkspaceScope, query: VideoJobHistoryQuery = {}, options?: RequestOptions): Promise<VideoIntentIndex> {
    if (query.limit !== undefined && (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100)) throw new TypeError('Video intent limit must be an integer from 1 to 100');
    const parameters = new URLSearchParams();
    if (query.before !== undefined) parameters.set('before', uuid(query.before));
    if (query.limit !== undefined) parameters.set('limit', String(query.limit));
    return this.apiRequest(`${this.videoIntentPath(scope)}${parameters.size ? `?${parameters}` : ''}`, undefined, options);
  }

  /** Persist an immutable request under a fresh client UUID. Does not generate or reserve funds. */
  saveVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, keyId: string, request: VideoIntentRequest, options?: RequestOptions): Promise<{ data: VideoSubmissionIntent }> {
    return this.apiRequest(this.videoIntentPath(scope, intentId), { key_id: uuid(keyId), request }, options, 'PUT');
  }

  /** Actor-owned historical read independent of inference key expiry/revocation.
   * Returned key IDs are context only; submission still checks current authority. */
  getVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, options?: RequestOptions): Promise<{ data: VideoSubmissionIntent }> {
    return this.apiRequest(/^input-[1-9][0-9]{0,18}$/.test(intentId) ? `${this.videoIntentPath(scope)}/${intentId}` : this.videoIntentPath(scope, intentId), undefined, options);
  }

  /** Explicit submission or replay. Never replace an uncertain submission with a fresh intent. */
  submitVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, expectedRevision: number, options?: RequestOptions): Promise<VideoJobState> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new TypeError('A positive safe integer intent revision is required');
    return this.apiRequest(`${this.videoIntentPath(scope, intentId)}/submit`, { expected_revision: expectedRevision }, options);
  }

  /** Erase retained input; does not cancel generation, delete the job, or refund charges. */
  deleteVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, expectedRevision: number, options?: RequestOptions): Promise<VideoIntentDeletion> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new TypeError('A positive safe integer intent revision is required');
    return this.apiRequest(this.videoIntentPath(scope, intentId), { expected_revision: expectedRevision }, options, 'DELETE');
  }

  /** Cancel a prepared native-material operation with current workspace Write access.
   * Independent of inference-key expiry or revocation; never dispatches or cancels
   * an operation whose upstream outcome is unknown.
   */
  cancelPreparedMediaOperation(scope: TenantScope, operationId: string, model: string, options?: RequestOptions): Promise<{ data: { status: 'not_sent' } }> {
    if (!model.trim()) throw new TypeError('A model is required');
    return this.request(`/workspaces/${uuid(scope.projectId)}/media/operations/${uuid(operationId)}/cancel${nativeCapabilityQuery(model)}`, undefined, options, 'POST');
  }

  /** Read saved native operations with current workspace Read access.
   * The original key may be expired or revoked. An optional saved group pins
   * its account binding; omitting it reads all saved accounts for this key/model.
   * This helper never dispatches, refreshes upstream state or restores key grants.
   */
  mediaOperationModels(scope: TenantScope, keyId: string, query: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: string[]; next_cursor: string | null }> {
    if (query.limit !== undefined && (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100)) throw new TypeError('History limit must be an integer from 1 to 100');
    if (query.after !== undefined && (!query.after.length || query.after.length > 512)) throw new TypeError('Invalid model cursor');
    const parameters = new URLSearchParams({ key_id: uuid(keyId) });
    if (query.after !== undefined) parameters.set('after', query.after);
    if (query.limit !== undefined) parameters.set('limit', String(query.limit));
    return this.request(`/workspaces/${uuid(scope.projectId)}/media/asset-operation-models?${parameters}`, undefined, options, 'GET');
  }

  /** Read exact saved key/model history without restoring inference authority. */
  mediaOperationHistory(scope: TenantScope, context: MediaOperationHistoryContext) {
    if (!context.model.trim()) throw new TypeError('A model is required');
    const path = `/workspaces/${uuid(scope.projectId)}/media/operations`;
    const parameters = new URLSearchParams({ key_id: uuid(context.keyId), model: context.model });
    if (context.contextGroupId !== undefined) parameters.set('context_group_id', uuid(context.contextGroupId));
    return {
      list: (query: MediaOperationHistoryQuery = {}, options?: RequestOptions): Promise<MediaAssetPage<MediaAssetOperation>> => {
        if (query.limit !== undefined && (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100)) throw new TypeError('History limit must be an integer from 1 to 100');
        const page = new URLSearchParams(parameters);
        if (query.limit !== undefined) page.set('limit', String(query.limit));
        if (query.after !== undefined) page.set('after', uuid(query.after));
        return this.request(`${path}?${page}`, undefined, options);
      },
      retrieve: (operationId: string, options?: RequestOptions): Promise<{ data: MediaAssetOperation }> =>
        this.request(`${path}/${uuid(operationId)}?${parameters}`, undefined, options),
      retrieveByIdempotency: (idempotencyKey: string, options?: RequestOptions): Promise<{ data: MediaAssetOperation }> =>
        this.request(`${path}/by-idempotency/${uuid(idempotencyKey)}?${parameters}`, undefined, options),
    };
  }

  /** Session-authenticated media with an explicit current key/account context. */
  dashboardMedia(scope: TenantScope, keyId: string) {
    uuid(scope.organizationId);
    uuid(scope.projectId);
    uuid(keyId);
    return createDashboardMediaClient(
      <T>(path: string, method: 'GET' | 'POST' | 'PATCH' | 'DELETE', body: unknown, options?: import('./media-assets.js').MediaAssetMutationOptions) => this.v1Request<T>(keyId, path, body, options, method),
      scope.organizationId, scope.projectId, keyId,
    );
  }

  private checkDashboardVideoScope(scope: TenantScope, keyId: string): string {
    uuid(scope.organizationId);
    uuid(scope.projectId);
    return uuid(keyId);
  }

  /** Uses the member session and current key grants via X-Niu-Key-Id; never requires the key secret. */
  listDashboardVideoJobs(scope: TenantScope, keyId: string, query: VideoJobHistoryQuery = {}, options?: RequestOptions): Promise<VideoJobHistory> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    if (query.limit !== undefined && (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100)) throw new TypeError('Video history limit must be an integer from 1 to 100');
    const parameters = new URLSearchParams();
    if (query.before !== undefined) parameters.set('before', uuid(query.before));
    if (query.limit !== undefined) parameters.set('limit', String(query.limit));
    return this.v1Request(key, `/video/jobs${parameters.size ? `?${parameters}` : ''}`, undefined, options);
  }

  listDashboardVideoModels(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<VideoModelList> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, '/video/models', undefined, options);
  }

  estimateDashboardVideo(scope: TenantScope, keyId: string, input: VideoCreateRequest, options?: RequestOptions): Promise<VideoEstimate> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, '/video/estimate', input, options);
  }

  createDashboardVideoJob(scope: TenantScope, keyId: string, input: VideoCreateRequest, options?: VideoCreateOptions): Promise<VideoJobState> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, '/video/jobs', input, options);
  }

  getDashboardVideoJob(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobState> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}`, undefined, options);
  }

  getDashboardVideoBilling(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobBilling> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/billing`, undefined, options);
  }

  /** Saved safe query receipts; no polling or financial mutation. */
  getDashboardVideoObservations(scope: TenantScope, keyId: string, jobId: string, query: VideoQueryObservationQuery = {}, options?: RequestOptions): Promise<VideoQueryObservationPage> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/observations${videoObservationQuery(query)}`, undefined, options);
  }

  getDashboardVideoTimings(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoTransportTimings> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/timings`, undefined, options);
  }

  /** May query the original Provider job; never resubmits generation. */
  refreshDashboardVideoJob(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobState> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/refresh`, {}, options);
  }

  getDashboardVideoResultsStatus(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoResultAvailability> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/results`, undefined, options);
  }

  getDashboardVideoResult(scope: TenantScope, keyId: string, jobId: string, kind: 'video' | 'last_frame', options: RequestOptions = {}): Promise<Response> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    if (!['video','last_frame'].includes(kind)) throw new TypeError('A video result kind is required');
    return this.v1Raw(key, `/video/jobs/${uuid(jobId)}/results/${kind}`, undefined, options, undefined, 'video/mp4,video/webm,image/png,image/jpeg');
  }

  /** Query the original task and deliver its current output once; never generates. */
  refreshDashboardVideoResult(scope: TenantScope, keyId: string, jobId: string, kind: 'video' | 'last_frame', options: RequestOptions = {}): Promise<Response> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    if (kind !== 'video' && kind !== 'last_frame') throw new TypeError('A video result kind is required');
    return this.v1Raw(key, `/video/jobs/${uuid(jobId)}/results/${kind}/refresh`, undefined, options, 'POST', 'video/mp4,video/webm,image/png,image/jpeg');
  }

  deleteDashboardVideoResults(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<{ deleted: true }> {
    const key = this.checkDashboardVideoScope(scope, keyId);
    return this.v1Request(key, `/video/jobs/${uuid(jobId)}/results`, undefined, options, 'DELETE');
  }

  /** Platform-only current-configuration traffic, independent of offers and earnings.
   * Range totals are independent of model pagination; pages are live snapshots.
   */
  getProviderConfigurationUsage(providerId: string, range: ProviderConfigurationUsageQuery, options?: RequestOptions): Promise<{ data: ProviderConfigurationUsage }> {
    if (!Number.isSafeInteger(range.from_ms) || !Number.isSafeInteger(range.to_ms) || range.from_ms < 0 || range.to_ms > 253402300799999 || range.to_ms <= range.from_ms || range.to_ms - range.from_ms > 90 * 86400000) throw new TypeError('Usage range must be positive and at most 90 days');
    const query = new URLSearchParams({ from_ms: String(range.from_ms), to_ms: String(range.to_ms) });
    if (range.limit !== undefined) {
      if (!Number.isInteger(range.limit) || range.limit < 1 || range.limit > 100) throw new TypeError('Usage page limit must be 1–100');
      query.set('limit', String(range.limit));
    }
    if (range.after !== undefined) {
      if (!range.after.length || new TextEncoder().encode(range.after).length > 256) throw new TypeError('Invalid model boundary');
      query.set('after', range.after);
    }
    return this.request(`/admin/providers/${uuid(providerId)}/configuration-usage?${query}`, undefined, options);
  }
  getSupplierConfigurationUsage(supplierId: string, range: SupplierConfigurationUsageQuery, options?: RequestOptions): Promise<{ data: SupplierConfigurationUsage }> {
    return this.getProviderConfigurationUsage(supplierId, range, options);
  }

  /** Current own-Provider rates, with explicit alias continuation; no customer identities. */
  listProviderOffersPage(providerId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ProviderOffer[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Offer page limit must be 1–100');
      query.set('limit', String(page.limit));
    }
    if (page.after !== undefined) {
      if (!page.after.length || [...page.after].length > 200) throw new TypeError('Invalid offer alias cursor');
      query.set('after', page.after);
    }
    return this.request(`/admin/providers/${uuid(providerId)}/offers?${query}`, undefined, options);
  }
  listSupplierOffersPage(supplierId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: SupplierOffer[]; next_after: string | null }> {
    return this.listProviderOffersPage(supplierId, page, options);
  }

  /** Traverse current offers; pages are not a frozen multi-request snapshot. */
  async listProviderOffers(providerId: string, options?: RequestOptions): Promise<ProviderOffer[]> {
    const offers: ProviderOffer[] = [];
    let after: string | undefined;
    do {
      const page = await this.listProviderOffersPage(providerId, { after }, options);
      offers.push(...page.data);
      if (page.next_after === null) return offers;
      if (page.next_after === after) throw new Error('Provider offer cursor did not advance');
      after = page.next_after;
    } while (true);
  }
  async listSupplierOffers(supplierId: string, options?: RequestOptions): Promise<SupplierOffer[]> {
    return this.listProviderOffers(supplierId, options);
  }

  /** Platform-administrator publication of a new immutable rate revision and clears prior qualification. */
  publishProviderRates(providerId: string, rates: ProviderRateInput, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    validateRates(rates);
    return this.request(`/admin/providers/${uuid(providerId)}/offers`, rates, options);
  }
  publishSupplierRates(supplierId: string, rates: SupplierRateInput, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    return this.publishProviderRates(supplierId, rates, options);
  }

  /** Platform administration or active membership in this Provider is required. */
  getProviderOfferRevision(providerId: string, offerId: string, revisionId: string, options?: RequestOptions): Promise<{ data: ProviderOfferRevision }> {
    return this.request(`/admin/providers/${uuid(providerId)}/offers/${uuid(offerId)}/revisions/${uuid(revisionId)}`, undefined, options);
  }
  getSupplierOfferRevision(supplierId: string, offerId: string, revisionId: string, options?: RequestOptions): Promise<{ data: SupplierOfferRevision }> {
    return this.getProviderOfferRevision(supplierId, offerId, revisionId, options);
  }

  /** Scoped procurement history; follow next_before until has_more is false. */
  listProviderOfferHistory(providerId: string, offerId: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<ProviderOfferHistory> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a history page size from 1 to 100');
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/providers/${uuid(providerId)}/offers/${uuid(offerId)}/revisions${query.size ? `?${query}` : ''}`, undefined, options);
  }
  listSupplierOfferHistory(supplierId: string, offerId: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<SupplierOfferHistory> {
    return this.listProviderOfferHistory(supplierId, offerId, page, options);
  }

  /** Platform-only usage and settlement summary without route qualification or request identities. */
  getProviderUsageSummary(providerId: string, days: 7 | 30 | 90 = 30, options?: RequestOptions): Promise<{ data: {
    id: string; name: string; days: number;
    balances: Array<{ currency: string; earned_nanos: string; unpaid_nanos: string; paid_nanos: string }>;
    consumption: Array<{ model_alias: string; currency: string; requests: string; prompt_tokens: string; completion_tokens: string; amount_nanos: string; unpaid_nanos: string }>;
    media_consumption: Array<Record<string, unknown>>;
    settlements: Array<{ id: string; currency: string; amount_nanos: string; payment_reference: string; created_at: string }>;
  } }> {
    if (![7, 30, 90].includes(days)) throw new TypeError('Choose 7, 30, or 90 days');
    return this.request(`/admin/providers/${uuid(providerId)}/administration?days=${days}&usage_only=true`, undefined, options);
  }

  /** Platform-only full earning history for settlement selection. IDs are never display labels. */
  listProviderEarnings(providerId: string, page: LedgerHistoryQuery = {}, options?: RequestOptions): Promise<ProviderEarningPage> {
    const query = ledgerHistoryQuery(page);
    return this.request(`/admin/providers/${uuid(providerId)}/earnings${query.size ? `?${query}` : ''}`, undefined, options);
  }
  listSupplierEarnings(supplierId: string, page: LedgerHistoryQuery = {}, options?: RequestOptions): Promise<SupplierEarningPage> {
    return this.listProviderEarnings(supplierId, page, options);
  }

  /** Read-only aggregate preview of the unpaid earnings a period settlement would include. */
  previewProviderSettlement(providerId: string, page: { currency: string; cutoff_ms: number; from_ms?: number }, options?: RequestOptions): Promise<{ data: ProviderSettlementPreview }> {
    const { currency, cutoff_ms, from_ms } = page;
    if (typeof currency !== 'string' || !/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use one uppercase ISO 4217 currency code');
    if (!Number.isInteger(cutoff_ms) || cutoff_ms < 0 || cutoff_ms > 253402300799999) throw new TypeError('Use a cutoff in Unix milliseconds within the supported range');
    const query = new URLSearchParams({ currency, cutoff_ms: String(cutoff_ms) });
    if (from_ms !== undefined) {
      if (!Number.isInteger(from_ms) || from_ms < 0 || from_ms >= cutoff_ms) throw new TypeError('Use a period start before the cutoff');
      query.set('from_ms', String(from_ms));
    }
    return this.request(`/admin/providers/${uuid(providerId)}/settlements/preview?${query}`, undefined, options);
  }
  previewSupplierSettlement(supplierId: string, page: { currency: string; cutoff_ms: number; from_ms?: number }, options?: RequestOptions): Promise<{ data: ProviderSettlementPreview }> {
    return this.previewProviderSettlement(supplierId, page, options);
  }

  /** Record confirmed external payment only; preserve the supplied key/reference/selection on retry. */
  recordProviderSettlement(providerId: string, input: ProviderSettlementInput, options?: RequestOptions): Promise<{ data: { id: string } }> {
    const reference = input.payment_reference;
    if (typeof reference !== 'string' || !reference.trim() || new TextEncoder().encode(reference).length > 200 || /[\x00-\x1f\x7f-\x9f]/.test(reference)) throw new TypeError('Use a nonblank payment reference of at most 200 UTF-8 bytes without control characters');
    const periodMode = input.currency !== undefined || input.cutoff_ms !== undefined || input.from_ms !== undefined;
    const attemptsMode = input.attempt_ids !== undefined;
    if (periodMode === attemptsMode) throw new TypeError('Send either attempt_ids or currency and cutoff_ms');
    if (attemptsMode) {
      if (!Array.isArray(input.attempt_ids) || input.attempt_ids.length < 1 || input.attempt_ids.length > 1000) throw new TypeError('Select 1 to 1000 earning entries');
      const entries = input.attempt_ids.map(value => uuid(value).toLowerCase());
      if (new Set(entries).size !== entries.length) throw new TypeError('Select each earning entry only once');
      return this.request(`/admin/providers/${uuid(providerId)}/settlements`, { idempotency_key: uuid(input.idempotency_key), payment_reference: reference, attempt_ids: entries }, options);
    }
    const { currency, cutoff_ms, from_ms, amount_nanos } = input;
    if (typeof currency !== 'string' || !/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use one uppercase ISO 4217 currency code');
    if (typeof cutoff_ms !== 'number' || !Number.isInteger(cutoff_ms) || cutoff_ms < 0 || cutoff_ms > 253402300799999) throw new TypeError('Use a cutoff in Unix milliseconds within the supported range');
    if (from_ms !== undefined && (!Number.isInteger(from_ms) || from_ms < 0 || from_ms >= cutoff_ms)) throw new TypeError('Use a period start before the cutoff');
    if (amount_nanos !== undefined && (typeof amount_nanos !== 'string' || !/^[1-9][0-9]*$/.test(amount_nanos))) throw new TypeError('Use a positive decimal integer string for amount_nanos');
    return this.request(`/admin/providers/${uuid(providerId)}/settlements`, {
      idempotency_key: uuid(input.idempotency_key),
      payment_reference: reference,
      currency,
      ...(from_ms !== undefined ? { from_ms } : {}),
      cutoff_ms,
      ...(amount_nanos !== undefined ? { amount_nanos } : {}),
    }, options);
  }
  recordSupplierSettlement(supplierId: string, input: SupplierSettlementInput, options?: RequestOptions): Promise<{ data: { id: string } }> {
    return this.recordProviderSettlement(supplierId, input, options);
  }

  /** All-time Provider payment history; keep filters fixed while following next_cursor. */
  listProviderSettlements(providerId: string, page: ProviderSettlementQuery = {}, options?: RequestOptions): Promise<ProviderSettlementPage> {
    const query = ledgerHistoryQuery(page);
    return this.request(`/admin/providers/${uuid(providerId)}/settlements${query.size ? `?${query}` : ''}`, undefined, options);
  }
  listSupplierSettlements(supplierId: string, page: SupplierSettlementQuery = {}, options?: RequestOptions): Promise<SupplierSettlementPage> {
    return this.listProviderSettlements(supplierId, page, options);
  }

  /** Requires Provider owner/admin or installation access; resuming still requires a current authorization. */
  setProviderOfferActive(providerId: string, offerId: string, active: boolean, options?: RequestOptions): Promise<{data: {active: boolean}}> {
    if (typeof active !== 'boolean') throw new TypeError('Offer active state must be boolean');
    return this.request(`/admin/providers/${uuid(providerId)}/offers/${uuid(offerId)}`, {active}, options, 'PATCH');
  }
  /** Atomically authorize and enable the exact current offer revision. */
  authorizeProviderOffer(providerId: string, offerId: string, rateRevision: string, options?: RequestOptions): Promise<{data: {active: boolean; authorization_id: string}}> {
    return this.request(`/admin/providers/${uuid(providerId)}/offers/${uuid(offerId)}/authorization`, {rate_revision:uuid(rateRevision)}, options, 'PUT');
  }
  /** Revoke one exact authorization; a different current authorization is unaffected. */
  revokeProviderOfferAuthorization(providerId: string, offerId: string, authorizationId: string, options?: RequestOptions): Promise<{data: {revoked: boolean}}> {
    return this.request(`/admin/providers/${uuid(providerId)}/offers/${uuid(offerId)}/authorization/${uuid(authorizationId)}`, undefined, options, 'DELETE');
  }
  setSupplierOfferActive(supplierId: string, offerId: string, active: boolean, options?: RequestOptions): Promise<{data: {active: boolean}}> {
    return this.setProviderOfferActive(supplierId, offerId, active, options);
  }

  private resolveWorkspaceId(scope: TenantScope | string): string {
    return typeof scope === 'string' ? uuid(scope) : (uuid(scope.organizationId), uuid(scope.projectId));
  }

  /** Resolve a readable key link in one workspace. The response never contains a secret. */
  lookupWorkspaceKey(scope: TenantScope | string, reference: string, options?: RequestOptions): Promise<{ data: WorkspaceKeyDetail | null }> {
    if (typeof reference !== 'string' || reference.length > 48) throw new TypeError('Use a workspace key slug');
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/lookup/${reviewSlug(reference)}`, undefined, options);
  }

  /** Retrieve one workspace API key with its unified limits and 60s usage window. */
  getWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<WorkspaceKeyDetail> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/${uuid(keyId)}`, undefined, options);
  }

  /** Workspace owner/admin write access. Requires an explicit finite or null lifetime. */
  createWorkspaceKey(scope: TenantScope | string, input: WorkspaceKeyCreateInput, options?: RequestOptions): Promise<IssuedWorkspaceKey & { key: WorkspaceKeyDetail | null }> {
    if (typeof input.name !== 'string' || !input.name.trim()) throw new TypeError('Key name is required');
    if (input.ttl_seconds !== null && (!Number.isSafeInteger(input.ttl_seconds) || input.ttl_seconds < 1 || input.ttl_seconds > 31_536_000)) {
      throw new TypeError('Key lifetime must be explicit null or an integer from 1 to 31536000');
    }
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys`, input, options, 'POST');
  }

  /** Durable creation. Reuse requestId and identical input after an uncertain result; a replay never repeats the secret. */
  createWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, input: WorkspaceKeyCreateInput, options?: RequestOptions): Promise<WorkspaceKeyMutationResult> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys`, input, {...options, idempotencyKey: uuid(requestId)}, 'POST');
  }

  /** Durable rotation. A recovered result identifies the replacement but cannot recover its secret. */
  rotateWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, keyId: string, options?: RequestOptions): Promise<WorkspaceKeyMutationResult> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/${uuid(keyId)}/rotate`, {}, {...options, idempotencyKey: uuid(requestId)}, 'POST');
  }

  /** A null observation is not proof of rollback; an in-flight request may still commit. */
  getWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, options?: RequestOptions): Promise<WorkspaceKeyRequestStatus> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/requests/${uuid(requestId)}`, undefined, options);
  }

  /** Changes metadata or policy limits; preserves expiration and secret. */
  updateWorkspaceKey(scope: TenantScope | string, keyId: string, input: WorkspaceKeyUpdateInput, options?: RequestOptions): Promise<WorkspaceKeyDetail> {
    if (input.name !== undefined && (typeof input.name !== 'string' || !input.name.trim())) throw new TypeError('Key name is required');
    if (input.expected_revision !== undefined && (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1)) throw new TypeError('Key metadata revision must be a positive safe integer');
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/${uuid(keyId)}`, input, options, 'PATCH');
  }

  /** Returns the replacement secret once; preserves expiry and shared lineage limits. */
  rotateWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<IssuedWorkspaceKey & { key: WorkspaceKeyDetail | null }> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/${uuid(keyId)}/rotate`, {}, options, 'POST');
  }

  /** Blocks new access while retaining saved metadata and request history. */
  revokeWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<void> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys/${uuid(keyId)}`, undefined, options, 'DELETE');
  }

  /** Scoped key metadata without secrets; uncertain dispatches still count as last use. */
  listWorkspaceKeys(scope: TenantScope | string, options?: RequestOptions): Promise<{ data: WorkspaceKeyDetail[] }> {
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys`, undefined, options);
  }

  /** Iterate authorized key details without materializing the complete directory. */
  iterateWorkspaceKeys(scope: TenantScope | string, query: { after?: string; limit?: number; status?: 'active' | 'inactive' } = {}, options: RequestOptions = {}): AsyncGenerator<WorkspaceKeyDetail> {
    return iterateCursorItems(async after => {
      const page = await this.listWorkspaceKeyPage(scope, { ...query, after }, options);
      return { data: page.data, nextCursor: page.next_cursor };
    }, query.after, options.signal);
  }

  /** Explicit bounded page; the complete-directory method remains compatible. */
  listWorkspaceKeyPage(scope: TenantScope | string, query: { after?: string; limit?: number; status?: 'active' | 'inactive' } = {}, options?: RequestOptions): Promise<WorkspaceKeyDetailPage> {
    const limit = query.limit ?? 50;
    if (!Number.isInteger(limit) || limit < 1 || limit > 100) throw new Error('Key page limit must be between 1 and 100');
    const parameters = new URLSearchParams({ limit: String(limit) });
    if (query.status !== undefined) parameters.set('status', query.status);
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    return this.apiRequest(`/workspaces/${this.resolveWorkspaceId(scope)}/keys?${parameters}`, undefined, options);
  }

  /** Shared company funds require organization-wide owner/admin authorization. */
  /** Platform-only named company accounts. Does not grant ordinary tenant access or create funds. */
  listPlatformCustomerAccounts(page: { after?: string; limit?: number; q?: string; kind?: 'personal' | 'organization'; readiness?: 'ready' | 'blocked' } = {}, options?: RequestOptions): Promise<{ data: PlatformCustomerAccount[]; next_after: string | null; readiness_summary?: PlatformCustomerReadinessSummary }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    if (page.q !== undefined && page.q.trim()) query.set('q', page.q.trim());
    if (page.kind !== undefined) query.set('kind', page.kind);
    if (page.readiness !== undefined) query.set('readiness', page.readiness);
    return this.request(`/admin/customers${query.size ? '?' + query : ''}`, undefined, options);
  }

  getCustomerBalance(organizationId: string, options?: RequestOptions): Promise<{ data: CustomerBalance[] }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/balance`, undefined, options);
  }

  /** Workspace read access. Missing receipt returns 404; never queries upstream or changes billing. */
  getRequestUsageReconciliation(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<RequestUsageReconciliation> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/${uuid(attemptId)}/usage-reconciliation`, undefined, options);
  }

  /** Installation write only. Records supplemental usage; financial recovery settles separately. */
  reconcileRequestUsage(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<RequestUsageReconciliation> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/${uuid(attemptId)}/usage-reconciliation`, {}, options, 'POST');
  }

  /** Company-wide balance permission required. Keep currency fixed while following next_before. */
  listCustomerBalanceReservations(organizationId: string, page: CustomerBalanceReservationQuery = {}, options?: RequestOptions): Promise<{data: CustomerBalanceReservation[]; next_before: string | null}> {
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.currency !== undefined) {
      if (!/^[A-Z]{3}$/.test(page.currency)) throw new TypeError('Use a three-letter uppercase currency');
      query.set('currency', page.currency);
    }
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Limit must be from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/organizations/${uuid(organizationId)}/billing/reservations${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Read-only customer charge-to-ledger comparison; does not certify payment settlement. */
  getCustomerChargeReconciliation(organizationId: string, options?: RequestOptions): Promise<{ data: CustomerChargeReconciliation[] }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/charge-reconciliation`, undefined, options);
  }

  /** Create/replay a supported-currency top-up; preserve the idempotency key after uncertainty. No automatic retry. */
  createCustomerTopup(organizationId: string, input: CustomerTopupInput, options?: RequestOptions): Promise<{ data: CustomerTopup }> {
    if (input.payment_gateway !== undefined && !['epay', 'stripe', 'zhifux'].includes(input.payment_gateway)) throw new Error('Choose a supported payment gateway');
    if (input.currency !== undefined && !/^[A-Z]{3}$/.test(input.currency)) throw new Error('Provide a three-letter uppercase currency');
    if (typeof input.amount_nanos !== 'string' || !/^\d{1,19}$/.test(input.amount_nanos)
      || BigInt(input.amount_nanos) <= 0n || BigInt(input.amount_nanos) > 9223372036854775807n
      || BigInt(input.amount_nanos) % 10000000n !== 0n) throw new TypeError('Use an exact positive amount with at most two decimal places');
    if (typeof input.payment_method !== 'string' || !/^[A-Za-z0-9.-]{1,64}$/.test(input.payment_method)) throw new TypeError('Choose an enabled payment method');
    if (typeof input.idempotency_key !== 'string') throw new TypeError('Use a UUID idempotency key');
    return this.request(`/organizations/${uuid(organizationId)}/billing/topups`, {
      amount_nanos: input.amount_nanos, payment_method: input.payment_method, idempotency_key: uuid(input.idempotency_key),
      ...(input.currency === undefined ? {} : { currency: input.currency }),
      ...(input.payment_gateway === undefined ? {} : { payment_gateway: input.payment_gateway }),
      ...(input.quote_id === undefined ? {} : { quote_id: uuid(input.quote_id) }),
    }, options);
  }

  /** Read saved status without an upstream query or payment mutation. */
  getCustomerTopup(organizationId: string, orderId: string, options?: RequestOptions): Promise<{ data: CustomerTopup }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/topups/${uuid(orderId)}`, undefined, options);
  }
  /** Installation-only original-merchant query recovery. May perform an upstream query;
   * never creates a checkout or automatically retries. Pending EPay query recovery is unsupported.
   * Paid/closed status replays use durable local state without an upstream call. */
  reconcileCustomerTopup(organizationId: string, orderId: string, options?: RequestOptions): Promise<{ data: CustomerTopup }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/topups/${uuid(orderId)}/reconcile`, {}, options, 'POST');
  }

  getCustomerPaymentMethods(organizationId: string, options?: RequestOptions & { currency?: string; payment_gateway?: CustomerTopupInput['payment_gateway'] }): Promise<{ data: CustomerPaymentMethods }> {
    const { currency, payment_gateway, ...transport } = options ?? {};
    if (payment_gateway !== undefined && !['epay', 'stripe', 'zhifux'].includes(payment_gateway)) throw new Error('Choose a supported payment gateway');
    if (currency !== undefined && !/^[A-Z]{3}$/.test(currency)) throw new Error('Provide a three-letter uppercase currency');
    const query = new URLSearchParams();
    if (currency !== undefined) query.set('currency', currency);
    if (payment_gateway !== undefined) query.set('payment_gateway', payment_gateway);
    return this.request(`/organizations/${uuid(organizationId)}/billing/payment-methods${query.size === 0 ? '' : `?${query}`}`, undefined, transport);
  }
  listCustomerTopups(organizationId: string, options?: RequestOptions & { before?: string }): Promise<{ data: (CustomerTopup & { created_at: string })[]; next_cursor: string | null }> {
    const { before, ...transport } = options ?? {};
    const query = before === undefined ? '' : `?before=${uuid(before)}`;
    return this.request(`/organizations/${uuid(organizationId)}/billing/topups${query}`, undefined, transport);
  }

  /** Platform administration settled top-up; idempotent on (channel, payment_reference). */
  recordSettledFunding(organizationId: string, input: SettledCustomerFundingInput, options?: RequestOptions): Promise<{ data: { recorded: true } }> {
    if (!/^[A-Z]{3}$/.test(input.currency)) throw new TypeError('Use a three-letter uppercase currency');
    if (typeof input.amount_nanos !== 'string' || !/^[1-9][0-9]{0,18}$/.test(input.amount_nanos)
      || BigInt(input.amount_nanos) > 9223372036854775807n) throw new TypeError('Use an exact positive amount');
    if (typeof input.channel !== 'string' || input.channel !== input.channel.trim() || input.channel.length < 1
      || input.channel.length > 100 || /[\u0000-\u001f\u007f-\u009f]/.test(input.channel)) throw new TypeError('Use a trimmed funding channel without control characters');
    if (typeof input.payment_reference !== 'string' || input.payment_reference !== input.payment_reference.trim()
      || input.payment_reference.length < 1 || input.payment_reference.length > 200
      || /[\u0000-\u001f\u007f-\u009f]/.test(input.payment_reference)) throw new TypeError('Use a trimmed payment reference without control characters');
    return this.request(`/organizations/${uuid(organizationId)}/billing/funding/settled`, {
      currency: input.currency, amount_nanos: input.amount_nanos,
      channel: input.channel, payment_reference: input.payment_reference,
    }, options, 'POST');
  }

  /** Installation-only ledger refund/reversal. Never initiates an external payment or automatically retries. */
  reverseCustomerBalanceEntry(organizationId: string, entryId: string, input: CustomerBalanceReversalInput, options?: RequestOptions): Promise<{ data: { recorded: true } }> {
    if (typeof input.amount_nanos !== 'string' || !/^\d{1,19}$/.test(input.amount_nanos)
      || BigInt(input.amount_nanos) <= 0n || BigInt(input.amount_nanos) > 9223372036854775807n) throw new TypeError('Use exact positive signed-64-bit nanounits');
    return this.request(`/organizations/${uuid(organizationId)}/billing/entries/${uuid(entryId)}/reversal`, {
      amount_nanos: input.amount_nanos, idempotency_key: uuid(input.idempotency_key),
    }, options);
  }

  /** Company ledger pages of up to 100 entries. Pass next_cursor as before. */
  getCustomerBalanceTransactions(organizationId: string, options?: RequestOptions & { before?: string; currency?: string; kind?: CustomerBalanceTransaction['kind'] }): Promise<{ data: CustomerBalanceTransaction[]; next_cursor: string | null }> {
    const { before, currency, kind, ...transport } = options ?? {};
    const query = new URLSearchParams();
    if (before !== undefined) query.set('before', uuid(before));
    if (currency !== undefined) {
      if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
      query.set('currency', currency);
    }
    if (kind !== undefined) {
      if (!['funding', 'charge', 'refund', 'funding_reversal', 'adjustment'].includes(kind)) throw new TypeError('Choose a supported ledger entry kind');
      query.set('kind', kind);
    }
    return this.request(`/organizations/${uuid(organizationId)}/billing/transactions${query.size ? '?' + query : ''}`, undefined, transport);
  }

  /** Company-scoped immutable credit/warning revisions. Pass next_before for older pages. */
  getCustomerBalancePolicyHistory(organizationId: string, currency: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<CustomerBalancePolicyHistory> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const query = new URLSearchParams();
    if (page.before !== undefined) {
      if (typeof page.before !== 'string' || !/^[1-9][0-9]{0,18}$/.test(page.before) || BigInt(page.before) > 9223372036854775807n) throw new TypeError('Use an exact positive revision cursor');
      query.set('before', page.before);
    }
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/policy/history${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Platform-only approved credit policy. Changes borrowing capacity, never posts received funds. No automatic retry. */
  setCustomerBalancePolicy(organizationId: string, currency: string, input: CustomerBalancePolicyInput, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const exact = (value: unknown, maximum: bigint) => typeof value === 'string' && /^\d{1,19}$/.test(value) && BigInt(value) <= maximum;
    if (!exact(input.credit_limit_nanos, 9223372036854775807n)
      || (input.unlimited_credit !== undefined && typeof input.unlimited_credit !== 'boolean')
      || (input.warning_threshold_nanos !== null && !exact(input.warning_threshold_nanos, 9223372036854775807n))
      || !exact(input.expected_revision, 9223372036854775806n)) throw new TypeError('Use exact nonnegative amounts and revision');
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/policy`, {
      credit_limit_nanos: input.credit_limit_nanos,
      ...(input.unlimited_credit !== undefined ? { unlimited_credit: input.unlimited_credit } : {}),
      warning_threshold_nanos: input.warning_threshold_nanos,
      expected_revision: input.expected_revision,
    }, options, 'PUT');
  }

  /** Durable intent only; never posts funds. Publish the exact returned input with its original key. */
  prepareCustomerBalanceGrant(organizationId: string, currency: string, input: CustomerBalanceGrantInput, options?: RequestOptions): Promise<{ data: PreparedCustomerBalanceGrant }> {
    const body = checkedBalanceGrantInput(currency, input);
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/prepare`, body, options, 'POST');
  }

  /** Read original intent; prepared never proves that an in-flight publication failed. */
  getPreparedCustomerBalanceGrant(organizationId: string, currency: string, key: string, options?: RequestOptions): Promise<{ data: PreparedCustomerBalanceGrant }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/prepared/${uuid(key)}`, undefined, options);
  }

  /** Durable grant intent history, currency-scoped, newest first; no automatic issuance. */
  listPreparedCustomerBalanceGrants(organizationId: string, currency: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: PreparedCustomerBalanceGrant[]; next_before: string | null }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit<1 || page.limit>100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit',String(page.limit));
    }
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/prepared${query.size?'?'+query:''}`,undefined,options);
  }

  /** Platform-only noncash gift. Reuse the same idempotency key for an exact retry; never creates a payment receipt. */
  grantCustomerBalance(organizationId: string, currency: string, input: CustomerBalanceGrantInput, options?: RequestOptions): Promise<{ data: { id: string; application_policy: 'future_only' | 'unpaid_credit_first'; applied_to_credit_nanos: string; retained_for_future_consumption_nanos: string } }> {
    const body = checkedBalanceGrantInput(currency, input);
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants`, body, options, 'POST');
  }

  /** Platform-only full unused-gift correction. Retain the original key on an uncertain response; no automatic retry. */
  correctUnusedCustomerBalanceGrant(organizationId: string, currency: string, grantId: string, input: CustomerBalanceGiftCorrectionInput, options?: RequestOptions): Promise<{data:{id:string}}> {
    const body = checkedBalanceGrantInput(currency, {...input, application_policy:'future_only'});
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/${uuid(grantId)}/correction`, {amount_nanos:body.amount_nanos,reason:body.reason,idempotency_key:body.idempotency_key},options,'POST');
  }

  /** Read one original gift and its correction to recover an uncertain response. */
  getIssuedCustomerBalanceGrant(organizationId:string,currency:string,grantId:string,options?:RequestOptions):Promise<{data:IssuedCustomerBalanceGrant}> {
    if(!/^[A-Z]{3}$/.test(currency))throw new TypeError('Use an uppercase currency code');
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/${uuid(grantId)}`,undefined,options);
  }

  /** Platform-only cross-currency balance conversion. Debits genuinely spendable posted funds and credits target currency atomically. */
  convertCustomerBalance(
    organizationId: string,
    input: CustomerBalanceConversionInput,
    options?: RequestOptions,
  ): Promise<{ data: CustomerBalanceConversionReceipt }> {
    if (!/^[A-Z]{3}$/.test(input.source_currency) || !/^[A-Z]{3}$/.test(input.target_currency)) {
      throw new TypeError('Use uppercase 3-letter currency codes');
    }
    if (input.source_currency === input.target_currency) {
      throw new TypeError('source_currency and target_currency must differ');
    }
    if (
      input.source_amount_nanos !== undefined &&
      input.source_amount_nanos !== null &&
      (!/^[1-9][0-9]{0,18}$/.test(input.source_amount_nanos) || BigInt(input.source_amount_nanos) > 9223372036854775807n)
    ) {
      throw new TypeError('Use an exact positive source_amount_nanos');
    }
    if (typeof input.exchange_rate !== 'string' || !/^[0-9]{1,12}(\.[0-9]{1,9})?$/.test(input.exchange_rate)) {
      throw new TypeError('Use an exact positive decimal exchange_rate');
    }
    if (
      typeof input.reason !== 'string' ||
      input.reason !== input.reason.trim() ||
      [...input.reason].length < 1 ||
      [...input.reason].length > 500 ||
      /[\u0000-\u001f\u007f-\u009f]/.test(input.reason)
    ) {
      throw new TypeError('Use a trimmed reason without control characters');
    }
    const body = {
      source_currency: input.source_currency,
      target_currency: input.target_currency,
      ...(input.source_amount_nanos === undefined ? {} : { source_amount_nanos: input.source_amount_nanos }),
      exchange_rate: input.exchange_rate,
      reason: input.reason,
      idempotency_key: uuid(input.idempotency_key),
    };
    return this.request(`/organizations/${uuid(organizationId)}/billing/conversions`, body, options, 'POST');
  }

  /** List audited cross-currency balance conversions for an organization, newest first. */
  listCustomerBalanceConversions(
    organizationId: string,
    page: { limit?: number } = {},
    options?: RequestOptions,
  ): Promise<{ data: CustomerBalanceConversionReceipt[] }> {
    const query = new URLSearchParams();
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) {
        throw new TypeError('Choose a page size from 1 to 100');
      }
      query.set('limit', String(page.limit));
    }
    return this.request(
      `/organizations/${uuid(organizationId)}/billing/conversions${query.size ? '?' + query : ''}`,
      undefined,
      options,
    );
  }

  /** Platform-only original gifts with separate correction history; internal references are not display labels. */
  listIssuedCustomerBalanceGrants(organizationId:string,currency:string,page:{before?:string;limit?:number}={},options?:RequestOptions):Promise<{data:IssuedCustomerBalanceGrant[];next_before:string|null}> {
    if(!/^[A-Z]{3}$/.test(currency))throw new TypeError('Use an uppercase currency code');
    const query=new URLSearchParams();
    if(page.before!==undefined)query.set('before',uuid(page.before));
    if(page.limit!==undefined){if(!Number.isInteger(page.limit)||page.limit<1||page.limit>100)throw new TypeError('Choose a page size from 1 to 100');query.set('limit',String(page.limit));}
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/grants/issued${query.size?'?'+query:''}`,undefined,options);
  }

  /** Company warning preference only; cannot alter funds or approved credit. */
  setCustomerBalanceWarning(organizationId: string, currency: string, input: { warning_threshold_nanos: string | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const exact = (value: unknown, maximum: bigint) => typeof value === 'string' && /^\d+$/.test(value) && BigInt(value) <= maximum;
    if (input.warning_threshold_nanos !== null && !exact(input.warning_threshold_nanos, 9223372036854775807n)
      || !exact(input.expected_revision, 9223372036854775806n)) throw new TypeError('Use exact nonnegative amounts and revision');
    return this.request(`/organizations/${uuid(organizationId)}/billing/accounts/${encodeURIComponent(currency)}/warning-threshold`, { warning_threshold_nanos: input.warning_threshold_nanos, expected_revision: input.expected_revision }, options, 'PUT');
  }

  /** Customer-safe billing read; server workspace authorization is authoritative. */
  getCustomerBilling(scope: TenantScope, options?: RequestOptions): Promise<{ data: CustomerBilling }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing`, undefined, options);
  }

  /** Scoped immutable selling history; amount strings are never coerced to numbers. */
  getCustomerTariffHistory(scope: TenantScope, model: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<CustomerTariffHistory> {
    if (typeof model !== 'string' || !model.trim() || model !== model.trim() || model === '.' || model === '..' || /[\x00-\x1f\x7f]/.test(model) || new TextEncoder().encode(model).length > 200) throw new TypeError('A model alias of at most 200 bytes is required');
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a history page size from 1 to 100');
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/tariffs/${encodeURIComponent(model)}/history${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Current shared tariff-eligible aliases; publication rechecks availability. */
  listPlatformPricingModels(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: { model_alias: string; media: { channel: string; resolutions: string[]; reference_video: boolean; meter: string } | null }[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) {
      if (!page.after || new TextEncoder().encode(page.after).length > 200) throw new TypeError('A model cursor of at most 200 bytes is required');
      query.set('after', page.after);
    }
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/pricing/models${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Platform-only named companies, including companies without workspaces or accounts. */
  listRetailCustomerTargets(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: { organization_id: string; organization_name: string; created_at: string }[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/pricing/customers${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Registered shared aliases, including disabled configuration; not supply readiness. */
  listRegisteredRetailModels(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: { model_alias: string; text: boolean; media: { channel: string; resolutions: string[]; reference_video: boolean; meter: string } | null }[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) {
      if (!page.after || new TextEncoder().encode(page.after).length > 200) throw new TypeError('A model cursor of at most 200 bytes is required');
      query.set('after', page.after);
    }
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/pricing/standard-prices/models${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Platform-only read; never changes routes or initiates payment. Unknown amounts remain null. */
  getCommercialPosition(query: { currency: string; days?: 7 | 30 | 90; from?: string; until?: string }, options?: RequestOptions): Promise<CommercialPosition> {
    if (!/^[A-Z]{3}$/.test(query.currency)) throw new TypeError('Provide a three-letter uppercase currency');
    const parameters = new URLSearchParams({ currency: query.currency });
    if (query.from && query.until) {
      parameters.set('from', query.from);
      parameters.set('until', query.until);
    } else {
      if (query.days !== undefined && ![7, 30, 90].includes(query.days)) throw new TypeError('Choose a 7, 30 or 90 day period');
      parameters.set('days', String(query.days ?? 30));
    }
    return this.request(`/admin/finance/position?${parameters}`, undefined, options);
  }

  /** Platform-only posting summary. Cash receipts, gift issuance and net consumption revenue are distinct. */
  getCustomerFinancialSummary(query: { currency: string; days?: 7 | 30 | 90; from?: string; until?: string }, options?: RequestOptions): Promise<CustomerFinancialSummary> {
    if (!/^[A-Z]{3}$/.test(query.currency)) throw new TypeError('Provide a three-letter uppercase currency');
    const parameters = new URLSearchParams({ currency: query.currency });
    if (query.from && query.until) {
      parameters.set('from', query.from);
      parameters.set('until', query.until);
    } else {
      if (query.days !== undefined && ![7, 30, 90].includes(query.days)) throw new TypeError('Choose a 7, 30 or 90 day period');
      parameters.set('days', String(query.days ?? 30));
    }
    return this.request(`/admin/finance/summary?${parameters}`, undefined, options);
  }

  /** Platform-only explicit liability evidence; publication does not authorize dispatch. */
  publishMediaLiabilityQualification(supplier: string, offer: string, input: MediaLiabilityPublication, options?: RequestOptions): Promise<{ data: MediaLiabilityPublicationResult }> {
    const validSupplier = pathSegment(supplier, 'Provider identifier');
    const validOffer = pathSegment(offer, 'Offer identifier');
    if (input.identity.supplier_id !== supplier || input.identity.offer_id !== offer) throw new TypeError('Route identity must match the requested Provider offer');
    return this.request(`/admin/providers/${validSupplier}/offers/${validOffer}/media-liability-bounds`, input, options, 'POST');
  }
  /** Platform-only immutable qualification history. Quantities do not imply an available route. */
  listMediaLiabilityQualifications(supplier: string, offer: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<MediaLiabilityQualificationPage> {
    const validSupplier = pathSegment(supplier, 'Provider identifier');
    const validOffer = pathSegment(offer, 'Offer identifier');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/providers/${validSupplier}/offers/${validOffer}/media-liability-bounds${query.size ? '?' + query : ''}`, undefined, options);
  }
  /** Future admission only; already pinned jobs retain their bound. */
  retireMediaLiabilityQualification(supplier: string, offer: string, revision: string, input: MediaLiabilityRevocation, options?: RequestOptions): Promise<{ data: MediaLiabilityPublicationResult }> {
    const validSupplier = pathSegment(supplier, 'Provider identifier');
    const validOffer = pathSegment(offer, 'Offer identifier');
    const validRevision = pathSegment(revision, 'Qualification revision');
    return this.request(`/admin/providers/${validSupplier}/offers/${validOffer}/media-liability-bounds/${validRevision}/retire`, input, options, 'POST');
  }

  /** Platform configuration only; does not create funding or qualify a video route. */
  setRetailMediaEnrollment(scope: TenantScope, input: RetailMediaEnrollmentPublication, options?: RequestOptions): Promise<{ data: RetailMediaEnrollmentResult }> {
    return this.request(`/workspaces/${encodeURIComponent(uuid(scope.projectId))}/billing/media-retail-price-enrollment`, input, options, 'POST');
  }
  /** Own customer selection is advisory; immutable task binding happens during admission. */
  getRetailMediaEnrollment(scope: TenantScope, dimensions: MediaBillingDimensions, meter: string, options?: RequestOptions): Promise<{ data: RetailMediaEnrollment }> {
    const query = new URLSearchParams({ model: dimensions.model, channel: dimensions.channel, resolution: dimensions.resolution, reference_video: String(dimensions.reference_video), meter });
    return this.request(`/workspaces/${encodeURIComponent(uuid(scope.projectId))}/billing/media-retail-price-enrollment?${query}`, undefined, options);
  }

  /** Platform selling publication; preserves exact prior outcome for the same canonical intent/key. */
  publishRetailStandard(input: RetailStandardPublication, options?: RequestOptions): Promise<{ data: RetailPublicationResult }> {
    retailPublication(input, true); retailSchedule(input.schedule, input.model_alias, input.currency);
    return this.request('/admin/pricing/standard-prices', input, options, 'POST');
  }
  listRetailStandards(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: RetailPriceRecord[]; next_after: string | null }> {
    const query=new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) { if (!Number.isInteger(page.limit) || page.limit<1 || page.limit>100) throw new TypeError('Choose a page size from 1 to 100'); query.set('limit',String(page.limit)); }
    return this.request(`/admin/pricing/standard-prices${query.size?'?'+query:''}`, undefined, options);
  }
  /** Finite explicit result; customer-specific rules override global rules without stacking. */
  publishRetailPromotion(priceId: string, input: RetailPromotionPublication, options?: RequestOptions): Promise<{ data: RetailPublicationResult }> {
    retailPublication(input); uuid(input.baseline_revision);
    if (input.customer_organization_id !== null) uuid(input.customer_organization_id);
    retailInteger(input.effective_from,253402300799n); retailInteger(input.effective_until,253402300799n);
    if (BigInt(input.effective_until)<=BigInt(input.effective_from)) throw new TypeError('Promotion end must follow start');
    return this.request(`/admin/pricing/standard-prices/${uuid(priceId)}/promotions`,input,options,'POST');
  }
  /** Complete cutoff coverage per page; temporal state is not customer selection or admission. */
  listRetailPromotions(priceId: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<RetailPromotionPage> {
    const query = new URLSearchParams();
    if (page.before !== undefined) { retailInteger(page.before, 9223372036854775807n); if (BigInt(page.before) === 0n) throw new TypeError('Use a positive promotion version cursor'); query.set('before', page.before); }
    if (page.limit !== undefined) { if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100'); query.set('limit', String(page.limit)); }
    return this.request(`/admin/pricing/standard-prices/${uuid(priceId)}/promotions${query.size ? '?' + query : ''}`, undefined, options);
  }
  retireRetailPromotion(priceId: string, promotionId: string, input: RetailPromotionRetirement, options?: RequestOptions): Promise<{ data: RetailPublicationResult }> {
    retailPublication(input); retailInteger(input.effective_until,253402300799n);
    return this.request(`/admin/pricing/standard-prices/${uuid(priceId)}/promotions/${uuid(promotionId)}/retire`,input,options,'POST');
  }
  getRetailPriceHistory(priceId: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<RetailPriceHistory> {
    const query=new URLSearchParams();
    if (page.before !== undefined) { retailInteger(page.before,9223372036854775807n); if (BigInt(page.before)===0n) throw new TypeError('Use a positive version cursor'); query.set('before',page.before); }
    if (page.limit !== undefined) { if (!Number.isInteger(page.limit) || page.limit<1 || page.limit>100) throw new TypeError('Choose a page size from 1 to 100'); query.set('limit',String(page.limit)); }
    return this.request(`/admin/pricing/standard-prices/${uuid(priceId)}/history${query.size?'?'+query:''}`,undefined,options);
  }
  /** Platform preview, not enrollment, spending permission or a request price snapshot. */
  previewRetailPrice(priceId: string, customerOrganizationId: string, options?: RequestOptions): Promise<RetailSelection> {
    const query=new URLSearchParams({customer_organization_id:uuid(customerOrganizationId)});
    return this.request(`/admin/pricing/standard-prices/${uuid(priceId)}/preview?${query}`,undefined,options);
  }

  setRetailTextEnrollment(scope: TenantScope, input: RetailTextEnrollmentPublication, options?: RequestOptions): Promise<{ data: Omit<RetailTextEnrollment,'pricing_source' | 'effective_price'> & { revision: string } }> {
    retailPublication(input); if (input.price_id !== null) uuid(input.price_id);
    if (!input.model_alias || input.model_alias !== input.model_alias.trim() || input.model_alias.length>200) throw new TypeError('Use a model alias');
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/retail-price-enrollment`,input,options,'POST');
  }
  getRetailTextEnrollment(scope: TenantScope, modelAlias: string, options?: RequestOptions): Promise<{ data: RetailTextEnrollment }> {
    if (!modelAlias || modelAlias!==modelAlias.trim() || modelAlias.length>200) throw new TypeError('Use a model alias');
    const query=new URLSearchParams({model_alias:modelAlias});
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/retail-price-enrollment?${query}`,undefined,options);
  }

  /** Named pricing targets; platform permission does not grant customer data access. */
  listPlatformPricingTargets(page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: { organization_id: string; organization_name: string; workspace_id: string; workspace_name: string }[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/pricing/targets${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Current selling prices only; pass next_after unchanged to continue. */
  listPlatformCustomerTariffs(scope: TenantScope, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: (CustomerTariff & { created_at: string; pricing_health?: PlatformPricingHealth })[]; next_after: string | null }> {
    const query = new URLSearchParams();
    if (page.after !== undefined) {
      if (!page.after || [...page.after].length > 200) throw new TypeError('Invalid tariff cursor');
      query.set('after', page.after);
    }
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new TypeError('Choose a page size from 1 to 100');
      query.set('limit', String(page.limit));
    }
    return this.request(`/admin/pricing/organizations/${uuid(scope.organizationId)}/workspaces/${uuid(scope.projectId)}/tariffs${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Platform-only selling history, independent of customer content permissions. */
  getPlatformCustomerTariffHistory(scope: TenantScope, model: string, page: { before?: string; limit?: number } = {}, options?: RequestOptions): Promise<CustomerTariffHistory> {
    if (typeof model !== 'string' || !model.trim() || model !== model.trim() || model === '.' || model === '..' || /[\x00-\x1f\x7f]/.test(model) || new TextEncoder().encode(model).length > 200) throw new TypeError('A model alias of at most 200 bytes is required');
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a history page size from 1 to 100');
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/pricing/organizations/${uuid(scope.organizationId)}/workspaces/${uuid(scope.projectId)}/tariffs/${encodeURIComponent(model)}/history${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Explicit platform-administrator retail publication. No retry or Provider-price fallback. */
  publishCustomerTariff(scope: TenantScope, rates: CustomerTariffInput, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    validateRates(rates);
    if (rates.discount_baseline_revision != null) uuid(rates.discount_baseline_revision);
    const fee = rates.request_fee_nanos;
    if (fee !== undefined && (typeof fee !== 'string' || !/^\d+$/.test(fee) || BigInt(fee) > 9_223_372_036_854_775_807n)) throw new Error('Request fee must be a nonnegative integer string within signed 64-bit range');
    const minimum = rates.minimum_charge_nanos;
    if (minimum !== undefined && (typeof minimum !== 'string' || !/^\d+$/.test(minimum) || BigInt(minimum) > 9_223_372_036_854_775_807n)) throw new Error('Minimum charge must be a nonnegative integer string within signed 64-bit range');
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/tariffs`, rates, options);
  }

  /** Platform-administrator video selling configuration; publication does not qualify dispatch. */
  publishCustomerMediaRate(organizationId: string, input: CustomerMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    return this.request(`/organizations/${uuid(organizationId)}/billing/media-rates`, customerMediaRateBody(input), options);
  }

  /** Named qualified commercial video choices without procurement or credentials. */
  listCustomerMediaRateModels(organizationId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: CustomerMediaRateModel[]; has_more: boolean; next_after: string | null }> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a model page size from 1 to 100');
    if (page.after !== undefined && (!page.after || page.after.trim() !== page.after || new TextEncoder().encode(page.after).length > 256 || /[\x00-\x1f\x7f]/.test(page.after))) throw new TypeError('Choose a valid model cursor');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/organizations/${uuid(organizationId)}/billing/media-rate-models${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Platform-administrator customer price history; never includes purchase prices. */
  listCustomerMediaRates(organizationId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: CustomerMediaRateRecord[]; has_more: boolean; next_after: string | null }> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a rate page size from 1 to 100');
    if (page.after !== undefined && (!page.after || page.after.trim() !== page.after || new TextEncoder().encode(page.after).length > 256 || /[\x00-\x1f\x7f]/.test(page.after))) throw new TypeError('Choose a valid rate cursor');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/organizations/${uuid(organizationId)}/billing/media-rates${query.size ? '?' + query : ''}`, undefined, options);
  }

  /** Atomically replace a dimensional selling schedule; no automatic mutation retries. */
  replaceCustomerMediaRate(organizationId: string, previousRevision: string, input: CustomerMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string; effective_from: string } }> {
    if (!previousRevision || previousRevision.trim() !== previousRevision || new TextEncoder().encode(previousRevision).length > 256 || /[\x00-\x1f\x7f]/.test(previousRevision)) throw new TypeError('Choose a valid previous customer media revision');
    return this.request(`/organizations/${uuid(organizationId)}/billing/media-rates/replace`, {
      previous_revision: previousRevision, rate: customerMediaRateBody(input),
    }, options);
  }

  /** Platform-administrator agreed Provider media purchase terms; independent from retail pricing. */
  publishProviderMediaRate(providerId: string, input: ProviderMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    return this.request(`/admin/providers/${uuid(providerId)}/media-rates`, supplierMediaRateBody(input), options);
  }
  publishSupplierMediaRate(supplierId: string, input: SupplierMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    return this.publishProviderMediaRate(supplierId, input, options);
  }

  /** Atomically publish new terms and end the previous schedule at their start. */
  replaceProviderMediaRate(providerId: string, previousRevision: string, input: ProviderMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string; effective_from: string } }> {
    if (!previousRevision || previousRevision.trim() !== previousRevision || previousRevision.length > 256 || /[\x00-\x1f\x7f]/.test(previousRevision)) throw new TypeError('Choose a valid previous Provider media revision');
    return this.request(`/admin/providers/${uuid(providerId)}/media-rates/replace`, {
      previous_revision: previousRevision, rate: supplierMediaRateBody(input),
    }, options);
  }
  replaceSupplierMediaRate(supplierId: string, previousRevision: string, input: SupplierMediaRateCard, options?: RequestOptions): Promise<{ data: { revision: string; effective_from: string } }> {
    return this.replaceProviderMediaRate(supplierId, previousRevision, input, options);
  }

  /** Exact purchase history, authorized for installation or this Provider's active member. */
  listProviderMediaRates(providerId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ProviderMediaRateRecord[]; has_more: boolean; next_after: string | null }> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a rate page size from 1 to 100');
    if (page.after !== undefined && (!page.after || page.after.trim() !== page.after || page.after.length > 256 || /[\x00-\x1f\x7f]/.test(page.after))) throw new TypeError('Choose a valid rate cursor');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/providers/${uuid(providerId)}/media-rates${query.size ? '?' + query : ''}`, undefined, options);
  }
  listSupplierMediaRates(supplierId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: SupplierMediaRateRecord[]; has_more: boolean; next_after: string | null }> {
    return this.listProviderMediaRates(supplierId, page, options);
  }

  /** Read named configuration choices without credentials or purchase/customer prices. */
  listProviderMediaRateModels(providerId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ProviderMediaRateModel[]; has_more: boolean; next_after: string | null }> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a model page size from 1 to 100');
    if (page.after !== undefined && (!page.after || page.after.trim() !== page.after || page.after.length > 256 || /[\x00-\x1f\x7f]/.test(page.after))) throw new TypeError('Choose a valid model cursor');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/providers/${uuid(providerId)}/media-rate-models${query.size ? '?' + query : ''}`, undefined, options);
  }
  listSupplierMediaRateModels(supplierId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: SupplierMediaRateModel[]; has_more: boolean; next_after: string | null }> {
    return this.listProviderMediaRateModels(supplierId, page, options);
  }

  /** Platform-administrator draft choices; no credentials, procurement or customer prices. Continue by next_after while has_more, even when data is empty. */
  listProviderMediaOfferModels(providerId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ProviderMediaOfferModel[]; has_more: boolean; next_after: string | null }> {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a model page size from 1 to 100');
    if (page.after !== undefined && (!page.after || page.after.trim() !== page.after || new TextEncoder().encode(page.after).length > 256 || /\p{Cc}/u.test(page.after))) throw new TypeError('Choose a valid model cursor');
    const query = new URLSearchParams();
    if (page.after !== undefined) query.set('after', page.after);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/providers/${uuid(providerId)}/media-offer-models${query.size ? '?' + query : ''}`, undefined, options);
  }
  listSupplierMediaOfferModels(supplierId: string, page: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: SupplierMediaOfferModel[]; has_more: boolean; next_after: string | null }> {
    return this.listProviderMediaOfferModels(supplierId, page, options);
  }

  /** Publishes an inactive media offer without text prices. Never retries automatically. */
  publishProviderMediaOffer(providerId: string, input: ProviderMediaOfferInput, options?: RequestOptions): Promise<{ data: { revision: string; offer_id: string } }> {
    for (const value of [input.model_alias, input.schema_revision]) {
      if (typeof value !== 'string' || !value || value.trim() !== value || new TextEncoder().encode(value).length > 256 || /\p{Cc}/u.test(value)) throw new TypeError('A bounded model and schema binding is required');
    }
    for (const value of [input.vendor_revision, input.model_revision]) {
      if (typeof value === 'string' ? !/^[1-9][0-9]{0,18}$/.test(value) || BigInt(value) > 9223372036854775807n : !Number.isSafeInteger(value) || value < 1) throw new TypeError('Configuration revisions must be exact positive integers');
    }
    const body = { revision: uuid(input.revision), model_alias: input.model_alias, vendor_id: uuid(input.vendor_id),
      vendor_revision: input.vendor_revision, model_revision: input.model_revision, schema_revision: input.schema_revision,
      expected_revision: input.expected_revision === null ? null : uuid(input.expected_revision) };
    return this.request(`/admin/providers/${uuid(providerId)}/media-offers`, body, options);
  }
  publishSupplierMediaOffer(supplierId: string, input: SupplierMediaOfferInput, options?: RequestOptions): Promise<{ data: { revision: string; offer_id: string } }> {
    return this.publishProviderMediaOffer(supplierId, input, options);
  }

  /** Platform-administrator cutoff; existing purchase snapshots and earnings stay immutable. */
  retireProviderMediaRate(providerId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{ data: { revision: string; effective_until: string } }> {
    if (typeof revision !== 'string' || !revision || revision.trim() !== revision || revision === '.' || revision === '..' || revision.length > 256 || /[\x00-\x1f\x7f/?#]/.test(revision)) throw new TypeError('Choose a valid Provider media revision');
    if (!Number.isSafeInteger(effectiveUntil)) throw new TypeError('Retirement time must be exact Unix seconds');
    return this.request(`/admin/providers/${uuid(providerId)}/media-rates/${encodeURIComponent(revision)}/retire`, { effective_until: effectiveUntil }, options);
  }
  retireSupplierMediaRate(supplierId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{ data: { revision: string; effective_until: string } }> {
    return this.retireProviderMediaRate(supplierId, revision, effectiveUntil, options);
  }

  /** End eligibility without changing published prices or historical job snapshots. */
  retireCustomerMediaRate(organizationId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{ data: { revision: string; effective_until: string } }> {
    if (typeof revision !== 'string' || !revision || revision.trim() !== revision || revision === '.' || revision === '..' || revision.length > 256 || /[\x00-\x1f\x7f/?#]/.test(revision)) throw new TypeError('Choose a valid media selling revision');
    if (!Number.isSafeInteger(effectiveUntil)) throw new TypeError('Retirement time must be exact Unix seconds');
    return this.request(`/organizations/${uuid(organizationId)}/billing/media-rates/${encodeURIComponent(revision)}/retire`, { effective_until: effectiveUntil }, options);
  }

  /** Full customer-only invoice history; existing balance debits count as settlement. */
  listCustomerInvoices(scope: TenantScope, page: LedgerHistoryQuery = {}, options?: RequestOptions): Promise<CustomerInvoicePage> {
    const query = ledgerHistoryQuery(page);
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/invoices${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Installation-only invoice closure. Preserve the caller's idempotency key on manual replay. */
  issueCustomerInvoice(scope: TenantScope, input: CustomerInvoiceInput, options?: RequestOptions): Promise<{ data: { id: string } }> {
    if (!Number.isSafeInteger(input.from_ms) || !Number.isSafeInteger(input.to_ms)
      || input.from_ms < 0 || input.to_ms <= input.from_ms || input.to_ms - input.from_ms > 366 * 86_400_000
      || !/^[A-Z]{3}$/.test(input.currency)) throw new Error('Choose a nonnegative invoice range of at most 366 days and a three-letter currency');
    uuid(input.idempotency_key);
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/invoices`, input, options);
  }

  /** Workspace-authorized customer line items. Unknown/out-of-scope invoices return 404; amounts and token counts remain exact decimal strings. */
  getCustomerInvoiceLines(scope: TenantScope, invoiceId: string, options?: RequestOptions, mediaAfter?: string): Promise<{ data: CustomerInvoiceLine[]; media_lines?: CustomerInvoiceMediaLine[]; media_next_cursor?: string | null }> {
    const cursor = mediaAfter === undefined ? '' : `?media_after=${uuid(mediaAfter)}`;
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/invoices/${uuid(invoiceId)}${cursor}`, undefined, options);
  }

  /** Installation-only record of a confirmed external payment; does not collect or transfer money. */
  recordCustomerInvoicePayment(scope: TenantScope, invoiceId: string, paymentReference: string, options?: RequestOptions): Promise<{ data: { id: string } }> {
    const reference = paymentReference.trim();
    if (!reference || new TextEncoder().encode(reference).length > 200 || /\p{Cc}/u.test(reference)) throw new Error('Choose a payment reference of at most 200 bytes without control characters');
    return this.request(`/workspaces/${uuid(scope.projectId)}/billing/invoices/${uuid(invoiceId)}/payment`, { payment_reference: reference }, options);
  }

  getWorkspaceGuardrail(scope: TenantScope, options?: RequestOptions): Promise<{ data: { revision: number; policy: GuardrailPolicy } | null }> {
    return this.request(`${this.guardrailsPath(scope)}`, undefined, options);
  }

  getKeyIpPolicy(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeyIpPolicy }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/ip-policy`, undefined, options);
  }

  /** Null allows all sources; [] denies all. Secret rotation preserves the policy. */
  setKeyIpPolicy(scope: TenantScope, keyId: string, input: { allowed_cidrs: string[] | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (input.allowed_cidrs !== null && (!Array.isArray(input.allowed_cidrs) || input.allowed_cidrs.length > 64 || input.allowed_cidrs.some(value => typeof value !== 'string' || !value || value.length > 64 || value.trim() !== value))) throw new TypeError('Use up to 64 IP addresses or CIDRs, or explicit null');
    if (typeof input.expected_revision !== 'string' || !/^\d+$/.test(input.expected_revision) || BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/ip-policy`, { allowed_cidrs: input.allowed_cidrs, expected_revision: input.expected_revision }, options, 'PUT');
  }

  listKeyIpPolicyHistory(scope: TenantScope, keyId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: KeyIpPolicyRevision[] }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/ip-policy/history${params.size ? `?${params}` : ''}`, undefined, options);
  }

  /** Read known token subtotals; unknown requests are not zero usage. No TPM enforcement. */
  getKeyTokenUsageWindow(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeyTokenUsageWindow }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/token-usage-window`, undefined, options);
  }

  /** All matching configurations, including disabled entries. No silent row cap.
   * Platform administration required; supplying a Provider ID filters business ownership. */
  listProviderCredentials(query: { providerId?: string; supplierId?: string } = {}, options?: RequestOptions): Promise<{ data: ProviderCredential[] }> {
    const filterId = query.providerId ?? query.supplierId;
    const suffix = filterId === undefined ? '' : `?supplier=${uuid(filterId)}`;
    return this.request(`/admin/providers/connections${suffix}`, undefined, options);
  }
  listSupplierCredentials(query: { supplierId?: string } = {}, options?: RequestOptions): Promise<{ data: SupplierCredential[] }> {
    return this.listProviderCredentials(query, options);
  }

  /** Platform-only creation; preserve the returned configuration identity. No automatic retry. */
  createProviderCredential(input: ProviderCredentialCreateInput, options?: RequestOptions): Promise<{ data: Omit<ProviderCredential, 'supplier'> }> {
    if (input.create_supplier && input.supplier_id !== undefined) throw new Error('Choose a new or existing Provider');
    return this.request('/admin/providers/connections', { ...input, ...(input.supplier_id === undefined ? {} : { supplier_id: uuid(input.supplier_id) }), ...(input.personal_organization_id === undefined ? {} : { personal_organization_id: uuid(input.personal_organization_id) }) }, options);
  }
  /** One-step durable Provider onboarding with server-keyed deduplication, live official pricing, and optional bounded verification. */
  onboardProviderCredential(input: OnboardProviderCredentialInput, options?: RequestOptions): Promise<{ data: OnboardProviderCredentialResult }> {
    return this.request('/admin/providers/connections/onboard', { ...input, ...(input.provider_id === undefined ? {} : { provider_id: uuid(input.provider_id) }), ...(input.personal_organization_id === undefined ? {} : { personal_organization_id: uuid(input.personal_organization_id) }) }, options);
  }
  /** Durable read of onboarding / rotation progress, per-model readiness, and platform probe expenses. */
  getProviderCredentialOnboarding(id: string, options?: RequestOptions): Promise<{ data: ProviderCredentialOnboardingState }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/onboarding`, undefined, options);
  }
  /** Authorize and start durable live verification on an already-saved credential (e.g., continuing after free discovery). */
  startProviderCredentialVerification(id: string, input: VerifyProviderCredentialInput, options?: RequestOptions): Promise<{ data: VendorOnboardingJob }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1) throw new Error('Provide the current configuration revision');
    return this.request(`/admin/providers/connections/${uuid(id)}/verify`, input, options);
  }
  /** Stage a replacement API key candidate for live verification and coverage diff BEFORE cutover. */
  startProviderCredentialRotation(id: string, input: RotateProviderCredentialCandidateInput, options?: RequestOptions): Promise<{ data: VendorOnboardingJob }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1) throw new Error('Provide the current configuration revision');
    return this.request(`/admin/providers/connections/${uuid(id)}/rotate`, input, options);
  }
  /** Explicitly confirm swapping a waiting_confirmation rotation candidate after reviewing lost models or procurement account scope. */
  confirmProviderCredentialRotation(id: string, jobId: string, input: ConfirmRotateProviderCredentialInput = {}, options?: RequestOptions): Promise<{ data: { vendor: Omit<ProviderCredential, 'supplier'>; job: VendorOnboardingJob; reauthorized_offers: number } }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/rotate/${uuid(jobId)}/confirm`, input, options);
  }
  /** Cancel an in-progress candidate rotation without interrupting the active key. */
  cancelProviderCredentialRotation(id: string, jobId: string, options?: RequestOptions): Promise<{ data: VendorOnboardingJob }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/rotate/${uuid(jobId)}/cancel`, {}, options);
  }
  /** Revision-pinned pause impact preview showing affected models and remaining healthy sibling sources. */
  getProviderCredentialPauseImpact(id: string, options?: RequestOptions): Promise<{ data: ProviderCredentialPauseImpact }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/impact`, undefined, options);
  }
  /** Pause an active credential with optimistic revision check; stamps paused_at and stops new dispatch. */
  pauseProviderCredential(id: string, expectedRevision: number, options?: RequestOptions): Promise<{ data: Omit<ProviderCredential, 'supplier'> }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new Error('Provide the current configuration revision');
    return this.request(`/admin/providers/connections/${uuid(id)}/pause`, { expected_revision: expectedRevision }, options);
  }
  /** Update only the display alias of a Provider credential without incrementing vendors.revision or invalidating verified models/offers. */
  renameProviderCredentialAlias(id: string, keyAlias: string, options?: RequestOptions): Promise<{ data: Record<string, unknown> }> {
    return this.request(`/admin/providers/connections/${uuid(id)}`, { key_alias: keyAlias }, options, 'PATCH');
  }
  /** Live-verify native Messages and/or Responses support on a saved model under bounded platform probe authorization without invalidating existing procurement agreements or active offers. */
  qualifyProviderModelProtocols(
    id: string,
    input: QualifyProviderModelProtocolsInput,
    options?: RequestOptions,
  ): Promise<{ data: QualifyProviderModelProtocolsResult }> {
    if (typeof input.alias !== 'string' || !input.alias.trim()) {
      throw new TypeError('Provide the model alias to qualify');
    }
    if (input.probe_budget_authorized !== true) {
      throw new TypeError('Explicit probe_budget_authorized=true is required for bounded paid protocol probes');
    }
    const idempotencyKey = uuid(input.idempotency_key);
    return this.request(
      `/admin/providers/connections/${uuid(id)}/protocols`,
      { ...input, idempotency_key: idempotencyKey },
      options,
      'POST',
    );
  }
  /** Persist a durable re-verification job to re-verify and atomically resume a paused credential (returns 202 while verifying). */
  resumeProviderCredential(
    id: string,
    expectedRevision: number,
    options?: RequestOptions & {
      probeBudgetCurrency?: 'USD' | 'CNY';
      probeBudgetCapNanos?: number | null;
      autoPublishStandardPrice?: boolean;
      retailPublicationConsent?: boolean;
      autoPublishRetailMarginBps?: number | null;
      idempotencyKey?: string;
    },
  ): Promise<{ data: { status: string; id: string; enabled: boolean; revision: number; vendor: Omit<ProviderCredential, 'supplier'>; job: VendorOnboardingJob } }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new Error('Provide the current configuration revision');
    return this.request(
      `/admin/providers/connections/${uuid(id)}/resume`,
      {
        expected_revision: expectedRevision,
        ...(options?.probeBudgetCurrency ? { probe_budget_currency: options.probeBudgetCurrency } : {}),
        ...(options?.probeBudgetCapNanos !== undefined ? { probe_budget_cap_nanos: options.probeBudgetCapNanos } : {}),
        ...(options?.autoPublishStandardPrice !== undefined ? { auto_publish_standard_price: options.autoPublishStandardPrice } : {}),
        ...(options?.retailPublicationConsent !== undefined ? { retail_publication_consent: options.retailPublicationConsent } : {}),
        ...(options?.autoPublishRetailMarginBps !== undefined ? { auto_publish_retail_margin_bps: options.autoPublishRetailMarginBps } : {}),
        ...(options?.idempotencyKey ? { idempotency_key: options.idempotencyKey } : {}),
      },
      options,
    );
  }
  /** Deterministically parse a human procurement agreement expression into structured terms and explicit draft gaps. */
  parseProcurementAgreementExpression(input: { expression: string; effective_from: string; effective_until?: string | null }, options?: RequestOptions): Promise<{ data: ParsedProcurementExpression }> {
    return this.request('/admin/providers/agreements/parse', input, options);
  }
  /** List full procurement agreement schedules (active, scheduled/future, caps, monthly minimums, rebates) for a Provider. */
  listProcurementAgreements(providerId: string, query: { vendor_id?: string; include_inactive?: boolean } = {}, options?: RequestOptions): Promise<{ data: ProcurementAgreementRecord[] }> {
    const params = new URLSearchParams();
    if (query.vendor_id) params.set('vendor_id', uuid(query.vendor_id));
    if (query.include_inactive) params.set('include_inactive', 'true');
    const suffix = params.toString() ? `?${params.toString()}` : '';
    return this.request(`/admin/providers/${uuid(providerId)}/agreements${suffix}`, undefined, options);
  }
  /** Create or supersede a scoped procurement agreement with optimistic concurrency check. */
  upsertProcurementAgreement(providerId: string, input: UpsertProcurementAgreementInput, options?: RequestOptions): Promise<{ data: ProcurementAgreementRecord }> {
    return this.request(`/admin/providers/${uuid(providerId)}/agreements`, input, options);
  }
  /** Explicitly cancel a procurement agreement by revision without creating any replacement discount. */
  cancelProcurementAgreement(providerId: string, agreementId: string, expectedRevision: number, options?: RequestOptions): Promise<{ data: ProcurementAgreementRecord }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new Error('Provide the current agreement revision');
    return this.request(`/admin/providers/${uuid(providerId)}/agreements/${uuid(agreementId)}/cancel`, { expected_revision: expectedRevision }, options);
  }
  /** Read-only inspection of OpenRouter per-endpoint pricing and conditional overrides for one model (`author/slug`). */
  getOpenRouterModelEndpoints(model: string, options?: RequestOptions): Promise<{ data: Record<string, unknown> }> {
    return this.request(`/admin/providers/openrouter/endpoints?model=${encodeURIComponent(model)}`, undefined, options);
  }
  /** Read itemized provider payable breakdowns (supported vs unsupported dimensions, pinned agreement, reconciliation status). */
  listProviderEarningBreakdowns(providerId: string, query: { only_pending?: boolean; limit?: number; after?: string } = {}, options?: RequestOptions): Promise<{ data: ProviderEarningBreakdownRecord[]; next_after: string | null }> {
    const params = new URLSearchParams();
    if (query.after) params.set('after', uuid(query.after));
    if (query.only_pending) params.set('only_pending', 'true');
    if (query.limit !== undefined) params.set('limit', String(query.limit));
    const suffix = params.toString() ? `?${params.toString()}` : '';
    return this.request(`/admin/providers/${uuid(providerId)}/breakdowns${suffix}`, undefined, options);
  }
  /** Audited reconciliation of an uncertain or pending-reconciliation provider payable breakdown against supplier invoice evidence. Pass exact decimal integer strings for large nanounit values up to i64::MAX. */
  reconcileProviderAttemptBreakdown(attemptId: string, input: { reconciled_amount_nanos: string | number; variance_reason: string }, options?: RequestOptions): Promise<{ data: ProviderEarningBreakdownRecord }> {
    return this.request(`/admin/providers/attempts/${uuid(attemptId)}/reconcile`, input, options);
  }
  /** Explicit bounded discovery and idempotent private model import; no inference or billing setup. */
  importPersonalProviderModels(id: string, options?: RequestOptions): Promise<{ data: { imported: number; discovered: number }; discovery: Record<string, unknown> }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/import`, {}, options);
  }
  createSupplierCredential(input: SupplierCredentialCreateInput, options?: RequestOptions): Promise<{ data: Omit<SupplierCredential, 'supplier'> }> {
    return this.createProviderCredential(input, options);
  }

  /** Optimistic metadata update (or attaching a key to a credential-less connection). Never clears upstream health/Retry-After isolation; active key replacement requires `rotateProviderCredential` (`POST /rotate`), otherwise HTTP 409 `safe_key_rotation_required`. */
  updateProviderCredential(id: string, input: ProviderCredentialUpdateInput, options?: RequestOptions): Promise<{ data: Omit<ProviderCredential, 'supplier'> }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1) throw new Error('Provide the current configuration revision');
    return this.request(`/admin/providers/connections/${uuid(id)}`, input, options, 'PUT');
  }
  updateSupplierCredential(id: string, input: SupplierCredentialUpdateInput, options?: RequestOptions): Promise<{ data: Omit<SupplierCredential, 'supplier'> }> {
    return this.updateProviderCredential(id, input, options);
  }

  /** Retire a connection: disable new dispatch, erase the credential and disable models; history remains. */
  retireProviderCredential(id: string, options?: RequestOptions): Promise<{ data: Omit<ProviderCredential, 'supplier'> }> {
    return this.request(`/admin/providers/connections/${uuid(id)}/retire`, {}, options);
  }
  retireSupplierCredential(id: string, options?: RequestOptions): Promise<{ data: Omit<SupplierCredential, 'supplier'> }> {
    return this.retireProviderCredential(id, options);
  }

  /** Complete per-credential management inventory; availability is not commercial qualification. */
  listProviderModels(credentialId: string, options?: RequestOptions): Promise<{ data: ProviderModelAvailability[] }> {
    return this.request(`/admin/providers/connections/${uuid(credentialId)}/models`, undefined, options);
  }
  listSupplierModels(credentialId: string, options?: RequestOptions): Promise<{ data: SupplierModelAvailability[] }> {
    return this.listProviderModels(credentialId, options);
  }

  /** Create a new alias or update using its current revision. Alias ownership cannot move. */
  upsertProviderModel(credentialId: string, input: ProviderModelInput, options?: RequestOptions): Promise<{ data: ProviderModel }> {
    if (input.expected_revision !== undefined && (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1)) throw new Error('Provide the current model revision');
    return this.request(`/admin/providers/connections/${uuid(credentialId)}/models`, input, options);
  }
  upsertSupplierModel(credentialId: string, input: SupplierModelInput, options?: RequestOptions): Promise<{ data: SupplierModel }> {
    return this.upsertProviderModel(credentialId, input, options);
  }

  /** Bounded upstream catalog probe using the saved credential. Does not generate output. */
  checkProviderModel(credentialId: string, alias: string, options?: RequestOptions): Promise<{ data: ProviderModelCheck }> {
    if (!alias.trim() || alias.length > 200) throw new Error('Provide a model alias');
    return this.request(`/admin/providers/connections/${uuid(credentialId)}/check`, { alias }, options);
  }
  checkSupplierModel(credentialId: string, alias: string, options?: RequestOptions): Promise<{ data: SupplierModelCheck }> {
    return this.checkProviderModel(credentialId, alias, options);
  }

  /** Read the bounded upstream inventory; does not create aliases or configure billing. */
  discoverProviderModels(credentialId: string, options?: RequestOptions): Promise<ProviderDiscovery> {
    return this.request(`/admin/providers/connections/${uuid(credentialId)}/catalog`, undefined, options);
  }
  discoverSupplierModels(credentialId: string, options?: RequestOptions): Promise<ProviderDiscovery> {
    return this.discoverProviderModels(credentialId, options);
  }

  /** Refresh matching metadata only. Concurrent configuration changes return 409; no automatic retry. */
  refreshProviderCatalog(credentialId: string, options?: RequestOptions): Promise<{ updated: number }> {
    return this.request(`/admin/providers/connections/${uuid(credentialId)}/catalog`, {}, options);
  }
  refreshSupplierCatalog(credentialId: string, options?: RequestOptions): Promise<{ updated: number }> {
    return this.refreshProviderCatalog(credentialId, options);
  }

  /** Platform-only safe-failure state; reading does not probe or reset the credential. */
  getProviderCooldown(providerId: string, options?: RequestOptions): Promise<{ data: ProviderCooldown }> {
    return this.request(`/admin/providers/connections/${uuid(providerId)}/cooldown`, undefined, options);
  }
  getVendorCooldown(vendorId: string, options?: RequestOptions): Promise<{ data: VendorCooldown }> {
    return this.getProviderCooldown(vendorId, options);
  }
  /**
   * Manual cooldown clearing without new valid execution evidence is rejected by the gateway
   * with HTTP 409 `verification_evidence_required`. Use `probeVendorModelHealth` with explicit
   * single-run budget authorization to verify recovery.
   */
  clearProviderCooldown(providerId: string, options?: RequestOptions): Promise<{ data: ProviderCooldown }> {
    return this.request(`/admin/providers/connections/${uuid(providerId)}/cooldown`, undefined, options, 'DELETE');
  }
  clearVendorCooldown(vendorId: string, options?: RequestOptions): Promise<{ data: VendorCooldown }> {
    return this.clearProviderCooldown(vendorId, options);
  }
  /** Platform-only per-model upstream health observations for a Provider connection. */
  listVendorModelHealth(vendorId: string, options?: RequestOptions): Promise<{ data: VendorModelHealthEntry[]; recovery?: ProviderRateRecovery | null }> {
    return this.request(`/admin/providers/connections/${uuid(vendorId)}/health`, undefined, options);
  }
  setProviderRateRecovery(vendorId: string, input: ProviderRateRecoveryInput, options?: RequestOptions): Promise<{ data: ProviderRateRecovery }> {
    return this.request(`/admin/providers/connections/${uuid(vendorId)}/recovery`, input, options, 'PUT');
  }
  /** Platform-only single-run budgeted live health verification probe with explicit authorization and idempotency key. */
  probeVendorModelHealth(
    vendorId: string,
    input: ProbeVendorModelHealthInput,
    options?: RequestOptions,
  ): Promise<{ data: ProbeVendorModelHealthResult }> {
    return this.request(`/admin/providers/connections/${uuid(vendorId)}/health`, input, options, 'POST');
  }

  /** Private platform accounting. Follow next_before for older expenses. */
  listProviderProbeExpenses(connectionId: string, query: { status?: 'pending' | 'reconciled'; before?: string } = {}, options?: RequestOptions): Promise<{ data: ProviderProbeExpense[]; next_before: string | null }> {
    const params = new URLSearchParams();
    if (query.status !== undefined) params.set('status', query.status);
    if (query.before !== undefined) params.set('before', uuid(query.before));
    const suffix = params.toString();
    return this.request(`/admin/providers/connections/${uuid(connectionId)}/expenses${suffix ? `?${suffix}` : ''}`, undefined, options);
  }
  /** Record a confirmed Provider receipt. Never resends a probe or changes route eligibility. */
  reconcileProviderProbeExpense(connectionId: string, expenseId: string, receipt: ProviderProbeReceipt, options?: RequestOptions): Promise<{ data: ProviderProbeReconciliation }> {
    return this.request(`/admin/providers/connections/${uuid(connectionId)}/expenses/${uuid(expenseId)}/reconcile`, receipt, options, 'POST');
  }

  /** Platform-only operational evidence. Follow next_before for older incidents. */
  listProviderConnectionIncidents(connectionId: string, before?: string, options?: RequestOptions): Promise<{ data: ProviderConnectionIncident[]; next_before: string | null }> {
    if (before !== undefined && !/^incident-[1-9][0-9]*$/.test(before)) throw new TypeError('Use the incident reference from the next page cursor');
    const query = before === undefined ? '' : `?before=${encodeURIComponent(before)}`;
    return this.request(`/admin/providers/connections/${uuid(connectionId)}/incidents${query}`, undefined, options);
  }

  /** Platform-only incident routing; the connection identifier is not a user-facing label. */
  resolveIncidentConnection(reference: string, options?: RequestOptions): Promise<{ data: { connection_id: string } }> {
    if (!/^incident-[1-9][0-9]*$/.test(reference)) throw new TypeError('Use a valid incident reference');
    return this.request(`/admin/incidents/${encodeURIComponent(reference)}/connection`, undefined, options);
  }

  /** Models with recorded active incidents in this authorized workspace only. */
  listWorkspaceIncidents(workspaceId: string, options?: RequestOptions & { after?: { model: string; owner_funded: boolean } }): Promise<{ data: { model: string; owner_funded: boolean }[]; more: boolean; notifications: WorkspaceIncidentNotifications }> {
    const { after, ...requestOptions } = options ?? {};
    const cursor = after ? '?' + new URLSearchParams({ after_model: after.model, after_owner_funded: String(after.owner_funded) }) : '';
    return this.request(`/workspaces/${uuid(workspaceId)}/incidents${cursor}`, undefined, requestOptions);
  }

  listConnectionIncidents(page: { status?: 'active' | 'resolved'; before?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: PlatformConnectionIncident[]; next_before: string | null; coverage: { request_observed: true; proactive_probe: 'not_configured' } }> {
    if (page.before !== undefined && !/^incident-[1-9][0-9]*$/.test(page.before)) throw new TypeError('Use the incident reference from the next page cursor');
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 50)) throw new TypeError('Use an integer incident page limit between 1 and 50');
    const query = new URLSearchParams();
    if (page.status !== undefined) query.set('status', page.status);
    if (page.before !== undefined) query.set('before', page.before);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    return this.request(`/admin/incidents${query.size ? `?${query}` : ''}`, undefined, options);
  }

  getProviderRequestRateLimit(providerId: string, options?: RequestOptions): Promise<{ data: ProviderRequestRateLimit }> {
    return this.request(`/admin/providers/connections/${uuid(providerId)}/request-rate-limit`, undefined, options);
  }
  getVendorRequestRateLimit(vendorId: string, options?: RequestOptions): Promise<{ data: VendorRequestRateLimit }> {
    return this.getProviderRequestRateLimit(vendorId, options);
  }

  /** Null removes the rate limit; zero denies dispatch. Credential edits preserve this independent policy. */
  setProviderRequestRateLimit(providerId: string, input: { requests_per_minute: number | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: ProviderRequestRateLimit }> {
    if (input.requests_per_minute !== null && (!Number.isInteger(input.requests_per_minute) || input.requests_per_minute < 0 || input.requests_per_minute > 1_000_000)) throw new TypeError('Use an integer request limit from 0 to 1000000, or explicit null');
    if (typeof input.expected_revision !== 'string' || !/^\d+$/.test(input.expected_revision) || BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    return this.request(`/admin/providers/connections/${uuid(providerId)}/request-rate-limit`, { requests_per_minute: input.requests_per_minute, expected_revision: input.expected_revision }, options, 'PUT');
  }
  setVendorRequestRateLimit(vendorId: string, input: { requests_per_minute: number | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: VendorRequestRateLimit }> {
    return this.setProviderRequestRateLimit(vendorId, input, options);
  }

  listProviderRequestRateLimitHistory(providerId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ProviderRequestRateLimitRevision[] }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/admin/providers/connections/${uuid(providerId)}/request-rate-limit/history${params.size ? `?${params}` : ''}`, undefined, options);
  }
  listVendorRequestRateLimitHistory(vendorId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: VendorRequestRateLimitRevision[] }> {
    return this.listProviderRequestRateLimitHistory(vendorId, query, options);
  }

  getKeyRequestRateLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeyRequestRateLimit }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/request-rate-limit`, undefined, options);
  }

  /** Null removes the rate limit; zero denies dispatch. Secret rotation preserves the policy. */
  setKeyRequestRateLimit(scope: TenantScope, keyId: string, input: { requests_per_minute: number | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (input.requests_per_minute !== null && (!Number.isInteger(input.requests_per_minute) || input.requests_per_minute < 0 || input.requests_per_minute > 1_000_000)) throw new TypeError('Use an integer request limit from 0 to 1000000, or explicit null');
    if (typeof input.expected_revision !== 'string' || !/^\d+$/.test(input.expected_revision) || BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/request-rate-limit`, { requests_per_minute: input.requests_per_minute, expected_revision: input.expected_revision }, options, 'PUT');
  }

  listKeyRequestRateLimitHistory(scope: TenantScope, keyId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: KeyRequestRateLimitRevision[] }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/request-rate-limit/history${params.size ? `?${params}` : ''}`, undefined, options);
  }


  getKeyTokenRateLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeyTokenRateLimit }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/token-rate-limit`, undefined, options);
  }

  /** Null removes the rate limit; zero denies dispatch. Secret rotation preserves the policy. */
  setKeyTokenRateLimit(scope: TenantScope, keyId: string, input: { tokens_per_minute: number | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (input.tokens_per_minute !== null && (!Number.isInteger(input.tokens_per_minute) || input.tokens_per_minute < 0 || input.tokens_per_minute > 1_000_000_000_000)) throw new TypeError('Use an integer token budget from 0 to 1000000000000, or explicit null');
    if (typeof input.expected_revision !== 'string' || !/^\d+$/.test(input.expected_revision) || BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/token-rate-limit`, { tokens_per_minute: input.tokens_per_minute, expected_revision: input.expected_revision }, options, 'PUT');
  }

  listKeyTokenRateLimitHistory(scope: TenantScope, keyId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: KeyTokenRateLimitRevision[] }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/token-rate-limit/history${params.size ? `?${params}` : ''}`, undefined, options);
  }


  /** Read current unresolved capacity across a key's rotation lineage; never releases it. */
  listKeyCapacityRequests(scope: TenantScope, keyId: string, query: { kind?: 'concurrency' | 'tokens'; after?: string; limit?: number } = {}, options?: RequestOptions): Promise<KeyCapacityPage> {
    const params = new URLSearchParams();
    if (query.kind !== undefined) {
      if (!['concurrency', 'tokens'].includes(query.kind)) throw new TypeError('Invalid capacity kind');
      params.set('kind', query.kind);
    }
    if (query.after !== undefined) params.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid capacity page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/capacity${params.size ? `?${params}` : ''}`, undefined, options);
  }

  getKeyConcurrencyLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeyConcurrencyLimit }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/concurrency-limit`, undefined, options);
  }

  /** Null removes the concurrency limit; zero denies dispatch. Secret rotation preserves the policy. */
  setKeyConcurrencyLimit(scope: TenantScope, keyId: string, input: { max_concurrent_requests: number | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (input.max_concurrent_requests !== null && (!Number.isInteger(input.max_concurrent_requests) || input.max_concurrent_requests < 0 || input.max_concurrent_requests > 10_000)) throw new TypeError('Use an integer request limit from 0 to 10000, or explicit null');
    if (typeof input.expected_revision !== 'string' || !/^\d+$/.test(input.expected_revision) || BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/concurrency-limit`, { max_concurrent_requests: input.max_concurrent_requests, expected_revision: input.expected_revision }, options, 'PUT');
  }

  listKeyConcurrencyLimitHistory(scope: TenantScope, keyId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: KeyConcurrencyLimitRevision[] }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/concurrency-limit/history${params.size ? `?${params}` : ''}`, undefined, options);
  }


  /** Platform-administrator candidate pool; customer permissions remain attached to its alias. */
  getModelRoutePool(alias: string, options?: RequestOptions): Promise<{ data: ModelRoutePool }> {
    return this.apiRequest(`/admin/routing/${poolReference(alias)}`, undefined, options);
  }

  /** Platform-only live keyset traversal; retain next_after as the next query's after. */
  listModelRoutePools(query: { after?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: ModelRoutePool[]; has_more: boolean; next_after: string | null }> {
    const params = new URLSearchParams();
    if (query.after !== undefined) {
      if (!/^[!-~]{1,200}$/.test(query.after)) throw new TypeError('Use an ASCII pool alias cursor');
      params.set('after', query.after);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid pool page size');
      params.set('limit', String(query.limit));
    }
    return this.apiRequest(`/admin/routing${params.size ? `?${params}` : ''}`, undefined, options);
  }

  /** Iterate the live pool directory, preserving alias cursors and platform authority. */
  iterateModelRoutePools(query: { after?: string; limit?: number } = {}, options: RequestOptions = {}): AsyncGenerator<ModelRoutePool> {
    return iterateCursorItems(async after => {
      const page = await this.listModelRoutePools({ ...query, after }, options);
      return { data: page.data, nextCursor: page.next_after, hasMore: page.has_more };
    }, query.after, options.signal);
  }

  setModelRoutePool(input: ModelRoutePoolInput, options?: RequestOptions): Promise<{ data: { revision: number } }> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 0) throw new TypeError('Use an exact nonnegative pool revision');
    return this.apiRequest('/admin/routing', input, options, 'PUT');
  }

  listModelRoutePoolHistory(alias: string, beforeRevision?: number, options?: RequestOptions): Promise<{ data: ModelRoutePoolRevision[] }> {
    const query = new URLSearchParams();
    if (beforeRevision !== undefined) {
      if (!Number.isSafeInteger(beforeRevision) || beforeRevision < 1) throw new TypeError('Use a positive pool history revision');
      query.set('before_revision', String(beforeRevision));
    }
    return this.apiRequest(`/admin/routing/${poolReference(alias)}/history${query.size ? `?${query}` : ''}`, undefined, options);
  }

  /** Dry-run routing evaluation for a Model Pool without dispatching upstream inference. */
  previewModelRoutePool(alias: string, input: ModelRoutePoolPreviewInput, options?: RequestOptions): Promise<{ data: ModelRoutePoolPreviewResult }> {
    if (!['chat', 'responses', 'messages', 'embeddings', 'generate_content'].includes(input.protocol)) {
      throw new TypeError('Use a supported preview protocol');
    }
    return this.apiRequest(`/admin/routing/${poolReference(alias)}/preview`, input, options, 'POST');
  }

  /** Audit pool pricing readiness, candidate margin health, and observed routing traffic distribution. */
  auditModelRoutePool(alias: string, query: { days?: number } = {}, options?: RequestOptions): Promise<{ data: ModelRoutePoolAudit }> {
    const params = new URLSearchParams();
    if (query.days !== undefined) {
      if (!Number.isInteger(query.days) || query.days < 1 || query.days > 365) {
        throw new TypeError('Choose an audit window from 1 to 365 days');
      }
      params.set('days', String(query.days));
    }
    return this.apiRequest(`/admin/routing/${poolReference(alias)}/audit${params.size ? `?${params}` : ''}`, undefined, options);
  }

  listKeySpendingLimits(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: KeySpendingAccount[] }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/spending-limit`, undefined, options);
  }

  /** Owner-only customer cap. Rotation shares this limit and its lifetime commitments. */
  setKeySpendingLimit(scope: TenantScope, keyId: string, currency: string, input: { limit_nanos: string | null; expected_revision: string }, options?: RequestOptions): Promise<{ data: { revision: string } }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const exact = (value: unknown, maximum: bigint) => typeof value === 'string' && /^\d+$/.test(value) && BigInt(value) <= maximum;
    if ((input.limit_nanos !== null && !exact(input.limit_nanos, 9223372036854775807n)) || !exact(input.expected_revision, 9223372036854775806n)) throw new TypeError('Use exact nonnegative amounts and revision; null explicitly restores unlimited');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/spending-limit/${encodeURIComponent(currency)}`, { limit_nanos: input.limit_nanos, expected_revision: input.expected_revision }, options, 'PUT');
  }

  listKeySpendingLimitHistory(scope: TenantScope, keyId: string, currency: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: KeySpendingLimitRevision[] }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/spending-limit/${encodeURIComponent(currency)}/history${params.size ? `?${params}` : ''}`, undefined, options);
  }

  /** Currency discovery exposes this workspace's commitments, never company funds. */
  listWorkspaceSpendingLimits(
    scope: TenantScope,
    options?: RequestOptions & { timezone?: string },
  ): Promise<{ data: WorkspaceSpendingAccount[] }> {
    const query = options?.timezone ? `?timezone=${encodeURIComponent(options.timezone)}` : '';
    return this.request(`/workspaces/${uuid(scope.projectId)}/spending-limit${query}`, undefined, options);
  }

  getWorkspaceSpendingLimit(scope: TenantScope, currency: string, options?: RequestOptions): Promise<{ data: WorkspaceSpendingLimit | null }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    return this.request(`/workspaces/${uuid(scope.projectId)}/spending-limit/${encodeURIComponent(currency)}`, undefined, options);
  }

  /** Owner-only retail limit; never changes company funds or procurement budgets. */
  setWorkspaceSpendingLimit(
    scope: TenantScope,
    currency: string,
    input: { limit_nanos?: string; monthly_limit_nanos?: string; monthly_timezone?: string; expected_revision: string },
    options?: RequestOptions,
  ): Promise<{ data: { revision: string } }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const exact = (value: unknown, maximum: bigint) => typeof value === 'string' && /^\d+$/.test(value) && BigInt(value) <= maximum;
    if (!exact(input.expected_revision, 9223372036854775806n)) throw new TypeError('Use exact nonnegative amounts and revision');
    if (input.limit_nanos === undefined && input.monthly_limit_nanos === undefined) {
      throw new TypeError('Use exact nonnegative amounts and revision');
    }
    if (input.limit_nanos !== undefined && !exact(input.limit_nanos, 9223372036854775807n)) {
      throw new TypeError('Use exact nonnegative amounts and revision');
    }
    if (input.monthly_limit_nanos !== undefined && !exact(input.monthly_limit_nanos, 9223372036854775807n)) {
      throw new TypeError('Use exact nonnegative amounts and revision');
    }
    const payload: Record<string, unknown> = { expected_revision: input.expected_revision };
    if (input.limit_nanos !== undefined) payload.limit_nanos = input.limit_nanos;
    if (input.monthly_limit_nanos !== undefined) payload.monthly_limit_nanos = input.monthly_limit_nanos;
    if (input.monthly_timezone !== undefined) payload.monthly_timezone = input.monthly_timezone;
    return this.request(`/workspaces/${uuid(scope.projectId)}/spending-limit/${encodeURIComponent(currency)}`, payload, options, 'PUT');
  }

  listWorkspaceSpendingLimitHistory(scope: TenantScope, currency: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: WorkspaceSpendingLimitRevision[]; next_before_revision: string | null }> {
    if (!/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use an uppercase currency code');
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/spending-limit/${encodeURIComponent(currency)}/history${params.size ? `?${params}` : ''}`, undefined, options);
  }

  /** Explicit Credits workspace cap and commitment; preserved monetary caps block Credits admission until configured. */
  getWorkspaceCustomerUnitSpendingLimit(scope: TenantScope | string, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimit }> {
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/units/limit`
      : `/workspaces/${uuid(scope.projectId)}/units/limit`;
    return typeof scope === 'string' ? this.apiRequest(path, undefined, options) : this.request(path, undefined, options);
  }

  /** Owner-only Credits workspace cap or explicit null for unlimited. Preserves monetary limits for currency mode. */
  setWorkspaceCustomerUnitSpendingLimit(scope: TenantScope | string, input: CustomerUnitSpendingLimitInput, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimitRevision }> {
    if (input.limit_atoms !== null) unitInteger(input.limit_atoms);
    unitInteger(input.expected_revision);
    if (BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    uuid(input.idempotency_key);
    const body = { limit_atoms: input.limit_atoms, expected_revision: input.expected_revision, idempotency_key: input.idempotency_key };
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/units/limit`
      : `/workspaces/${uuid(scope.projectId)}/units/limit`;
    return typeof scope === 'string' ? this.apiRequest(path, body, options, 'PUT') : this.request(path, body, options, 'PUT');
  }

  listWorkspaceCustomerUnitSpendingLimitHistory(scope: TenantScope | string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimitRevision[]; next_before_revision: string | null }> {
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    const suffix = params.size ? `?${params}` : '';
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/units/limit/history${suffix}`
      : `/workspaces/${uuid(scope.projectId)}/units/limit/history${suffix}`;
    return typeof scope === 'string' ? this.apiRequest(path, undefined, options) : this.request(path, undefined, options);
  }

  /** Explicit Credits API-key cap and commitment across rotations; preserved monetary caps block Credits admission until configured. */
  getKeyCustomerUnitSpendingLimit(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimit }> {
    const validKey = uuid(keyId);
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/keys/${validKey}/units/limit`
      : `/workspaces/${uuid(scope.projectId)}/keys/${validKey}/units/limit`;
    return typeof scope === 'string' ? this.apiRequest(path, undefined, options) : this.request(path, undefined, options);
  }

  /** Owner-only Credits API-key cap or explicit null for unlimited across the key's rotation lineage. */
  setKeyCustomerUnitSpendingLimit(scope: TenantScope | string, keyId: string, input: CustomerUnitSpendingLimitInput, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimitRevision }> {
    const validKey = uuid(keyId);
    if (input.limit_atoms !== null) unitInteger(input.limit_atoms);
    unitInteger(input.expected_revision);
    if (BigInt(input.expected_revision) > 9223372036854775806n) throw new TypeError('Use an exact nonnegative revision');
    uuid(input.idempotency_key);
    const body = { limit_atoms: input.limit_atoms, expected_revision: input.expected_revision, idempotency_key: input.idempotency_key };
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/keys/${validKey}/units/limit`
      : `/workspaces/${uuid(scope.projectId)}/keys/${validKey}/units/limit`;
    return typeof scope === 'string' ? this.apiRequest(path, body, options, 'PUT') : this.request(path, body, options, 'PUT');
  }

  listKeyCustomerUnitSpendingLimitHistory(scope: TenantScope | string, keyId: string, query: { beforeRevision?: string; limit?: number } = {}, options?: RequestOptions): Promise<{ data: CustomerUnitSpendingLimitRevision[]; next_before_revision: string | null }> {
    const validKey = uuid(keyId);
    const params = new URLSearchParams();
    if (query.beforeRevision !== undefined) {
      if (!/^\d+$/.test(query.beforeRevision) || BigInt(query.beforeRevision) < 1n || BigInt(query.beforeRevision) > 9223372036854775807n) throw new TypeError('Invalid history revision');
      params.set('before_revision', query.beforeRevision);
    }
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Invalid history page size');
      params.set('limit', String(query.limit));
    }
    const suffix = params.size ? `?${params}` : '';
    const path = typeof scope === 'string'
      ? `/workspaces/${uuid(scope)}/keys/${validKey}/units/limit/history${suffix}`
      : `/workspaces/${uuid(scope.projectId)}/keys/${validKey}/units/limit/history${suffix}`;
    return typeof scope === 'string' ? this.apiRequest(path, undefined, options) : this.request(path, undefined, options);
  }

  /** Immutable metadata only; excludes policy patterns and internal actor identifiers. */
  listWorkspaceGuardrailHistory(scope: TenantScope, beforeRevision?: number, options?: RequestOptions): Promise<{ data: Array<{ revision: number; policy_name: string; active: boolean; actor_name: string; activated_at: string; restored_from_revision: number | null }>; next_cursor: number | null }> {
    if (beforeRevision !== undefined && (!Number.isSafeInteger(beforeRevision) || beforeRevision < 1)) throw new Error('Invalid policy history cursor');
    const suffix = beforeRevision === undefined ? '' : `?before_revision=${beforeRevision}`;
    return this.request(`${this.guardrailsPath(scope)}/history${suffix}`, undefined, options);
  }

  getWorkspaceGuardrailRevision(scope: TenantScope, revision: number, options?: RequestOptions): Promise<{ data: { revision: number; policy: GuardrailPolicy } }> {
    if (!Number.isSafeInteger(revision) || revision < 1) throw new Error('Invalid policy revision');
    return this.request(`${this.guardrailsPath(scope)}/revisions/${encodeURIComponent(String(revision))}`, undefined, options);
  }

  /** Creates a new active revision from an existing one; stale heads conflict without retries. */
  rollbackWorkspaceGuardrail(scope: TenantScope, expectedRevision: number, targetRevision: number, options?: RequestOptions): Promise<{ revision: number; restored_from_revision: number }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1 || !Number.isSafeInteger(targetRevision) || targetRevision < 1 || targetRevision > expectedRevision) throw new Error('Invalid rollback revision');
    return this.request(`${this.guardrailsPath(scope)}/rollback`, { expected_revision: expectedRevision, target_revision: targetRevision }, options);
  }

  getKeyGuardrail(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{ data: { assignment_revision: number; policy_revision: number | null; mode: KeyGuardrailMode; policy: GuardrailPolicy | null } | null }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/guardrail`, undefined, options);
  }

  assignKeyGuardrail(scope: TenantScope, keyId: string, policyRevision: number, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{ assignment_revision: number }> {
    if (!Number.isSafeInteger(policyRevision) || policyRevision < 1 || !Number.isSafeInteger(expectedAssignmentRevision) || expectedAssignmentRevision < 0) throw new Error('Invalid policy or assignment revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/guardrail`, { mode: 'fixed', policy_revision: policyRevision, expected_assignment_revision: expectedAssignmentRevision }, options, 'PUT');
  }

  /** Follow the workspace's active policy; later activations apply without re-pinning this key. */
  followActiveKeyGuardrail(scope: TenantScope, keyId: string, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{ assignment_revision: number }> {
    if (!Number.isSafeInteger(expectedAssignmentRevision) || expectedAssignmentRevision < 0) throw new Error('Invalid assignment revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/guardrail`, { mode: 'active', expected_assignment_revision: expectedAssignmentRevision }, options, 'PUT');
  }

  listKeyGuardrailHistory(scope: TenantScope, keyId: string, beforeAssignmentRevision?: number, options?: RequestOptions): Promise<{ data: Array<{ assignment_revision: number; policy_revision: number | null; mode: KeyGuardrailMode; policy_name: string | null; actor_name: string; created_at: string }>; next_cursor: number | null }> {
    if (beforeAssignmentRevision !== undefined && (!Number.isSafeInteger(beforeAssignmentRevision) || beforeAssignmentRevision < 1)) throw new Error('Invalid assignment history cursor');
    const suffix = beforeAssignmentRevision === undefined ? '' : `?before_assignment_revision=${beforeAssignmentRevision}`;
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/guardrail/history${suffix}`, undefined, options);
  }

  clearKeyGuardrail(scope: TenantScope, keyId: string, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{ assignment_revision: number }> {
    if (!Number.isSafeInteger(expectedAssignmentRevision) || expectedAssignmentRevision < 1) throw new Error('Invalid assignment revision');
    return this.request(`/workspaces/${uuid(scope.projectId)}/keys/${uuid(keyId)}/guardrail`, { mode: 'fixed', policy_revision: null, expected_assignment_revision: expectedAssignmentRevision }, options, 'PUT');
  }

  activateWorkspaceGuardrail(scope: TenantScope, expectedRevision: number, policy: GuardrailPolicy, options?: RequestOptions): Promise<{ revision: number }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 0) throw new Error('expectedRevision must be a nonnegative safe integer');
    return this.request(this.guardrailsPath(scope), { expected_revision: expectedRevision, policy }, options, 'PUT');
  }

  previewWorkspaceGuardrail(scope: TenantScope, policy: GuardrailPolicy, model: string, provider: string, options?: RequestOptions): Promise<GuardrailPreview> {
    return this.request(`${this.guardrailsPath(scope)}/preview`, { policy, model, provider }, options);
  }

  /** Synthetic local test only: no policy activation or inference dispatch. */
  previewGuardrailInput(scope: TenantScope, input: GuardrailInputTest, options?: RequestOptions): Promise<GuardrailInputTestResult> {
    if (!['chat', 'responses', 'embeddings'].includes(input.protocol)) throw new Error('Unsupported input protocol');
    if (!Array.isArray(input.rules) || input.rules.length > 32) throw new Error('At most 32 input rules are supported');
    for (const rule of input.rules) {
      const custom = typeof rule.pattern === 'string' && rule.pattern.length > 0 && new TextEncoder().encode(rule.pattern).length <= 4096 && rule.preset === undefined;
      const preset = rule.pattern === undefined && ['email_v1', 'api_key_prefix_v1', 'niu_api_key_v1'].includes(rule.preset ?? '');
      if ((!custom && !preset) || !['block', 'redact'].includes(rule.action)) throw new Error('Invalid input rule');
    }
    return this.request(`${this.guardrailsPath(scope)}/input-preview`, input, options);
  }

  /** Synthetic local test only: no policy activation or inference dispatch. */
  previewGuardrailOutput(scope: TenantScope, input: GuardrailOutputTest, options?: RequestOptions): Promise<GuardrailOutputTestResult> {
    if (input.mode !== undefined && !['buffered_full', 'observe_only'].includes(input.mode)) throw new Error('Unsupported output mode');
    if (!['chat', 'responses'].includes(input.protocol)) throw new Error('Unsupported output protocol');
    if (!Array.isArray(input.rules) || input.rules.length < 1 || input.rules.length > 32) throw new Error('Output preview requires 1–32 rules');
    for (const rule of input.rules) {
      const custom = typeof rule.pattern === 'string' && rule.pattern.length > 0 && new TextEncoder().encode(rule.pattern).length <= 4096 && rule.preset === undefined;
      const preset = rule.pattern === undefined && ['email_v1', 'api_key_prefix_v1', 'niu_api_key_v1'].includes(rule.preset ?? '');
      if ((!custom && !preset) || !['block', 'redact'].includes(rule.action)) throw new Error('Invalid output rule');
    }
    return this.request(`${this.guardrailsPath(scope)}/output-preview`, input, options);
  }

  private guardrailsPath(scope: TenantScope): string {
    return `/workspaces/${uuid(scope.projectId)}/guardrails`;
  }

  /** Read the actor's mutable Video composer; unavailable saved keys confer no action grant. */
  getVideoComposerDraft(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<VideoComposerDraftState> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/video/draft`, undefined, options);
  }

  /** Revision-checked partial save or null clear, with a 30-day inactivity TTL.
   * Never estimates, inspects, reserves funds or submits inference. */
  saveVideoComposerDraft(scope: TenantScope | WorkspaceScope, payload: VideoComposerDraftPayload | null, expectedRevision: number, options?: RequestOptions): Promise<VideoComposerDraftState> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 0 || expectedRevision >= Number.MAX_SAFE_INTEGER - 1) throw new TypeError('Invalid Video composer draft revision');
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/video/draft`, {expected_revision: expectedRevision, payload}, options, 'PUT');
  }

  /** Load the saved workspace draft; browser storage is only a disposable cache. */
  getChatDraft(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<ChatDraftState> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/draft`, undefined, options);
  }

  /** Save or clear at the last read revision; conflicts require explicit reload and reconciliation. */
  saveChatDraft(scope: TenantScope | WorkspaceScope, payload: ChatDraftPayload | null, expectedRevision: number, options?: RequestOptions): Promise<ChatDraftState> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 0) throw new TypeError('Invalid Chat draft revision');
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/draft`, { expected_revision: expectedRevision, payload }, options, 'PUT');
  }

  /** Compatibility view of the latest 100 sessions. Use iterateChatSessions for full history. */
  listChatSessions(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<{ data: ChatSession[] }> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats`, undefined, options);
  }

  /** Continuation over the owner's recent sessions; a moved cursor requires restarting. */
  listChatSessionPage(scope: TenantScope | WorkspaceScope, query: ChatSessionPageQuery = {}, options?: RequestOptions): Promise<ChatSessionPage> {
    const limit = query.limit ?? 50;
    if (!Number.isSafeInteger(limit) || limit < 1 || limit > 100) throw new TypeError('Chat page limit must be 1..100');
    if (query.archived !== undefined && typeof query.archived !== 'boolean') throw new TypeError('archived must be a boolean');
    if (query.after !== undefined && !/^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}:[0-9a-fA-F]{64}$/.test(query.after)) throw new TypeError('Invalid Chat page cursor');
    const params = new URLSearchParams({ limit: String(limit) });
    if (query.archived !== undefined) params.set('archived', String(query.archived));
    if (query.after !== undefined) params.set('after', query.after);
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats?${params}`, undefined, options);
  }

  /** Live owner-scoped history. Short pages may continue; a stale cursor surfaces its 409. */
  iterateChatSessions(scope: TenantScope | WorkspaceScope, query: ChatSessionPageQuery = {}, options: RequestOptions = {}): AsyncGenerator<ChatSession> {
    return iterateCursorItems(async after => {
      const page = await this.listChatSessionPage(scope, { ...query, after }, options);
      return { data: page.data, nextCursor: page.next_cursor };
    }, query.after, options.signal);
  }

  /** Compatibility view of the latest 100 archived sessions. */
  listArchivedChatSessions(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<{ data: ChatSession[] }> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats?archived=true`, undefined, options);
  }

  setChatSessionArchived(scope: TenantScope | WorkspaceScope, sessionId: string, archived: boolean, options?: RequestOptions): Promise<void> {
    if (typeof archived !== 'boolean') throw new Error('archived must be a boolean');
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}/archive`, { archived }, options, 'PUT');
  }

  /** Restore one complete owned conversation without walking recent history pages. */
  getChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<{ data: ChatSession; archived: boolean; revision: string; guardedWrites: boolean }> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}`, undefined, options);
  }

  exportChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<ChatExport> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}/export`, undefined, options);
  }

  saveChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, session: ChatSession, options?: RequestOptions): Promise<{ saved: boolean; reference?: string | null }> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}`, session, options, 'PUT');
  }

  /** Null creates only; a read revision atomically protects an update from stale clients. */
  async saveChatSessionIfCurrent(scope: TenantScope | WorkspaceScope, sessionId: string, session: ChatSession, expectedRevision: string | null, options?: RequestOptions): Promise<{ saved: boolean; revision: string; guardedWrites: true }> {
    if (expectedRevision !== null && (typeof expectedRevision !== 'string' || !/^[1-9][0-9]*$/.test(expectedRevision) || BigInt(expectedRevision) > 9223372036854775807n)) throw new TypeError('Invalid Chat write revision');
    const result = await this.apiRequest<{ saved: boolean; revision: string; guardedWrites: true }>(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}`, { ...session, expectedRevision }, options, 'PUT');
    if (result.saved !== true || result.guardedWrites !== true || typeof result.revision !== 'string' || !/^[1-9][0-9]*$/.test(result.revision) || BigInt(result.revision) > 9223372036854775807n) throw new Error('Gateway did not confirm guarded Chat writes. A save may have occurred; reload before retrying.');
    return result;
  }

  deleteChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<void> {
    return this.apiRequest(`/workspaces/${workspaceId(scope)}/chats/${uuid(sessionId)}`, undefined, options, 'DELETE');
  }

  getProviderAssociation(configurationId: string, options?: RequestOptions): Promise<{ data: { id: string; name: string } | null }> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/supplier`, undefined, options);
  }

  getSupplierAssociation(configurationId: string, options?: RequestOptions): Promise<{ data: { id: string; name: string } | null }> {
    return this.getProviderAssociation(configurationId, options);
  }

  associateProvider(configurationId: string, providerId: string, expectedRevision: number, options?: RequestOptions): Promise<void> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new Error('expectedRevision must be a positive safe integer');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/supplier`, {
      supplier_id: uuid(providerId), expected_revision: expectedRevision,
    }, options, 'PUT');
  }

  associateSupplier(configurationId: string, supplierId: string, expectedRevision: number, options?: RequestOptions): Promise<void> {
    return this.associateProvider(configurationId, supplierId, expectedRevision, options);
  }

  /** Platform-only fixed Ark operation; use getAssetGroupRequest for saved status.
   * Never automatically retry an uncertain upstream creation with a new key.
   */
  createOrdinaryAssetGroup(configurationId: string, input: OrdinaryAssetGroupInput, options?: RequestOptions): Promise<{data: {id: string; status: 'dispatching' | 'uncertain' | 'succeeded'}}> {
    if ([input.vendor_revision, input.credential_revision].some(value => !Number.isSafeInteger(value) || value < 1)) throw new TypeError('Asset revisions must be positive safe integers');
    if (typeof input.name !== 'string' || !input.name.trim() || [...input.name].length > 64 || /\p{Cc}/u.test(input.name)) throw new TypeError('Invalid ordinary asset group name');
    if (input.description !== undefined && (typeof input.description !== 'string' || [...input.description].length > 300 || /\p{Cc}/u.test(input.description.replace(/[\n\r\t]/g, '')))) throw new TypeError('Invalid ordinary asset group description');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/groups`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      idempotency_key: uuid(input.idempotency_key), vendor_revision: input.vendor_revision,
      credential_revision: input.credential_revision, name: input.name,
      ...(input.description === undefined ? {} : {description: input.description}),
    }, options);
  }

  /** Encrypt a metadata patch for the saved original group. This never dispatches.
   * Reuse update_id only for the identical patch; omitted fields stay unchanged.
   */
  prepareOrdinaryAssetGroupUpdate(configurationId: string, input: OrdinaryAssetGroupUpdateInput, options?: RequestOptions): Promise<{data: OrdinaryAssetGroupUpdatePreparation}> {
    if (input.name === undefined && input.description === undefined) throw new TypeError('An ordinary asset group metadata patch is required');
    if (input.name !== undefined && (typeof input.name !== 'string' || !input.name.trim() || [...input.name].length > 64 || /\p{Cc}/u.test(input.name))) throw new TypeError('Invalid ordinary asset group name');
    if (input.description !== undefined && (typeof input.description !== 'string' || [...input.description].length > 300 || /\p{Cc}/u.test(input.description.replace(/[\n\r\t]/g, '')))) throw new TypeError('Invalid ordinary asset group description');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-updates`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      intent_id: uuid(input.intent_id), update_id: uuid(input.update_id),
      ...(input.name === undefined ? {} : {name: input.name}),
      ...(input.description === undefined ? {} : {description: input.description}),
    }, options);
  }

  /** Explicit one-shot dispatch. Uncertainty must never be retried automatically.
   * Caller cancellation does not cancel claimed work. Both outcomes need read-back.
   */
  dispatchOrdinaryAssetGroupUpdate(configurationId: string, updateId: string, scope: TenantScope, options?: RequestOptions): Promise<{data: {update_id: string; status: 'acknowledged' | 'uncertain'; reconciliation_required: true}}> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-updates/${uuid(updateId)}/dispatch`, {
      organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId),
    }, options);
  }

  /** Fresh authorized read-back; mismatch and uncertainty preserve the hold. */
  reconcileOrdinaryAssetGroupUpdate(configurationId: string, updateId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<{data: {update_id: string; status: 'reconciled'; reconciliation_required: false}}> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-updates/${uuid(updateId)}/reconcile`, {
      organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId), read_id: uuid(readId),
    }, options);
  }

  /** Audit only: no retained patch, upstream identities or procurement data. */
  listOrdinaryAssetGroupUpdates(configurationId: string, scope: TenantScope, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: OrdinaryAssetGroupUpdateAudit[]; next_cursor: string | null}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Asset update history limit must be from 1 to 100');
      parameters.set('limit', String(query.limit));
    }
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-updates?${parameters}`, undefined, options);
  }

  /** Erasure preserves immutable audit, mutation holds and replay protection. */
  deleteOrdinaryAssetGroupUpdatePatch(configurationId: string, updateId: string, scope: TenantScope, options?: RequestOptions): Promise<void> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-updates/${uuid(updateId)}?${parameters}`, undefined, options, 'DELETE');
  }

  /** Platform-only targeted read. A read identity is one-shot; no automatic retry.
   * Caller cancellation does not cancel already claimed upstream work.
   */
  readOrdinaryAssetGroup(configurationId: string, input: OrdinaryAssetGroupReadInput, options?: RequestOptions): Promise<{data: {read_id: string; name: string; description: string | null; created_at: string; updated_at: string}}> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-reads`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      intent_id: uuid(input.intent_id), read_id: uuid(input.read_id),
    }, options);
  }

  /** Audit metadata only. Unresolved does not mean an upstream read is running. */
  listOrdinaryAssetGroupReads(configurationId: string, scope: TenantScope, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: Array<{read_id: string; status: 'unresolved' | 'succeeded' | 'failed'; started_at: string; completed_at: string | null; duration_ms: number | null; reason: string | null}>; next_cursor: string | null}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Asset read history limit must be from 1 to 100');
      parameters.set('limit', String(query.limit));
    }
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-reads?${parameters}`, undefined, options);
  }

  /** Saved encrypted result only; never sends an upstream read. */
  getOrdinaryAssetGroupRead(configurationId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<{data: {read_id: string; name: string; description: string | null; created_at: string; updated_at: string}}> {
    const query = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-reads/${uuid(readId)}?${query}`, undefined, options);
  }

  deleteOrdinaryAssetGroupRead(configurationId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<void> {
    const query = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-reads/${uuid(readId)}?${query}`, undefined, options, 'DELETE');
  }

  /** One-shot page; continuation uses a retained parent identity, never a raw cursor. */
  listOrdinaryAssets(configurationId: string, input: OrdinaryAssetListingInput, options?: RequestOptions): Promise<{data: OrdinaryAssetListing}> {
    if (!Number.isSafeInteger(input.maximum_items) || input.maximum_items < 1 || input.maximum_items > 100) throw new TypeError('Asset page size must be from 1 to 100');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/listings`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      intent_id: uuid(input.intent_id), listing_id: uuid(input.listing_id), maximum_items: input.maximum_items,
      ...(input.previous_listing_id === undefined ? {} : {previous_listing_id: uuid(input.previous_listing_id)}),
    }, options);
  }

  /** Audit only; unresolved does not imply running or permit an upstream replay. */
  /** Platform-only one-shot lookup from a retained page. Never automatically retried. */
  lookupOrdinaryAsset(configurationId: string, input: OrdinaryAssetLookupInput, options?: RequestOptions): Promise<{data: {lookup_id: string; status: 'succeeded'; asset_status: 'Active' | 'Processing' | 'Failed'}}> {
    if (!Number.isSafeInteger(input.item_index) || input.item_index < 0 || input.item_index > 99) throw new TypeError('Asset item index must be from 0 to 99');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/lookups`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      listing_id: uuid(input.listing_id), lookup_id: uuid(input.lookup_id), item_index: input.item_index,
    }, options);
  }

  /** Durable operational audit only; missing completion remains unresolved. */
  /** Saved content only; never sends another upstream lookup. */
  getOrdinaryAssetLookupResult(configurationId: string, scope: TenantScope, lookupId: string, options?: RequestOptions): Promise<{data: OrdinaryAssetLookupResult}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/lookups/${uuid(lookupId)}?${parameters}`, undefined, options);
  }

  /** Erases retained content; immutable operational history remains. */
  deleteOrdinaryAssetLookupResult(configurationId: string, scope: TenantScope, lookupId: string, options?: RequestOptions): Promise<void> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/lookups/${uuid(lookupId)}?${parameters}`, undefined, options, 'DELETE');
  }

  listOrdinaryAssetLookups(configurationId: string, scope: TenantScope, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: OrdinaryAssetLookupAudit[]; next_cursor: string | null}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Asset lookup history limit must be from 1 to 100');
      parameters.set('limit', String(query.limit));
    }
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/lookups?${parameters}`, undefined, options);
  }

  listOrdinaryAssetListings(configurationId: string, scope: TenantScope, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: OrdinaryAssetListingAudit[]; next_cursor: string | null}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Asset listing history limit must be from 1 to 100');
      parameters.set('limit', String(query.limit));
    }
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/listings?${parameters}`, undefined, options);
  }

  /** Recovers retained encrypted content without an upstream listing call. */
  getOrdinaryAssetListing(configurationId: string, listingId: string, scope: TenantScope, options?: RequestOptions): Promise<{data: OrdinaryAssetListing}> {
    const query = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/listings/${uuid(listingId)}?${query}`, undefined, options);
  }

  deleteOrdinaryAssetListing(configurationId: string, listingId: string, scope: TenantScope, options?: RequestOptions): Promise<void> {
    const query = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/listings/${uuid(listingId)}?${query}`, undefined, options, 'DELETE');
  }

  /** Records explicit cascading-deletion consent; never dispatches deletion. */
  prepareOrdinaryAssetGroupDeletionConsent(configurationId: string, input: OrdinaryAssetGroupDeletionConsentInput, options?: RequestOptions): Promise<{data: {consent_id: string; prepared: true; dispatch_available: false}}> {
    if (input.confirm_cascade !== true) throw new TypeError('Explicit cascading deletion consent is required');
    if (!Number.isSafeInteger(input.valid_for_seconds) || input.valid_for_seconds < 1 || input.valid_for_seconds > 900) throw new TypeError('Deletion consent validity must be from 1 to 900 seconds');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-deletion-consents`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      intent_id: uuid(input.intent_id), consent_id: uuid(input.consent_id), authorization_id: uuid(input.authorization_id),
      valid_for_seconds: input.valid_for_seconds, confirm_cascade: true,
    }, options);
  }

  /** Irreversible one-shot deletion; never automatically retries uncertain outcomes. */
  dispatchOrdinaryAssetGroupDeletion(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<{data: {consent_id: string; status: 'acknowledged' | 'uncertain'; reconciliation_required: true}}> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-deletion-consents/${uuid(consentId)}/dispatch`, {
      organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId),
    }, options);
  }

  /** Consent status is descriptive; it never establishes current dispatch rights. */
  getOrdinaryAssetGroupDeletionConsent(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<{data: OrdinaryAssetGroupDeletionConsentStatus}> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-deletion-consents/${uuid(consentId)}?${parameters}`, undefined, options);
  }

  /** Idempotent local revocation; it does not erase claims or cancel dispatched work. */
  revokeOrdinaryAssetGroupDeletionConsent(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<void> {
    const parameters = new URLSearchParams({organization_id: uuid(scope.organizationId), project_id: uuid(scope.projectId)});
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/group-deletion-consents/${uuid(consentId)}?${parameters}`, undefined, options, 'DELETE');
  }

  createAssetOperationAuthorization(configurationId: string, input: AssetOperationAuthorizationInput, options?: RequestOptions): Promise<{data: {id: string; operation: 'CreateAssetGroup' | 'GetAssetGroup' | 'ListAssets' | 'GetAsset' | 'UpdateAssetGroup' | 'DeleteAssetGroup' | 'CreateAsset'; dispatch_available: false}}> {
    if (input.operation !== undefined && !['CreateAssetGroup', 'GetAssetGroup', 'ListAssets', 'GetAsset', 'UpdateAssetGroup', 'DeleteAssetGroup', 'CreateAsset'].includes(input.operation)) throw new TypeError('Unsupported asset qualification operation');
    for (const revision of [input.vendor_revision, input.credential_revision]) {
      if (!Number.isSafeInteger(revision) || revision < 1) throw new TypeError('Asset authorization revisions must be positive safe integers');
    }
    if (!Number.isSafeInteger(input.valid_for_seconds) || input.valid_for_seconds < 1 || input.valid_for_seconds > 7_776_000) throw new TypeError('Asset authorization validity must be from 1 second to 90 days');
    for (const hash of [input.rights_sha256, input.protocol_sha256, input.data_handling_sha256, input.free_operation_sha256]) {
      if (typeof hash !== 'string' || !/^[a-fA-F0-9]{64}$/.test(hash) || /^0{64}$/.test(hash)) throw new TypeError('Asset evidence references must be nonzero SHA-256 hex digests');
    }
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/authorizations`, {
      organization_id: uuid(input.organization_id), project_id: uuid(input.project_id),
      vendor_revision: input.vendor_revision, credential_revision: input.credential_revision,
      rights_sha256: input.rights_sha256, protocol_sha256: input.protocol_sha256,
      data_handling_sha256: input.data_handling_sha256, free_operation_sha256: input.free_operation_sha256,
      valid_for_seconds: input.valid_for_seconds,
      ...(input.operation === undefined ? {} : {operation: input.operation}),
    }, options);
  }

  listAssetOperationAuthorizations(configurationId: string, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: AssetOperationAuthorization[]; next_cursor: string | null}> {
    const parameters = new URLSearchParams();
    if (query.after !== undefined) parameters.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isSafeInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('Asset authorization limit must be from 1 to 100');
      parameters.set('limit', String(query.limit));
    }
    const suffix = parameters.size ? `?${parameters}` : '';
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/authorizations${suffix}`, undefined, options);
  }

  revokeAssetOperationAuthorization(configurationId: string, authorizationId: string, options?: RequestOptions): Promise<void> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management/authorizations/${uuid(authorizationId)}`, undefined, options, 'DELETE');
  }

  getAssetManagementConfiguration(configurationId: string, options?: RequestOptions): Promise<{data: AssetManagementConfiguration | null}> {
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management`, undefined, options);
  }

  revokeAssetManagement(configurationId: string, input: {expected_revision: number; erase_history?: boolean; confirm_erase?: boolean}, options?: RequestOptions): Promise<{data: {revision: number; configured: false; dispatch_available: false; erased_revisions: number}}> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 1) throw new Error('expected_revision must be a positive safe integer');
    if ((input.erase_history !== undefined && typeof input.erase_history !== 'boolean') || (input.confirm_erase !== undefined && typeof input.confirm_erase !== 'boolean')) throw new Error('Erasure options must be booleans');
    if (input.erase_history && input.confirm_erase !== true) throw new Error('Explicit confirmation is required to erase stored asset credentials');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management`, {
      expected_revision: input.expected_revision, erase_history: input.erase_history ?? false,
      confirm_erase: input.confirm_erase ?? false,
    }, options, 'DELETE');
  }

  configureAssetManagement(configurationId: string, input: AssetManagementConfigurationInput, options?: RequestOptions): Promise<{data: AssetManagementConfiguration}> {
    if (!Number.isSafeInteger(input.expected_revision) || input.expected_revision < 0 || input.expected_revision === Number.MAX_SAFE_INTEGER) throw new Error('expected_revision must be a nonnegative safe integer with room for the next revision');
    if (typeof input.upstream_project !== 'string' || !input.upstream_project.trim() || input.upstream_project.trim() !== input.upstream_project || [...input.upstream_project].length > 1024 || /[\u0000-\u001f\u007f]/.test(input.upstream_project)) throw new Error('Invalid upstream project');
    if (typeof input.access_key !== 'string' || !/^[A-Za-z0-9_-]{1,256}$/.test(input.access_key) || typeof input.secret_key !== 'string' || !input.secret_key || input.secret_key.length > 4096 || /[\u0000-\u001f\u007f]/.test(input.secret_key)) throw new Error('Invalid asset management credentials');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/asset-management`, {
      expected_revision: input.expected_revision, upstream_project: input.upstream_project,
      access_key: input.access_key, secret_key: input.secret_key,
    }, options, 'PUT');
  }

  /** @deprecated Current installations reject assignment. Use account credit policies. */
  assignPersonalCredentialOwner(configurationId: string, organizationId: string, expectedRevision: number, options?: RequestOptions): Promise<{ assigned: boolean }> {
    if (!Number.isSafeInteger(expectedRevision) || expectedRevision < 1) throw new Error('expectedRevision must be a positive safe integer');
    return this.request(`/admin/providers/connections/${uuid(configurationId)}/personal-owner`, {
      organization_id: uuid(organizationId), expected_revision: expectedRevision,
    }, options, 'PUT');
  }

  constructor(options: NiuAdminOptions) {
    if (!options.adminToken.trim()) throw new Error('adminToken is required');
    this.token = options.adminToken;
    this.base = (options.baseURL ?? 'http://localhost:2555/api/v1').replace(/\/+$/, '');
    this.apiBase = this.base.replace(/\/(?:admin|api)\/v1$/, '/api/v1');
    this.v1Base = this.base.replace(/\/(?:admin|api)\/v1$/, '/v1');
    const url = new URL(this.base);
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
      throw new Error('baseURL must be an HTTP(S) API base without credentials, query or fragment');
    }
    this.requestFetch = options.fetch ?? globalThis.fetch.bind(globalThis);
  }

  listGatewayActivity(scope: TenantScope, query: GatewayActivityQuery = {}, options?: RequestOptions): Promise<GatewayActivityPage> {
    if (query.limit !== undefined && (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100)) {
      throw new Error('Gateway activity limit must be an integer from 1 to 100');
    }
    const parameters = gatewayActivityParameters(query);
    const suffix = parameters.size ? `?${parameters.toString()}` : '';
    const path = `/workspaces/${uuid(scope.projectId)}/requests${suffix}`;
    return this.request(path, undefined, options);
  }

  /** Customer-safe CSV; HTTP 413 rejects oversized ranges without a partial file. */
  exportGatewayActivity(scope: TenantScope, query: GatewayActivityExportQuery = {}, options?: RequestOptions): Promise<string> {
    if ('limit' in query || 'after' in query) throw new Error('Exports do not accept pagination parameters');
    const parameters = gatewayActivityParameters(query);
    const suffix = parameters.size ? `?${parameters}` : '';
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/export${suffix}`, undefined, options, 'GET', 'text/csv');
  }

  /** Missing historical/denied attribution stays null; this does not claim content inspection. */
  getRequestGuardrailDecision(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<{data: RequestGuardrailDecision | null}> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/${uuid(attemptId)}/guardrails`, undefined, options);
  }

  /** Installation-only disclosure; declarations are not verified processing guarantees. */
  getGuardrailDetectorDescription(detector: string, options?: RequestOptions): Promise<GuardrailDetectorDescription> {
    if (!/^[A-Za-z0-9_-]{1,200}$/.test(detector)) throw new TypeError('Invalid detector name');
    return this.request(`/guardrails/detectors/${encodeURIComponent(detector)}`, undefined, options);
  }

  /** Explicit external processing consent; no policy activation or customer billing. */
  previewGuardrailDetector(detector: string, input: GuardrailDetectorPreviewInput, options?: RequestOptions): Promise<GuardrailDetectorPreviewResult> {
    if (!/^[A-Za-z0-9_-]{1,200}$/.test(detector)) throw new TypeError('Invalid detector name');
    return this.request(`/guardrails/detectors/${encodeURIComponent(detector)}/preview`, input, options, 'POST');
  }

  /** Declared processing conditions for deployment-authorized workspace detectors. */
  listWorkspaceDetectors(scope: TenantScope, options?: RequestOptions): Promise<{ data: WorkspaceDetectorDescription[] }> {
    return this.request(`${this.guardrailsPath(scope)}/detectors`, undefined, options);
  }

  /** Declared audio/video processing conditions only; performs no inspection or activation. */
  listWorkspaceMediaDetectors(scope: TenantScope, options?: RequestOptions): Promise<{ data: WorkspaceMediaDetectorDescription[] }> {
    return this.request(`${this.guardrailsPath(scope)}/media-detectors`, undefined, options);
  }

  /** Image disclosure is separate from text consent; policy activation remains unavailable. */
  listWorkspaceImageDetectors(scope: TenantScope, options?: RequestOptions): Promise<{ data: WorkspaceImageDetectorDescription[] }> {
    return this.request(`${this.guardrailsPath(scope)}/image-detectors`, undefined, options);
  }

  /** Explicit image consent for a synthetic test; does not save or activate a policy. */
  previewWorkspaceImageDetector(scope: TenantScope, detector: string, input: ImageDetectorPreviewInput, options?: RequestOptions): Promise<ImageDetectorPreviewResult> {
    if (!/^[A-Za-z0-9_-]{1,200}$/.test(detector)) throw new TypeError('Invalid image detector name');
    if (input.consent?.consent_to_image_processing !== true || !/^[a-f0-9]{64}$/.test(input.consent.configuration_fingerprint)) throw new TypeError('Current explicit image processing consent is required');
    if (typeof input.image !== 'string' || !input.image.startsWith('data:image/') || input.image.length > 2 * 1024 * 1024) throw new TypeError('A bounded inline image is required');
    return this.request(`${this.guardrailsPath(scope)}/image-detectors/${encodeURIComponent(detector)}/preview`, {
      consent: {configuration_fingerprint: input.consent.configuration_fingerprint, consent_to_image_processing: true}, image: input.image,
    }, options, 'POST');
  }

  /** Metadata-only required input decisions, including pre-admission denials. */
  listInputDetectorDecisions(scope: TenantScope, options?: RequestOptions): Promise<{ data: Array<{ detector: string; configuration_fingerprint: string; stage: 'input'; coverage: 'local_text'; enforcer_version: 'external-input-v1'; outcome: 'clear' | 'matched' | 'indeterminate'; reason: string; elapsed_ms: number; key_name: string; workspace_revision: number | null; key_policy_revision: number | null; key_assignment_revision: number | null; recorded_at: string }>; coverage: 'latest_100_input_detector_decisions' }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/guardrails/detector-decisions`, undefined, options);
  }

  /** Latest 100 pre-admission access denials; excludes content and dispatch-time race denials. */
  listGuardrailPreparationDenials(scope: TenantScope, options?: RequestOptions): Promise<{ data: GuardrailPreparationDenial[]; coverage: 'latest_100_preparation_denials' }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/guardrails/denials`, undefined, options);
  }

  /** Recorded policy exceptions only; eligibility status denials remain outside coverage. */
  listGuardrailDispatchDenials(scope: TenantScope, options?: RequestOptions): Promise<{ data: Array<{
    stage: 'dispatch' | 'batch_admission'; outcome: 'blocked';
    coverage: 'model_provider_access' | 'policy_binding';
    reason: 'access_denied' | 'input_binding_missing' | 'policy_changed';
    key_name: string; workspace_policy_name: string | null; key_policy_name: string | null;
    workspace_revision: number | null; key_policy_revision: number | null;
    key_assignment_revision: number | null; recorded_at: string;
  }>; coverage: 'latest_100_dispatch_policy_exceptions' }> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/guardrails/dispatch-denials`, undefined, options);
  }

  getRequestPayload(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<{data: RequestPayload | null}> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/${uuid(attemptId)}/payloads`, undefined, options);
  }

  /** Local request discovery only; does not query upstream or establish asset readiness. */
  listAssetGroupRequests(scope: TenantScope, query: {after?: string; limit?: number} = {}, options?: RequestOptions): Promise<{data: Array<{id: string; name: string|null; status: 'prepared'|'dispatching'|'uncertain'|'succeeded'; created_at: string; request_content_status: 'retained'|'deleted'|'expired'}>; next_cursor: string|null}> {
    const search = new URLSearchParams();
    if (query.after !== undefined) search.set('after', uuid(query.after));
    if (query.limit !== undefined) {
      if (!Number.isInteger(query.limit) || query.limit < 1 || query.limit > 100) throw new TypeError('limit must be between 1 and 100');
      search.set('limit', String(query.limit));
    }
    return this.request(`/workspaces/${uuid(scope.projectId)}/asset-group-intents${search.size ? '?' + search : ''}`, undefined, options);
  }

  getAssetGroupRequest(scope: TenantScope, intentId: string, options?: RequestOptions): Promise<{data: {status: 'prepared'|'dispatching'|'uncertain'|'succeeded'; created_at: string; request_content_status: 'retained'|'deleted'|'expired'; request: {name: string; description: string|null}|null; dispatch?: {outcome: 'succeeded'|'uncertain'; reason: 'invalid_configuration'|'destination_rejected'|'upstream_uncertain'|'timeout'|null; duration_ms: number}|null}|null}> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/asset-group-intents/${uuid(intentId)}/request`, undefined, options);
  }

  deleteAssetGroupRequest(scope: TenantScope, intentId: string, options?: RequestOptions): Promise<void> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/asset-group-intents/${uuid(intentId)}/request`, undefined, options, 'DELETE');
  }

  deleteRequestPayload(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<void> {
    return this.request(`/workspaces/${uuid(scope.projectId)}/requests/${uuid(attemptId)}/payloads`, undefined, options, 'DELETE');
  }


  private workspaceAssetsPath(scope: TenantScope | WorkspaceScope): string {
    return `/workspaces/${workspaceId(scope)}/assets`;
  }

  /** Lists durable local materials, not qualified Provider assets. */
  listWorkspaceAssets(scope: TenantScope | WorkspaceScope, page: WorkspaceAssetPageOptions = {}, options?: RequestOptions): Promise<WorkspaceAssetPage> {
    const query = new URLSearchParams();
    if (page.kind !== undefined) query.set('kind', page.kind);
    if (page.after !== undefined) query.set('after', uuid(page.after));
    if (page.limit !== undefined) {
      if (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100) throw new RangeError('Asset page limit must be between 1 and 100');
      query.set('limit', String(page.limit));
    }
    return this.apiRequest(`${this.workspaceAssetsPath(scope)}?${query}`, undefined, options);
  }

  getWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, options?: RequestOptions): Promise<{ data: WorkspaceAsset }> {
    return this.apiRequest(`${this.workspaceAssetsPath(scope)}/${uuid(assetId)}`, undefined, options);
  }

  /** Upload does not authorize inspection, Provider ingestion or generation. */
  async uploadWorkspaceAsset(scope: TenantScope | WorkspaceScope, input: { name: string; contentType: string; bytes: Uint8Array }, options: RequestOptions = {}): Promise<{ data: WorkspaceAsset }> {
    const query = new URLSearchParams({ name: input.name });
    const response = await assetBinaryRequest(this.requestFetch, this.apiBase, this.token, `${this.workspaceAssetsPath(scope)}?${query}`, options, input);
    return response.json() as Promise<{ data: WorkspaceAsset }>;
  }

  renameWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, input: { name: string; expected_revision: string }, options?: RequestOptions): Promise<{ data: WorkspaceAsset }> {
    return this.apiRequest(`${this.workspaceAssetsPath(scope)}/${uuid(assetId)}`, input, options, 'PATCH');
  }

  deleteWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, expectedRevision?: string, options?: RequestOptions): Promise<void> {
    const query = new URLSearchParams();
    if (expectedRevision !== undefined) query.set('expected_revision', expectedRevision);
    return this.apiRequest(`${this.workspaceAssetsPath(scope)}/${uuid(assetId)}?${query}`, undefined, options, 'DELETE');
  }

  async downloadWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, options: RequestOptions = {}): Promise<ArrayBuffer> {
    const response = await assetBinaryRequest(this.requestFetch, this.apiBase, this.token, `${this.workspaceAssetsPath(scope)}/${uuid(assetId)}/content`, options);
    return response.arrayBuffer();
  }


  private async apiRequest<T>(path: string, body?: unknown, options: RequestOptions & { idempotencyKey?: string } = {}, method?: string): Promise<T> {
    const requestMethod = method ?? (body === undefined ? 'GET' : 'POST');
    const headers: Record<string, string> = { authorization: `Bearer ${this.token}`, accept: 'application/json', ...(body === undefined ? {} : { 'content-type': 'application/json' }) };
    if (options.idempotencyKey !== undefined) {
      if (typeof options.idempotencyKey !== 'string' || !/^[\x21-\x7e]{1,128}$/.test(options.idempotencyKey)) {
        throw new TypeError('idempotencyKey must be a non-empty ASCII token');
      }
      headers['idempotency-key'] = options.idempotencyKey;
    }
    const response = await this.requestFetch(`${this.apiBase}${path}`, {
      method: requestMethod,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: options.signal,
      redirect: 'error',
    });
    await notifyResponse(response, options);
    const text = await response.text();
    let payload: unknown;
    try { payload = text ? JSON.parse(text) : undefined; } catch { payload = text; }
    if (!response.ok) throw NiuAPIError.fromResponse(response, payload);
    return payload as T;
  }

  private async v1Raw(keyId: string, path: string, body: unknown, options: RequestOptions & { idempotencyKey?: string }, method?: string, accept = 'application/json'): Promise<Response> {
    const requestMethod = method ?? (body === undefined ? 'GET' : 'POST');
    const headers: Record<string, string> = {
      authorization: `Bearer ${this.token}`,
      'x-niu-key-id': uuid(keyId),
      accept,
      ...(body === undefined ? {} : { 'content-type': 'application/json' }),
    };
    if (options.idempotencyKey !== undefined) {
      const mediaCollection = /^\/media\/(?:groups|assets|verifications)$/.test(path);
      const mediaMember = /^\/media\/(?:groups|assets)\/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(?:\?.*)?$/.test(path);
      const mediaPreparation = /^\/media\/operations\/(?:prepare|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\/dispatch)$/.test(path);
      const mediaMutation = (requestMethod === 'POST' && (mediaCollection || mediaPreparation)) || ((requestMethod === 'PATCH' || requestMethod === 'DELETE') && mediaMember);
      const videoCreation = requestMethod === 'POST' && path === '/video/jobs';
      const validKey = typeof options.idempotencyKey === 'string' && (mediaMutation
        ? /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(options.idempotencyKey) && options.idempotencyKey !== '00000000-0000-0000-0000-000000000000'
        : /^[\x21-\x7e]{1,128}$/.test(options.idempotencyKey));
      if ((!videoCreation && !mediaMutation) || !validKey) {
        throw new TypeError('idempotencyKey requires supported creation or media mutation; media keys must be canonical nonnil UUIDs');
      }
      headers['idempotency-key'] = options.idempotencyKey;
    }
    const response = await this.requestFetch(`${this.v1Base}${path}`, {
      method: requestMethod,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: options.signal,
      redirect: 'error',
    });
    await notifyResponse(response, options);
    if (!response.ok) {
      const text = await response.text();
      let payload: unknown;
      try { payload = text ? JSON.parse(text) : undefined; } catch { payload = text; }
      throw NiuAPIError.fromResponse(response, payload);
    }
    return response;
  }

  private async v1Request<T>(keyId: string, path: string, body?: unknown, options: RequestOptions & { idempotencyKey?: string } = {}, method?: string, accept = 'application/json'): Promise<T> {
    const response = await this.v1Raw(keyId, path, body, options, method, accept);
    const text = await response.text();
    let payload: unknown;
    try { payload = text ? JSON.parse(text) : undefined; } catch { payload = text; }
    if (!response.ok) throw NiuAPIError.fromResponse(response, payload);
    return payload as T;
  }

  private async raw(path: string, body: unknown, options: RequestOptions & { idempotencyKey?: string }, method?: string, accept = 'application/json', endpointBase = this.base): Promise<Response> {
    const requestMethod = method ?? (body === undefined ? 'GET' : 'POST');
    const headers: Record<string, string> = { authorization: `Bearer ${this.token}`, accept, ...(body === undefined ? {} : { 'content-type': 'application/json' }) };
    if (options.idempotencyKey !== undefined) {
      const identityCreation = path === '/members' && typeof body === 'object' && body !== null && 'issue_session' in body && body.issue_session === false;
      const legacyCreation = requestMethod === 'POST' && (path === '/organizations' || path === '/workspaces' || identityCreation);
      const validKey = typeof options.idempotencyKey === 'string' && /^[\x21-\x7e]{1,128}$/.test(options.idempotencyKey);
      if (!legacyCreation || !validKey) {
        throw new TypeError('idempotencyKey requires supported creation or media mutation; media keys must be canonical nonnil UUIDs');
      }
      headers['idempotency-key'] = options.idempotencyKey;
    }
    const response = await this.requestFetch(`${endpointBase}${path}`, {
      method: requestMethod,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: options.signal,
      redirect: 'error',
    });
    await notifyResponse(response, options);
    if (!response.ok) {
      const text=await response.text();let payload:unknown;
      try {payload=text ? JSON.parse(text):undefined;} catch {payload=text;}
      throw NiuAPIError.fromResponse(response, payload);
    }
    return response;
  }

  private async request<T>(path: string, body?: unknown, options: RequestOptions = {}, method?: string, accept = 'application/json'): Promise<T> {
    const response = await this.raw(path,body,options,method,accept);
    const text = await response.text();
    let payload: unknown;
    try { payload = text ? JSON.parse(text) : undefined; } catch { payload = text; }
    if (!response.ok) throw NiuAPIError.fromResponse(response, payload);
    if (accept === 'text/csv') {
      if (response.headers.get('content-type')?.split(';')[0]?.trim().toLowerCase() !== 'text/csv') throw new Error('Expected a CSV export response');
      options.signal?.throwIfAborted();
      return text as T;
    }
    return payload as T;
  }
}

function gatewayActivityParameters(query: GatewayActivityQuery): URLSearchParams {
  const parameters = new URLSearchParams();
  if (query.pendingSettlement) parameters.set('pending_settlement', 'true');
  if (query.q?.trim()) parameters.set('q', query.q.trim());
  if (query.httpStatus !== undefined) {
    if (query.httpStatus !== 'unknown' && (!Number.isInteger(query.httpStatus) || query.httpStatus < 100 || query.httpStatus > 599)) throw new Error('httpStatus must be an integer from 100 to 599 or unknown');
    parameters.set('http_status', String(query.httpStatus));
  }
  if (query.sort !== undefined) {
    if (!['time_desc', 'time_asc', 'latency_desc', 'input_desc', 'output_desc'].includes(query.sort)) throw new Error('Invalid request sort');
    parameters.set('sort', query.sort);
  }
  if (query.limit !== undefined) parameters.set('limit', String(query.limit));
  if (query.after !== undefined) parameters.set('after', uuid(query.after));
  for (const [name, value] of [['from_ms', query.fromMs], ['to_ms', query.toMs]] as const) {
    if (value !== undefined) {
      if (!Number.isSafeInteger(value)) throw new Error(`${name} must be safe-integer milliseconds`);
      parameters.set(name, String(value));
    }
  }
  if (query.fromMs !== undefined && query.toMs !== undefined && query.fromMs >= query.toMs) throw new Error('Activity range requires fromMs before toMs');
  if (query.modelAlias !== undefined) {
    if (!query.modelAlias.length || query.modelAlias.length > 200) throw new Error('modelAlias must contain 1 to 200 characters');
    parameters.set('model_alias', query.modelAlias);
  }
  if (query.operationId !== undefined) parameters.set('operation_id', uuid(query.operationId));
  if (query.apiKeyId !== undefined) parameters.set('key_id', uuid(query.apiKeyId));
  if (query.status !== undefined) {
    if (!['not_sent', 'may_have_executed', 'confirmed_completed', 'confirmed_not_executed', 'output_withheld', 'delivery_failed', 'recorded_failure'].includes(query.status)) throw new Error('Invalid gateway execution status');
    parameters.set('status', query.status);
  }
  return parameters;
}

function validateRates(rates: SupplierRateInput | CustomerTariffInput): void {
  if (!rates.model_alias.trim() || rates.model_alias.length > 200 || !/^[A-Z]{3}$/.test(rates.currency)) throw new Error('A model alias and three-letter currency are required');
  for (const value of [rates.prompt_rate, rates.completion_rate]) {
    if (typeof value !== 'string' || !/^\d+$/.test(value) || BigInt(value) > 1_000_000_000_000_000n) throw new Error('Rates must be nonnegative integer strings up to 1000000000000000');
  }
  for (const rate of [rates.cached_prompt_rate, 'reasoning_completion_rate' in rates ? rates.reasoning_completion_rate : undefined, 'cache_write_prompt_rate' in rates ? rates.cache_write_prompt_rate : undefined]) {
    if (rate !== undefined && rate !== null && (typeof rate !== 'string' || !/^\d+$/.test(rate) || BigInt(rate) > 1_000_000_000_000_000n)) throw new Error('Category rates must be nonnegative integer strings up to 1000000000000000');
  }
  if ('context_tiers' in rates && rates.context_tiers !== undefined) {
    if (!Array.isArray(rates.context_tiers) || rates.context_tiers.length > 32) throw new Error('At most 32 context tiers are allowed');
    const seen = new Set<string>();
    for (const tier of rates.context_tiers) {
      if (!tier || typeof tier.minimum_input_tokens !== 'string' || !/^\d+$/.test(tier.minimum_input_tokens)) throw new Error('A positive integer input threshold is required');
      const threshold = BigInt(tier.minimum_input_tokens);
      if (threshold <= 0n || threshold > 9_223_372_036_854_775_807n || seen.has(threshold.toString())) throw new Error('Context thresholds must be positive, unique signed 64-bit integers');
      seen.add(threshold.toString());
      validateRates({ model_alias: rates.model_alias, currency: rates.currency, expected_revision: null,
        prompt_rate: tier.prompt_rate, completion_rate: tier.completion_rate,
        cached_prompt_rate: tier.cached_prompt_rate, cache_write_prompt_rate: tier.cache_write_prompt_rate,
        reasoning_completion_rate: tier.reasoning_completion_rate });
    }
  }
  if (rates.expected_revision !== null) uuid(rates.expected_revision);
}

function retailInteger(value: unknown, maximum: bigint): void {
  if (typeof value !== 'string' || !/^\d{1,20}$/.test(value) || BigInt(value)>maximum) throw new TypeError('Use a supported exact nonnegative integer string');
}
function unitInteger(value: unknown, positive = false): void {
  if (typeof value !== 'string' || !/^(0|[1-9][0-9]{0,18})$/.test(value)
    || BigInt(value) > 9223372036854775807n || (positive && value === '0')) {
    throw new TypeError('Use a canonical exact integer string within the supported range');
  }
}
function retailPublication(input: { expected_version: string; idempotency_key: string; reason?: string }, optionalReason = false): void {
  retailInteger(input.expected_version,9223372036854775806n); uuid(input.idempotency_key);
  const reason = input.reason === undefined ? '' : input.reason;
  if (typeof reason !== 'string' || reason !== reason.trim() || (!optionalReason && !reason) || [...reason].length > 500 || /[\u0000-\u001f\u007f-\u009f]/.test(reason)) throw new TypeError('Use a trimmed justification without control characters');
}
function retailSchedule(schedule: RetailSchedule, model: string, currency: string): void {
  if (typeof model!=='string' || !model.length || model!==model.trim() || model.length>200 || /[\u0000-\u001f\u007f-\u009f]/.test(model) || !/^[A-Z]{3}$/.test(currency)) throw new TypeError('Use a model alias and uppercase currency');
  if (schedule.kind==='text') {
    validateRates({ ...schedule, model_alias:model, currency, expected_revision:null });
    retailInteger(schedule.minimum_charge_nanos,9223372036854775807n); retailInteger(schedule.request_fee_nanos,9223372036854775807n);
  } else if (schedule.kind==='media') {
    if (schedule.dimensions.model!==model || !Number.isInteger(schedule.decimal_places) || schedule.decimal_places<0 || schedule.decimal_places>9 || !['Down','Up','HalfEven'].includes(schedule.rounding)) throw new TypeError('Use compatible media dimensions and units');
    retailInteger(schedule.amount_units,18446744073709551615n);
    for (const quantity of [schedule.per_quantity,schedule.minimum_quantity]) {
      retailInteger(quantity.numerator,18446744073709551615n); retailInteger(quantity.denominator,18446744073709551615n);
      if (BigInt(quantity.denominator)===0n) throw new TypeError('Quantity denominator must be positive');
    }
    if (BigInt(schedule.per_quantity.numerator)===0n) throw new TypeError('Price unit quantity must be positive');
  } else { throw new TypeError('Use a text or media schedule'); }
}

function uuid(value: string): string {
  if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(value)) throw new Error('Scope and account IDs must be UUIDs');
  return value;
}

function pathSegment(value: string, label = 'Path parameter'): string {
  if (typeof value !== 'string' || !value.trim() || value !== value.trim() || value === '.' || value === '..' || value.includes('/') || value.includes('\\') || /[\u0000-\u001f\u007f]/.test(value)) {
    throw new TypeError(`${label} must be a non-empty single path segment`);
  }
  return encodeURIComponent(value);
}

function supplierMediaRateBody(input: SupplierMediaRateCard): SupplierMediaRateCard {
  uuid(input.offer_revision);
  const integers = [input.vendor_revision, input.model_revision, input.tariff.amount_units,
    input.tariff.decimal_places, input.tariff.effective_from,
    ...(input.tariff.effective_until === null ? [] : [input.tariff.effective_until]),
    ...input.discounts.flatMap(rule => [rule.effective_from, rule.priority,
      ...(rule.effective_until === null ? [] : [rule.effective_until])])];
  if (!integers.every(Number.isSafeInteger)) throw new TypeError('Media rate integers must be exact JavaScript safe integers');
  return { revision: input.revision, offer_revision: input.offer_revision, vendor_revision: input.vendor_revision,
    model_revision: input.model_revision, schema_revision: input.schema_revision, tariff: input.tariff, discounts: input.discounts };
}

function customerMediaRateBody(input: CustomerMediaRateCard): CustomerMediaRateCard {
    uuid(input.vendor_id);
    const integers = [input.vendor_revision, input.model_revision, input.tariff.amount_units,
      input.tariff.decimal_places, input.tariff.effective_from,
      ...(input.tariff.effective_until === null ? [] : [input.tariff.effective_until]),
      ...input.discounts.flatMap(rule => [rule.effective_from, rule.priority,
        ...(rule.effective_until === null ? [] : [rule.effective_until])])];
    if (!integers.every(Number.isSafeInteger)) throw new Error('Media rate integers must be exact JavaScript safe integers');
    return {
      revision: input.revision, vendor_id: input.vendor_id, vendor_revision: input.vendor_revision,
      model_revision: input.model_revision, schema_revision: input.schema_revision, offer_revision: input.offer_revision,
      tariff: input.tariff, discounts: input.discounts, maximum_quantity: input.maximum_quantity,
      liability_qualification_revision: input.liability_qualification_revision,
    };
}

function ledgerHistoryQuery(page: LedgerHistoryQuery): URLSearchParams {
    if (page.limit !== undefined && (!Number.isInteger(page.limit) || page.limit < 1 || page.limit > 100)) throw new TypeError('Choose a ledger history page size from 1 to 100');
    if (page.currency !== undefined && !/^[A-Z]{3}$/.test(page.currency)) throw new TypeError('Currency must be three uppercase letters');
    const query = new URLSearchParams();
    if (page.before !== undefined) query.set('before', uuid(page.before));
    if (page.currency !== undefined) query.set('currency', page.currency);
    if (page.limit !== undefined) query.set('limit', String(page.limit));
    for (const value of [page.fromMs, page.toMs]) if (value !== undefined && (!Number.isSafeInteger(value) || value < 0 || value > 253402300799999)) throw new TypeError('Invalid ledger history time bound');
    if (page.fromMs !== undefined && page.toMs !== undefined && page.fromMs >= page.toMs) throw new TypeError('History range requires fromMs before toMs');
    if (page.fromMs !== undefined) query.set('from_ms', String(page.fromMs));
    if (page.toMs !== undefined) query.set('to_ms', String(page.toMs));
    return query;
}

/** Exact decimal strings avoid loss of precision in aggregated counters. */
export interface ProviderConfigurationUsageTotals {
  requests: string;
  completed: string;
  execution_unknown: string;
  known_token_usage_requests: string;
  unknown_token_usage_requests: string;
  prompt_tokens: string;
  completion_tokens: string;
  failures: string;
  observed_timing_requests: string;
  complete_timing_requests: string;
  /** Complete HTTP delivery durations only, not asynchronous job duration. */
  complete_total_ms: string | null;
}
export type SupplierConfigurationUsageTotals = ProviderConfigurationUsageTotals;
export interface ProviderConfigurationUsageQuery {
  from_ms: number;
  to_ms: number;
  after?: string;
  limit?: number;
}
export type SupplierConfigurationUsageQuery = ProviderConfigurationUsageQuery;
export interface ProviderConfigurationUsage {
  from_ms: number;
  to_ms: number;
  observed_at: string;
  totals: ProviderConfigurationUsageTotals;
  models: Array<ProviderConfigurationUsageTotals & { model: string }>;
  next_after: string | null;
}
export type SupplierConfigurationUsage = ProviderConfigurationUsage;

export type RegistrationStatus = 'pending' | 'approved' | 'rejected';
export interface PlatformRegistrationPolicy {
  mode: import('./auth.js').RegistrationMode;
  revision: string;
  updated_at: string;
  password_login_configured: boolean;
}
export interface RegistrationCounts {
  pending: number;
  approved: number;
  rejected: number;
}
export interface RegistrationRequestRecord {
  id: string;
  email: string;
  applicant_name: string;
  organization_name: string;
  workspace_name: string;
  note: string | null;
  status: RegistrationStatus;
  revision: string;
  created_at: string;
  reviewed_at: string | null;
  reviewed_by_kind: 'installation' | 'operator' | null;
  reviewed_by_label: string | null;
  decision_note: string | null;
  approved_organization_slug: string | null;
  approved_workspace_slug: string | null;
}
export interface PlatformRegistrationQuery {
  status?: RegistrationStatus;
  cursor?: string;
  limit?: number;
}
export interface PlatformRegistrationQueuePage {
  data: RegistrationRequestRecord[];
  next_cursor: string | null;
  counts: RegistrationCounts;
  policy: {
    mode: import('./auth.js').RegistrationMode;
    revision: string;
    updated_at: string;
  };
}
