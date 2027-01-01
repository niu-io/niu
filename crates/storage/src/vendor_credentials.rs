//! Durable credential identity, atomic server-keyed deduplication, lease-fenced
//! onboarding/discovery/pricing/probe jobs, non-duplicating paid probe ledger,
//! candidate-before-cutover safe key rotation with in-transaction verification
//! of evidence/coverage/procurement account scope, official pricing snapshots,
//! and per-modality token usage details.

use crate::{OperatorAuditActor, Store, StoreError, VendorAccessScope, VendorView};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct VendorCredentialIdentity {
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub short_label: String,
    pub key_alias: Option<String>,
    pub key_last4: Option<String>,
    pub same_last4_disambiguator: i32,
    pub account_scope_key: Option<String>,
    pub added_at: String,
    pub last_rotated_at: Option<String>,
    pub paused_at: Option<String>,
    pub retired_at: Option<String>,
    pub last_verified_at: Option<String>,
    pub last_verified_revision: Option<i64>,
    pub last_verification_status: Option<String>,
    pub last_verification_summary: Option<String>,
    pub active_vendor_revision: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct VendorOnboardingJob {
    pub id: Uuid,
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub job_kind: String,
    pub expected_vendor_revision: i64,
    pub candidate_revision: Option<i64>,
    pub candidate_last4: Option<String>,
    pub candidate_account_scope_key: Option<String>,
    pub status: String,
    pub phase: String,
    pub claim_generation: i64,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: String,
    pub probe_spent_nanos: i64,
    pub probe_payer: String,
    pub auto_publish_standard_price: bool,
    pub retail_publication_consent: bool,
    pub auto_publish_retail_margin_bps: i32,
    pub retail_publication_policy: Value,
    pub discovered_count: i32,
    pub priced_count: i32,
    pub verified_count: i32,
    pub ready_count: i32,
    pub missing_pricing_count: i32,
    pub error_code: Option<String>,
    pub error_category: Option<String>,
    pub error_message: Option<String>,
    pub coverage_diff: Value,
    pub attempt_count: i32,
    pub next_retry_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
}

/// Single authoritative live readiness projection shared by onboarding status,
/// provider discovered candidates, waiting-pricing rechecks, and admin overview.
///
/// Historical verification evidence (`probe_status`, `pricing_status`, timestamps,
/// costs) stays intact in `vendor_model_readiness`, while `callable_ready` is
/// always evaluated live against enabled credential/route/offer qualification,
/// verified probe evidence, and an active standard retail revision in the
/// configured `platform_currency` (never treating unset currency or unverified
/// history as callable).
pub(crate) const LIVE_VENDOR_MODEL_READINESS_CTE: &str = "
WITH live_vendor_model_readiness AS (
    SELECT r.vendor_id,
           r.model_alias,
           r.upstream_model,
           r.vendor_revision,
           r.discovery_status,
           r.pricing_status,
           r.pricing_source_url,
           r.pricing_source_digest,
           r.pricing_observed_at,
           r.pricing_basis,
           r.pricing_details,
           r.probe_status,
           r.probe_response_model,
           r.probe_usage,
           r.probe_http_status,
           r.probe_verified_at,
           r.probe_cost_nanos,
           r.callable_ready AS historical_callable_ready,
           r.next_check_at,
           r.updated_at,
           v.enabled AS vendor_enabled,
           m.key_alias,
           m.short_label,
           m.key_last4,
           m.account_scope_key,
           m.paused_at,
           m.retired_at,
           octet_length(v.credential_ciphertext) > 0 AS has_credential,
           health.health_isolated,
           health.health_issue,
           health.route_served_by_sibling,
           live.callable_ready,
           (
               NOT live.callable_ready
               AND (
                   NOT v.enabled
                   OR m.paused_at IS NOT NULL
                   OR (
                       vm.alias IS NOT NULL
                       AND (NOT vm.enabled OR (o.id IS NOT NULL AND NOT o.active))
                       AND (
                           r.callable_ready
                           OR (
                               o.id IS NOT NULL
                               AND r.probe_status = 'verified'
            AND r.pricing_status IN ('verified_official','verified_contract','verified_free')
                               AND r.pricing_status IN ('verified_official', 'verified_contract', 'verified_free')
                           )
                       )
                   )
               )
           ) AS operator_disabled
    FROM vendor_model_readiness r
    JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision
    LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
    LEFT JOIN vendor_models vm
      ON vm.alias = r.model_alias
     AND niu_vendor_matches_model_pool(r.vendor_id, vm.alias)
     AND vm.upstream_model = r.upstream_model
    LEFT JOIN provider_offers o
      ON o.vendor_id = vm.vendor_id
     AND o.model_alias = vm.alias
    CROSS JOIN LATERAL (
        SELECT (
            niu_vendor_cooldown_isolated(v.id)
            OR (vm.alias IS NOT NULL AND niu_vendor_model_health_isolated(v.id, vm.alias))
        ) AS health_isolated,
        CASE
            WHEN niu_vendor_cooldown_isolated(v.id) THEN 'credential_cooling_down'
            WHEN vm.alias IS NOT NULL AND niu_vendor_model_health_isolated(v.id, vm.alias) THEN
                COALESCE(
                    (SELECT CASE mh.status
                                WHEN 'rate_limited' THEN 'upstream_rate_limited'
                                WHEN 'region_unavailable' THEN 'upstream_region_unavailable'
                                WHEN 'not_found' THEN 'upstream_model_not_found'
                                ELSE 'upstream_refused'
                            END
                     FROM vendor_model_health mh
                     WHERE mh.vendor_id = v.id
                       AND mh.model_alias = vm.alias
                     LIMIT 1),
                    'upstream_refused'
                )
            ELSE NULL
        END AS health_issue,
        (
            (
                niu_vendor_cooldown_isolated(v.id)
                OR (vm.alias IS NOT NULL AND niu_vendor_model_health_isolated(v.id, vm.alias))
            )
            AND vm.alias IS NOT NULL
            AND niu_model_has_healthy_vendor(vm.alias)
        ) AS route_served_by_sibling
    ) health
    CROSS JOIN LATERAL (
        SELECT (
            v.enabled
            AND octet_length(v.credential_ciphertext) > 0
            AND m.retired_at IS NULL
            AND m.paused_at IS NULL
            AND vm.alias IS NOT NULL
            AND vm.enabled
            AND NOT health.health_isolated
            AND r.probe_status = 'verified'
            AND (
                EXISTS (SELECT 1 FROM personal_vendor_ownership pvo WHERE pvo.vendor_id = v.id)
                OR (
                    COALESCE(o.active, FALSE)
                    AND niu_supplier_model_route_available(vm.alias)
                    AND (
                        CASE WHEN vm.capabilities ? 'video_schema' THEN
                            EXISTS (
                                SELECT 1
                                FROM platform_retail_price_heads h
                                JOIN platform_currency c ON c.singleton AND c.currency = h.currency
                                JOIN platform_retail_standard_revisions s ON s.id = h.current_revision
                                WHERE h.model_alias = vm.alias
                                  AND h.rate_kind = 'media'
                                  AND h.current_revision IS NOT NULL
                            )
                        ELSE
                            EXISTS (
                                SELECT 1
                                FROM platform_retail_price_heads h
                                JOIN platform_currency c ON c.singleton AND c.currency = h.currency
                                JOIN platform_retail_standard_revisions s ON s.id = h.current_revision
                                WHERE h.model_alias = COALESCE(
                                    niu_public_model_id(v.api_base, vm.upstream_model),
                                    (SELECT p.alias
                                     FROM model_route_pools p
                                     WHERE p.organization_id IS NULL
                                       AND p.provider_managed
                                       AND p.enabled
                                       AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias, 'enabled', true))
                                     ORDER BY p.alias ASC
                                     LIMIT 1),
                                    vm.alias
                                )
                                  AND h.rate_kind = 'text'
                                  AND h.dimensions = '{}'::jsonb
                                  AND h.meter = ''
                                  AND h.current_revision IS NOT NULL
                            )
                        END
                    )
                )
            )
        ) AS callable_ready
    ) live
)
";

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct VendorModelReadinessRecord {
    pub vendor_id: Uuid,
    pub model_alias: String,
    pub upstream_model: String,
    pub vendor_revision: i64,
    pub discovery_status: String,
    pub pricing_status: String,
    pub pricing_source_url: Option<String>,
    pub pricing_source_digest: Option<String>,
    pub pricing_observed_at: Option<String>,
    pub pricing_basis: Option<String>,
    pub pricing_details: Value,
    pub probe_status: String,
    pub probe_response_model: Option<String>,
    pub probe_usage: Option<Value>,
    pub probe_http_status: Option<i32>,
    pub probe_verified_at: Option<String>,
    pub probe_cost_nanos: i64,
    pub callable_ready: bool,
    #[serde(default)]
    pub operator_disabled: bool,
    #[serde(default)]
    pub health_isolated: bool,
    #[serde(default)]
    pub health_issue: Option<String>,
    #[serde(default)]
    pub route_served_by_sibling: bool,
    pub next_check_at: Option<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DuplicateCredentialMatch {
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub short_label: String,
    pub key_alias: Option<String>,
    pub key_last4: Option<String>,
    pub same_last4_disambiguator: i32,
    pub enabled: bool,
    pub paused_at: Option<String>,
}

pub struct OnboardVendorCredentialInput<'a> {
    pub vendor_id: Uuid,
    pub name: &'a str,
    pub key_alias: Option<&'a str>,
    pub adapter: &'a str,
    pub api_base: &'a str,
    pub integration_type: Option<&'a str>,
    pub existing_provider_id: Option<Uuid>,
    pub create_supplier: bool,
    pub personal_owner: Option<Uuid>,
    pub access_scope: VendorAccessScope,
    pub security_domain_key: &'a str,
    pub account_scope_key: Option<&'a str>,
    pub credential_ciphertext: &'a [u8],
    pub credential_hmac_sha256: &'a [u8; 32],
    pub key_last4: Option<&'a str>,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: &'a str,
    pub probe_payer: &'a str,
    pub auto_publish_standard_price: bool,
    pub retail_publication_consent: bool,
    pub auto_publish_retail_margin_bps: i32,
    pub retail_publication_policy: &'a Value,
    pub idempotency_key: Uuid,
    pub actor: OperatorAuditActor,
}

pub struct StartCredentialVerificationInput<'a> {
    pub vendor_id: Uuid,
    pub job_id: Uuid,
    pub expected_vendor_revision: i64,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: &'a str,
    pub probe_payer: &'a str,
    pub auto_publish_standard_price: bool,
    pub retail_publication_consent: bool,
    pub auto_publish_retail_margin_bps: i32,
    pub retail_publication_policy: &'a Value,
    pub idempotency_key: Uuid,
    pub actor: OperatorAuditActor,
}

#[derive(Clone, Serialize)]
pub struct OnboardVendorCredentialResult {
    pub deduplicated: bool,
    pub vendor: VendorView,
    pub identity: VendorCredentialIdentity,
    pub provider_id: Option<Uuid>,
    pub provider_slug: Option<String>,
    pub provider_name: Option<String>,
    pub job: Option<VendorOnboardingJob>,
}

pub struct StartCandidateRotationInput<'a> {
    pub vendor_id: Uuid,
    pub job_id: Uuid,
    pub expected_vendor_revision: i64,
    pub security_domain_key: &'a str,
    pub candidate_account_scope_key: Option<&'a str>,
    pub candidate_ciphertext: &'a [u8],
    pub candidate_hmac_sha256: &'a [u8; 32],
    pub candidate_last4: Option<&'a str>,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: &'a str,
    pub probe_payer: &'a str,
    pub idempotency_key: Uuid,
    pub actor: OperatorAuditActor,
}

#[allow(clippy::large_enum_variant)]
pub enum StartCandidateRotationOutcome {
    Started(VendorOnboardingJob),
    DuplicateKey(DuplicateCredentialMatch),
}

/// Result of atomically consulting `vendor_onboarding_job_probes` under the
/// active lease fence BEFORE issuing any paid upstream probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeDispatchDecision {
    /// No prior probe exists and budget has been atomically reserved; caller may dispatch HTTP once.
    DispatchNow { expense_id: Uuid },
    /// A previous claim generation already verified this `(job_id, model_alias)` — reuse receipt!
    ReuseVerified {
        response_model: Option<String>,
        usage_json: Option<Value>,
        http_status: Option<i32>,
        cost_nanos: i64,
    },
    /// A previous claim generation received a 2xx response and settled actual usage,
    /// but the response was empty, version-mismatched, or lacked protocol method evidence.
    AlreadyUnverified {
        response_model: Option<String>,
        usage_json: Option<Value>,
        http_status: Option<i32>,
        cost_nanos: i64,
    },
    /// A previous claim generation already dispatched a paid probe whose outcome is unknown;
    /// MUST NOT re-dispatch and risk double charging.
    UncertainDoNotRetry { reserved_cost_nanos: i64 },
    /// A previous claim generation confirmed deterministic non-execution (e.g. 401/451/403/404).
    AlreadyFailed { http_status: Option<i32> },
    /// The saved connection or model changed since review. No expense was reserved.
    TargetChanged,
    /// Probe budget is not authorized or cap has been reached.
    BudgetExhausted,
}

pub struct ReserveJobProbeInput<'a> {
    pub job_id: Uuid,
    pub lease_owner: &'a str,
    pub claim_generation: i64,
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub vendor_revision: i64,
    pub model_alias: &'a str,
    pub upstream_model: &'a str,
    pub currency: &'a str,
    pub reserved_bound_nanos: i64,
    pub rate_snapshot: &'a Value,
}

pub struct FinalizeJobProbeInput<'a> {
    pub job_id: Uuid,
    pub lease_owner: &'a str,
    pub claim_generation: i64,
    pub model_alias: &'a str,
    pub new_state: &'a str,
    pub http_status: Option<i32>,
    pub response_model: Option<&'a str>,
    pub usage_json: Option<&'a Value>,
    pub actual_cost_nanos: Option<i64>,
    pub prompt_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct PlatformProbeExpenseRecord {
    pub id: Uuid,
    pub job_id: Uuid,
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub vendor_revision: i64,
    pub model_alias: String,
    pub upstream_model: String,
    pub payer: String,
    pub currency: String,
    pub reserved_bound_nanos: i64,
    pub actual_cost_nanos: Option<i64>,
    pub prompt_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub settlement_status: String,
    pub created_at: String,
    pub settled_at: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExistingVendorContractRate {
    pub purchase_request_fee_nanos: i64,
    pub offer_id: Uuid,
    pub rate_revision: Uuid,
    pub cache_write_rate: Option<i64>,
    pub reasoning_rate: Option<i64>,
    pub currency: String,
    pub prompt_rate_nanos: i64,
    pub completion_rate_nanos: i64,
    pub cached_prompt_rate_nanos: Option<i64>,
    pub context_tiers: Vec<crate::ContextPriceTier>,
    pub active: bool,
}

pub struct ActivateOnboardingModelInput<'a> {
    pub purchase_request_fee_nanos: i64,
    pub job_id: Uuid,
    pub lease_owner: &'a str,
    pub claim_generation: i64,
    pub vendor_id: Uuid,
    pub model_alias: &'a str,
    /// Shared canonical calling alias when multiple independent Providers serve
    /// the same calling model identity (e.g. `openai/qwen2.5-0.5b-instruct` while
    /// this Provider's route row is `magnolia/qwen2.5-0.5b-instruct`).
    pub canonical_calling_alias: Option<&'a str>,
    pub expected_model_revision: Option<i64>,
    pub resolved_agreement_id: Option<Uuid>,
    pub pricing_status: &'a str,
    pub currency: &'a str,
    pub prompt_rate_nanos: i64,
    pub completion_rate_nanos: i64,
    pub cached_prompt_rate_nanos: Option<i64>,
    pub cache_write_prompt_rate_nanos: Option<i64>,
    pub reasoning_completion_rate_nanos: Option<i64>,
    pub context_tiers: &'a [crate::ContextPriceTier],
    pub retail_idempotency_key: Uuid,
    pub effective_from_epoch: Option<i64>,
    pub effective_until_epoch: Option<i64>,
    pub resume_paused_vendor: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnboardingActivationOutcome {
    Activated {
        model_revision: i64,
        offer_id: Option<Uuid>,
        retail_status: &'static str,
    },
    Held {
        reason: &'static str,
    },
}

/// Authorization proof required inside `complete_candidate_key_rotation_swap`.
pub enum SwapAuthorization<'a> {
    /// Automatic zero-regression swap performed by an actively leased worker.
    /// Rejects if lease expired, claim_generation fenced, any active model lost,
    /// or any private-agreement offer lacks proven same procurement account.
    WorkerLease {
        lease_owner: &'a str,
        claim_generation: i64,
    },
    /// Explicit operator confirmation of a `waiting_confirmation` rotation job
    /// after reviewing live coverage reduction and/or procurement-account boundary.
    /// Transaction re-verifies live missing models match `approved_lost_models`
    /// verbatim and never blindly re-authorizes unproven cross-account private contracts.
    ConfirmedReduction {
        actor: OperatorAuditActor,
        approved_lost_models: &'a [String],
        allow_unproven_account_deactivation: bool,
    },
}

pub struct UpsertModelReadinessInput<'a> {
    pub vendor_id: Uuid,
    /// Active mapping only. A rotation stages a separate candidate credential.
    pub expected_model_revision: Option<i64>,
    pub model_alias: &'a str,
    pub upstream_model: &'a str,
    pub vendor_revision: i64,
    pub discovery_status: &'a str,
    pub pricing_status: &'a str,
    pub pricing_source_url: Option<&'a str>,
    pub pricing_source_digest: Option<&'a str>,
    pub pricing_basis: Option<&'a str>,
    pub pricing_details: &'a Value,
    pub probe_status: &'a str,
    pub probe_response_model: Option<&'a str>,
    pub probe_usage: Option<&'a Value>,
    pub probe_http_status: Option<i32>,
    pub probe_cost_nanos: i64,
    pub callable_ready: bool,
    pub next_check_after_seconds: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModalityTokenDetail {
    pub modality: String,
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
}

fn normalize_api_base(api_base: &str) -> String {
    api_base
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches('/')
        .to_owned()
}

fn dedup_advisory_lock_key(hmac: &[u8; 32]) -> i64 {
    i64::from_be_bytes([
        hmac[0], hmac[1], hmac[2], hmac[3], hmac[4], hmac[5], hmac[6], hmac[7],
    ])
}

async fn allocate_next_short_label(
    tx: &mut Transaction<'_, Postgres>,
    provider_id: Option<Uuid>,
) -> Result<String, StoreError> {
    let existing_count: i64 = if let Some(pid) = provider_id {
        sqlx::query("SELECT id FROM provider_businesses WHERE id = $1 FOR UPDATE")
            .bind(pid)
            .fetch_optional(&mut **tx)
            .await?;
        sqlx::query_scalar("SELECT count(*) FROM vendor_credential_metadata WHERE provider_id = $1")
            .bind(pid)
            .fetch_one(&mut **tx)
            .await?
    } else {
        0
    };
    let next_num = existing_count.saturating_add(1);
    Ok(format!("K-{next_num:02}"))
}

async fn compute_same_last4_disambiguator(
    tx: &mut Transaction<'_, Postgres>,
    provider_id: Option<Uuid>,
    exclude_vendor_id: Uuid,
    key_last4: Option<&str>,
) -> Result<i32, StoreError> {
    let (Some(pid), Some(last4)) = (provider_id, key_last4) else {
        return Ok(1);
    };
    let max_existing: Option<i32> = sqlx::query_scalar(
        "SELECT MAX(same_last4_disambiguator)
         FROM vendor_credential_metadata
         WHERE provider_id = $1
           AND key_last4 = $2
           AND vendor_id <> $3",
    )
    .bind(pid)
    .bind(last4)
    .bind(exclude_vendor_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(max_existing.unwrap_or(0).saturating_add(1))
}

/// Check the exact mapping read by the gateway under the job transaction.
/// Existing jobs replay first, including a qualification that advanced its own revision.
async fn check_probe_model(
    tx: &mut Transaction<'_, Postgres>,
    model: &crate::VendorModelView,
    expected: i64,
) -> Result<(), StoreError> {
    if model.revision != expected {
        return Err(StoreError::Conflict);
    }
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT revision FROM vendor_models
         WHERE vendor_id = $1 AND alias = $2 AND upstream_model = $3 FOR SHARE",
    )
    .bind(model.vendor_id)
    .bind(&model.alias)
    .bind(&model.upstream_model)
    .fetch_optional(&mut **tx)
    .await?;
    if found != Some(expected) {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

/// Keep the metadata stable until the caller commits. A scoped onboarding
/// job may be qualifying a sibling that is not yet a serving credential.
async fn lock_probe_mapping(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    vendor_id: Uuid,
    vendor_revision: i64,
    alias: &str,
    revision: i64,
    upstream_model: &str,
) -> Result<bool, StoreError> {
    let row = sqlx::query(
        "SELECT 1 FROM vendors v
         JOIN vendor_models m ON m.alias = $3
         JOIN vendor_onboarding_jobs j ON j.id = $6 AND j.vendor_id = v.id
         WHERE v.id = $1 AND v.revision = $2 AND m.revision = $4 AND m.upstream_model = $5
           AND (niu_vendor_serves_model(v.id, m.alias)
             OR (j.job_kind IN ('connect', 'reverify')
                 AND j.retail_publication_policy->'model_aliases' ? m.alias
                 AND niu_vendor_matches_model_pool(v.id, m.alias)))
         FOR SHARE OF v, m",
    )
    .bind(vendor_id)
    .bind(vendor_revision)
    .bind(alias)
    .bind(revision)
    .bind(upstream_model)
    .bind(job_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.is_some())
}

/// Strictly verify an active worker lease fence inside an open transaction.
/// Expired leases, mismatched owners, mismatched claim generations, or terminal
/// job states are unconditionally rejected with `StoreError::Conflict`.
async fn assert_active_job_lease(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    lease_owner: &str,
    claim_generation: i64,
) -> Result<(), StoreError> {
    if lease_owner.trim().is_empty() || claim_generation < 1 {
        return Err(StoreError::Conflict);
    }
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM vendor_onboarding_jobs
            WHERE id = $1
              AND lease_owner = $2
              AND claim_generation = $3
              AND lease_expires_at > clock_timestamp()
              AND status = 'running'
        )",
    )
    .bind(job_id)
    .bind(lease_owner)
    .bind(claim_generation)
    .fetch_one(&mut **tx)
    .await?;
    if !valid {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

const VENDOR_COLS: &str = "id,name,adapter,api_base,enabled,revision,(octet_length(credential_ciphertext) > 0) AS has_credential";

const JOB_COLS: &str = "id, vendor_id, provider_id, job_kind, expected_vendor_revision,
    candidate_revision, candidate_last4, candidate_account_scope_key, status, phase,
    claim_generation, probe_budget_authorized, probe_budget_cap_nanos, probe_budget_currency, probe_spent_nanos,
    probe_payer, auto_publish_standard_price, retail_publication_consent,
    auto_publish_retail_margin_bps, retail_publication_policy,
    discovered_count, priced_count, verified_count, ready_count,
    missing_pricing_count, error_code, error_category, error_message, coverage_diff,
    attempt_count,
    CASE WHEN next_retry_at IS NOT NULL THEN to_char(next_retry_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS next_retry_at,
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at,
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS updated_at,
    CASE WHEN completed_at IS NOT NULL THEN to_char(completed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS completed_at";

const IDENTITY_COLS: &str = "vendor_id, provider_id, short_label, key_alias, key_last4,
    same_last4_disambiguator, account_scope_key,
    to_char(added_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS added_at,
    CASE WHEN last_rotated_at IS NOT NULL THEN to_char(last_rotated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS last_rotated_at,
    CASE WHEN paused_at IS NOT NULL THEN to_char(paused_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS paused_at,
    CASE WHEN retired_at IS NOT NULL THEN to_char(retired_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS retired_at,
    CASE WHEN last_verified_at IS NOT NULL THEN to_char(last_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS last_verified_at,
    last_verified_revision, last_verification_status,
    last_verification_summary, active_vendor_revision";

/// Helper: apply target gross margin basis points (`0 <= bps < 10_000`)
/// using exact integer ceiling `ceil(cost * 10_000 / (10_000 - bps))`.
fn apply_margin_bps_ceil(cost_nanos: i64, margin_bps: i32) -> Result<i64, StoreError> {
    if cost_nanos < 0 || !(0..10_000).contains(&margin_bps) {
        return Err(StoreError::InvalidPrice);
    }
    if margin_bps == 0 || cost_nanos == 0 {
        return Ok(cost_nanos);
    }
    let denom = i128::from(10_000 - margin_bps);
    let num = i128::from(cost_nanos)
        .checked_mul(10_000)
        .ok_or(StoreError::InvalidPrice)?;
    let ceil = num.checked_add(denom - 1).ok_or(StoreError::InvalidPrice)? / denom;
    i64::try_from(ceil).map_err(|_| StoreError::InvalidPrice)
}

#[derive(Clone, Debug)]
pub(crate) struct EffectivePurchaseSchedule {
    pub(crate) request_fee: i64,
    pub(crate) currency: String,
    pub(crate) prompt: i64,
    pub(crate) completion: i64,
    pub(crate) cached_prompt: Option<i64>,
    pub(crate) cache_write_prompt: Option<i64>,
    pub(crate) reasoning_completion: Option<i64>,
    pub(crate) tiers: Vec<crate::ContextTierRates>,
}

/// Compare every billing dimension (input, output, cached read, cache write, reasoning)
/// across the union of all context-tier thresholds in both purchase and retail schedules.
/// Returns `true` if ANY selling dimension is strictly below purchase cost ("倒挂").
pub(crate) fn text_retail_below_purchase_cost(
    retail: &crate::NormalizedTextRetailRates,
    purchase: &EffectivePurchaseSchedule,
) -> bool {
    if retail.request_fee_nanos < purchase.request_fee {
        return true;
    }
    let mut thresholds: BTreeSet<i64> = BTreeSet::new();
    thresholds.insert(0);
    for t in &purchase.tiers {
        thresholds.insert(t.minimum_input_tokens);
    }
    for t in &retail.context_tiers {
        thresholds.insert(t.minimum_input_tokens);
    }
    for tok in thresholds {
        let p_tier = purchase
            .tiers
            .iter()
            .filter(|t| t.minimum_input_tokens <= tok)
            .max_by_key(|t| t.minimum_input_tokens);
        let (p_in, p_out, p_cached, p_write, p_reason) = match p_tier {
            Some(t) => (
                t.ordinary.prompt,
                t.ordinary.completion,
                t.cached_prompt.unwrap_or(t.ordinary.prompt),
                t.cache_write_prompt.unwrap_or(t.ordinary.prompt),
                t.reasoning_completion.unwrap_or(t.ordinary.completion),
            ),
            None => (
                purchase.prompt,
                purchase.completion,
                purchase.cached_prompt.unwrap_or(purchase.prompt),
                purchase.cache_write_prompt.unwrap_or(purchase.prompt),
                purchase.reasoning_completion.unwrap_or(purchase.completion),
            ),
        };

        let r_tier = retail
            .context_tiers
            .iter()
            .filter(|t| t.minimum_input_tokens <= tok)
            .max_by_key(|t| t.minimum_input_tokens);
        let (r_in, r_out, r_cached, r_write, r_reason) = match r_tier {
            Some(t) => (
                t.ordinary.prompt,
                t.ordinary.completion,
                t.cached_prompt.unwrap_or(t.ordinary.prompt),
                t.cache_write_prompt.unwrap_or(t.ordinary.prompt),
                t.reasoning_completion.unwrap_or(t.ordinary.completion),
            ),
            None => (
                retail.ordinary.prompt,
                retail.ordinary.completion,
                retail.cached_prompt.unwrap_or(retail.ordinary.prompt),
                retail.cache_write_prompt.unwrap_or(retail.ordinary.prompt),
                retail
                    .reasoning_completion
                    .unwrap_or(retail.ordinary.completion),
            ),
        };

        if r_in < p_in
            || r_out < p_out
            || r_cached < p_cached
            || r_write < p_write
            || r_reason < p_reason
        {
            return true;
        }
    }
    false
}

pub(crate) async fn adjust_probe_budget(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    reserved_cost: i64,
    final_budget_cost: i64,
) -> Result<(), StoreError> {
    if final_budget_cost > reserved_cost {
        // Stop unattended retries under exactly the grant that funded this
        // dispatch. Do not revoke a newer decision or hide the actual bill.
        sqlx::query(
            "UPDATE provider_rate_recovery r SET expires_at=clock_timestamp()
                 FROM vendor_onboarding_jobs j
                 WHERE j.id=$1 AND j.job_kind='auto_recovery' AND j.vendor_id=r.vendor_id
                   AND r.version=(j.retail_publication_policy->>'recovery_version')::bigint
                   AND r.expires_at > clock_timestamp()",
        )
        .bind(job_id)
        .execute(&mut **tx)
        .await?;
    }

    // Reconcile reserved budget delta cleanly (refunding reserved bound on non-execution
    // or settling exact delta between reserved bound and actual usage cost).
    let delta = final_budget_cost - reserved_cost;
    if delta != 0 {
        sqlx::query(
            "UPDATE vendor_onboarding_jobs
                 SET probe_spent_nanos = GREATEST(0, probe_spent_nanos + $2),
                     updated_at = clock_timestamp()
                 WHERE id = $1",
        )
        .bind(job_id)
        .bind(delta)
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

impl Store {
    /// Atomically onboard a provider credential OR return the existing duplicate
    /// credential within the same `(security_domain, adapter, api_base)` without
    /// resurrecting a paused key.
    pub async fn onboard_or_dedup_vendor_credential(
        &self,
        input: OnboardVendorCredentialInput<'_>,
    ) -> Result<OnboardVendorCredentialResult, StoreError> {
        let funding_matches = match input.personal_owner {
            Some(owner) => {
                input.access_scope != VendorAccessScope::Commercial
                    && input.security_domain_key == format!("org:{owner}")
                    && input.probe_payer == "owner_account"
            }
            None => {
                input.access_scope == VendorAccessScope::Commercial
                    && input.security_domain_key == "commercial"
                    && input.probe_payer == "platform"
            }
        };
        if !funding_matches
            || input.probe_budget_cap_nanos < 0
            || !(0..10_000).contains(&input.auto_publish_retail_margin_bps)
            || (input.auto_publish_standard_price && !input.retail_publication_consent)
            || (input.auto_publish_standard_price && !input.probe_budget_authorized)
        {
            return Err(StoreError::InvalidVendor);
        }
        let normalized_base = normalize_api_base(input.api_base);
        let adapter_lower = input.adapter.trim().to_ascii_lowercase();
        let trimmed_alias = input.key_alias.map(str::trim).filter(|s| !s.is_empty());

        let mut tx = self.begin_route_write().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(dedup_advisory_lock_key(input.credential_hmac_sha256))
            .execute(&mut *tx)
            .await?;

        let existing_vendor_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT vendor_id
             FROM vendor_credential_metadata
             WHERE security_domain_key = $1
               AND adapter = $2
               AND api_base_normalized = $3
               AND credential_hmac_sha256 = $4
               AND retired_at IS NULL
             LIMIT 1",
        )
        .bind(input.security_domain_key)
        .bind(&adapter_lower)
        .bind(&normalized_base)
        .bind(input.credential_hmac_sha256.as_slice())
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(existing_id) = existing_vendor_id {
            let vendor_query = format!("SELECT {VENDOR_COLS} FROM vendors WHERE id = $1");
            let vendor: VendorView = sqlx::query_as(&vendor_query)
                .bind(existing_id)
                .fetch_one(&mut *tx)
                .await?;
            let id_query = format!(
                "SELECT {IDENTITY_COLS} FROM vendor_credential_metadata WHERE vendor_id = $1"
            );
            let identity: VendorCredentialIdentity = sqlx::query_as(&id_query)
                .bind(existing_id)
                .fetch_one(&mut *tx)
                .await?;
            let provider: Option<(Uuid, String, String)> = sqlx::query_as(
                "SELECT p.id, p.slug, p.name
                 FROM vendor_supplier_ownership vso
                 JOIN provider_businesses p ON p.id = vso.provider_id
                 WHERE vso.vendor_id = $1",
            )
            .bind(existing_id)
            .fetch_optional(&mut *tx)
            .await?;
            let job_query = format!(
                "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
                 WHERE vendor_id = $1
                 ORDER BY created_at DESC, id DESC
                 LIMIT 1"
            );
            let job: Option<VendorOnboardingJob> = sqlx::query_as(&job_query)
                .bind(existing_id)
                .fetch_optional(&mut *tx)
                .await?;
            self.commit_route_write(tx).await?;
            return Ok(OnboardVendorCredentialResult {
                deduplicated: true,
                vendor,
                identity,
                provider_id: provider.as_ref().map(|p| p.0),
                provider_slug: provider.as_ref().map(|p| p.1.clone()),
                provider_name: provider.as_ref().map(|p| p.2.clone()),
                job,
            });
        }

        let provider_row: Option<(Uuid, String, String)> = if let Some(pid) =
            input.existing_provider_id
        {
            let found: Option<(Uuid, String, String)> = sqlx::query_as(
                "SELECT id, slug, name FROM provider_businesses WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
            )
            .bind(pid)
            .fetch_optional(&mut *tx)
            .await?;
            if found.is_none() {
                return Err(StoreError::Conflict);
            }
            found
        } else if input.create_supplier {
            let existing_preset: Option<(Uuid, String, String)> =
                if let Some(integ) = input.integration_type {
                    sqlx::query_as(
                        "SELECT p.id, p.slug, p.name
                         FROM provider_businesses p
                         JOIN provider_integration_settings pi ON pi.provider_id = p.id
                         WHERE pi.integration_type = $1 AND p.deleted_at IS NULL
                         ORDER BY p.created_at ASC
                         LIMIT 1
                         FOR UPDATE OF p",
                    )
                    .bind(integ)
                    .fetch_optional(&mut *tx)
                    .await?
                } else {
                    None
                };
            if let Some(found) = existing_preset {
                Some(found)
            } else {
                let pid = Uuid::new_v4();
                let slug = crate::workspace_creation::workspace_slug_from_name(input.name);
                let name_trimmed = input.name.trim();
                sqlx::query("INSERT INTO provider_businesses(id, name, slug) VALUES($1, $2, $3)")
                    .bind(pid)
                    .bind(name_trimmed)
                    .bind(&slug)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "INSERT INTO provider_audit_events(provider_id, action, resource_id) VALUES($1, 'provider_created', $1)",
                )
                .bind(pid)
                .execute(&mut *tx)
                .await?;
                if let Some(integ) = input.integration_type {
                    sqlx::query(
                        "INSERT INTO provider_integration_settings(provider_id, integration_type, revision)
                         VALUES($1, $2, 1)
                         ON CONFLICT (provider_id) DO NOTHING",
                    )
                    .bind(pid)
                    .bind(integ)
                    .execute(&mut *tx)
                    .await?;
                }
                Some((pid, slug, name_trimmed.to_owned()))
            }
        } else {
            None
        };

        let provider_id = provider_row.as_ref().map(|p| p.0);
        let short_label = allocate_next_short_label(&mut tx, provider_id).await?;
        let disambiguator = compute_same_last4_disambiguator(
            &mut tx,
            provider_id,
            input.vendor_id,
            input.key_last4,
        )
        .await?;

        let base_vendor_name = trimmed_alias
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} {}", input.name.trim(), short_label));
        let vendor_name = {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM vendors WHERE lower(name) = lower($1))",
            )
            .bind(&base_vendor_name)
            .fetch_one(&mut *tx)
            .await?;
            if exists {
                format!(
                    "{} ({})",
                    base_vendor_name,
                    &input.vendor_id.simple().to_string()[..6]
                )
            } else {
                base_vendor_name
            }
        };

        let insert_vendor = format!(
            "INSERT INTO vendors(id, name, adapter, api_base, enabled, credential_ciphertext)
             VALUES($1, $2, $3, $4, TRUE, $5)
             RETURNING {VENDOR_COLS}"
        );
        let vendor: VendorView = sqlx::query_as(&insert_vendor)
            .bind(input.vendor_id)
            .bind(&vendor_name)
            .bind(&adapter_lower)
            .bind(input.api_base.trim())
            .bind(input.credential_ciphertext)
            .fetch_one(&mut *tx)
            .await?;

        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
             VALUES($1, NULL, 'vendor_created', $2)",
        )
        .bind(vendor.id)
        .bind(vendor.revision)
        .execute(&mut *tx)
        .await?;

        if let Some(pid) = provider_id {
            sqlx::query(
                "INSERT INTO vendor_supplier_ownership(vendor_id, provider_id) VALUES($1, $2)",
            )
            .bind(vendor.id)
            .bind(pid)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                 VALUES($1, NULL, 'supplier_associated', $2)",
            )
            .bind(vendor.id)
            .bind(vendor.revision)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(owner) = input.personal_owner {
            sqlx::query(
                "INSERT INTO personal_vendor_ownership(vendor_id, organization_id, access_scope)
                 VALUES($1, $2, $3)",
            )
            .bind(vendor.id)
            .bind(owner)
            .bind(input.access_scope.as_str())
            .execute(&mut *tx)
            .await?;
        }

        let effective_account_scope = input
            .account_scope_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("vendor:{}:rev:{}", vendor.id, vendor.revision));

        let insert_meta = format!(
            "INSERT INTO vendor_credential_metadata (
                vendor_id, provider_id, short_label, key_alias, key_last4,
                same_last4_disambiguator, security_domain_key, adapter,
                api_base_normalized, credential_hmac_sha256, account_scope_key,
                active_vendor_revision
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            RETURNING {IDENTITY_COLS}"
        );
        let identity: VendorCredentialIdentity = sqlx::query_as(&insert_meta)
            .bind(vendor.id)
            .bind(provider_id)
            .bind(&short_label)
            .bind(trimmed_alias)
            .bind(input.key_last4)
            .bind(disambiguator)
            .bind(input.security_domain_key)
            .bind(&adapter_lower)
            .bind(&normalized_base)
            .bind(input.credential_hmac_sha256.as_slice())
            .bind(&effective_account_scope)
            .bind(vendor.revision)
            .fetch_one(&mut *tx)
            .await?;

        let (actor_kind, actor_op) = input.actor.kind_and_id();
        let insert_job = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                status, phase, probe_budget_authorized, probe_budget_cap_nanos,
                probe_payer, auto_publish_standard_price, retail_publication_consent,
                auto_publish_retail_margin_bps, retail_publication_policy,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES ($1, $2, $3, 'connect', $4, 'queued', 'auth_check', $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_job)
            .bind(Uuid::new_v4())
            .bind(vendor.id)
            .bind(provider_id)
            .bind(vendor.revision)
            .bind(input.probe_budget_authorized)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(input.auto_publish_standard_price)
            .bind(input.retail_publication_consent)
            .bind(input.auto_publish_retail_margin_bps)
            .bind(input.retail_publication_policy)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;

        self.commit_route_write(tx).await?;
        Ok(OnboardVendorCredentialResult {
            deduplicated: false,
            vendor,
            identity,
            provider_id: provider_row.as_ref().map(|p| p.0),
            provider_slug: provider_row.as_ref().map(|p| p.1.clone()),
            provider_name: provider_row.as_ref().map(|p| p.2.clone()),
            job: Some(job),
        })
    }

    /// Start a durable verification job (`job_kind = 'reverify'`) against an
    /// already-saved credential (e.g., continuing after free discovery-only mode)
    /// without requiring the operator to re-enter the API key.
    pub async fn start_credential_verification_job(
        &self,
        input: StartCredentialVerificationInput<'_>,
    ) -> Result<VendorOnboardingJob, StoreError> {
        if input.probe_budget_cap_nanos < 0
            || !matches!(input.probe_payer, "platform" | "owner_account")
            || !(0..10_000).contains(&input.auto_publish_retail_margin_bps)
            || (input.auto_publish_standard_price && !input.retail_publication_consent)
            || (input.auto_publish_standard_price && !input.probe_budget_authorized)
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_route_write().await?;
        let row: Option<(bool, i64, bool, Option<Uuid>)> = sqlx::query_as(
            "SELECT v.enabled, v.revision, (octet_length(v.credential_ciphertext) > 0), vso.provider_id
             FROM vendors v
             LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
             WHERE v.id = $1
             FOR UPDATE OF v",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((enabled, live_rev, has_cred, provider_id)) = row else {
            return Err(StoreError::Conflict);
        };
        if !enabled || !has_cred || live_rev != input.expected_vendor_revision {
            return Err(StoreError::Conflict);
        }

        let existing_idem = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1 AND idempotency_key = $2"
        );
        if let Some(existing) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_idem)
            .bind(input.vendor_id)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            if existing.probe_budget_currency != input.probe_budget_currency {
                return Err(StoreError::Conflict);
            }
            self.commit_route_write(tx).await?;
            return Ok(existing);
        }

        let has_running: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM vendor_onboarding_jobs
                WHERE vendor_id = $1
                  AND job_kind IN ('connect', 'reverify')
                  AND status IN ('queued', 'running')
            )",
        )
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_running {
            return Err(StoreError::Conflict);
        }

        // Activation requires a locked identity. Resolve it before any paid
        // work so a missing legacy row cannot turn a successful probe into a hold.
        let isolated: Option<bool> = sqlx::query_scalar(
            "SELECT paused_at IS NOT NULL OR retired_at IS NOT NULL
             FROM vendor_credential_metadata WHERE vendor_id=$1 FOR UPDATE",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        match isolated {
            Some(true) => return Err(StoreError::Conflict),
            None => {
                Self::ensure_key_identity(&mut tx, input.vendor_id, None)
                    .await?
                    .ok_or(StoreError::Conflict)?;
            }
            Some(false) => {}
        }

        // Supersede any stale `waiting_pricing` / `waiting_verification` jobs for this
        // credential so a 15-minute background retry NEVER re-runs after an explicit verification.
        sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET status = 'cancelled',
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1
               AND id <> $2
               AND job_kind IN ('connect', 'reverify', 'refresh_pricing')
               AND status IN ('waiting_pricing', 'waiting_verification')",
        )
        .bind(input.vendor_id)
        .bind(input.job_id)
        .execute(&mut *tx)
        .await?;

        let (actor_kind, actor_op) = input.actor.kind_and_id();
        let insert_job = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                status, phase, probe_budget_authorized, probe_budget_cap_nanos,
                probe_payer, auto_publish_standard_price, retail_publication_consent,
                auto_publish_retail_margin_bps, retail_publication_policy,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES ($1, $2, $3, 'reverify', $4, 'queued', 'auth_check', $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_job)
            .bind(input.job_id)
            .bind(input.vendor_id)
            .bind(provider_id)
            .bind(live_rev)
            .bind(input.probe_budget_authorized)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(input.auto_publish_standard_price)
            .bind(input.retail_publication_consent)
            .bind(input.auto_publish_retail_margin_bps)
            .bind(input.retail_publication_policy)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;

        self.commit_route_write(tx).await?;
        Ok(job)
    }

    /// Stage a rotation candidate encrypted inside a durable job WITHOUT mutating
    /// the live active credential or its commercial offers until candidate verification,
    /// live model coverage comparison, and procurement account scope checks pass.
    pub async fn start_candidate_key_rotation(
        &self,
        input: StartCandidateRotationInput<'_>,
    ) -> Result<StartCandidateRotationOutcome, StoreError> {
        let mut tx = self.begin_route_write().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(dedup_advisory_lock_key(input.candidate_hmac_sha256))
            .execute(&mut *tx)
            .await?;

        let vendor_row: Option<(String, String, i64, Option<Uuid>)> = sqlx::query_as(
            "SELECT v.adapter, v.api_base, v.revision, vso.provider_id
             FROM vendors v
             LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
             WHERE v.id = $1
             FOR UPDATE OF v",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((adapter, api_base, current_revision, provider_id)) = vendor_row else {
            return Err(StoreError::Conflict);
        };
        if current_revision != input.expected_vendor_revision {
            return Err(StoreError::Conflict);
        }
        let normalized_base = normalize_api_base(&api_base);
        let adapter_lower = adapter.trim().to_ascii_lowercase();

        type DupRow = (
            Uuid,
            Option<Uuid>,
            String,
            Option<String>,
            Option<String>,
            i32,
            bool,
            Option<String>,
        );
        let dup: Option<DupRow> = sqlx::query_as(
            "SELECT m.vendor_id, m.provider_id, m.short_label, m.key_alias,
                    m.key_last4, m.same_last4_disambiguator, v.enabled,
                    CASE WHEN m.paused_at IS NOT NULL THEN to_char(m.paused_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END
             FROM vendor_credential_metadata m
             JOIN vendors v ON v.id = m.vendor_id
             WHERE m.security_domain_key = $1
               AND m.adapter = $2
               AND m.api_base_normalized = $3
               AND m.credential_hmac_sha256 = $4
               AND m.retired_at IS NULL
             LIMIT 1",
        )
        .bind(input.security_domain_key)
        .bind(&adapter_lower)
        .bind(&normalized_base)
        .bind(input.candidate_hmac_sha256.as_slice())
        .fetch_optional(&mut *tx)
        .await?;

        if let Some((
            vendor_id,
            provider_id,
            short_label,
            key_alias,
            key_last4,
            same_last4_disambiguator,
            enabled,
            paused_at,
        )) = dup
        {
            self.commit_route_write(tx).await?;
            return Ok(StartCandidateRotationOutcome::DuplicateKey(
                DuplicateCredentialMatch {
                    vendor_id,
                    provider_id,
                    short_label,
                    key_alias,
                    key_last4,
                    same_last4_disambiguator,
                    enabled,
                    paused_at,
                },
            ));
        }

        let existing_idem_query = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1 AND idempotency_key = $2"
        );
        if let Some(existing) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_idem_query)
            .bind(input.vendor_id)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            self.commit_route_write(tx).await?;
            return Ok(StartCandidateRotationOutcome::Started(existing));
        }

        let has_active_rotation: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM vendor_onboarding_jobs
                WHERE vendor_id = $1
                  AND job_kind = 'rotate_candidate'
                  AND status IN ('queued', 'running', 'waiting_pricing', 'waiting_confirmation')
            )",
        )
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        if has_active_rotation {
            return Err(StoreError::Conflict);
        }

        let candidate_revision = current_revision
            .checked_add(1)
            .ok_or(StoreError::Conflict)?;
        let (actor_kind, actor_op) = input.actor.kind_and_id();
        // Revision N+1 is scratch space until cutover. Never inherit a cancelled
        // candidate's model list, prices or evidence. Job probe history is separate.
        sqlx::query("DELETE FROM vendor_model_readiness WHERE vendor_id=$1 AND vendor_revision=$2")
            .bind(input.vendor_id)
            .bind(candidate_revision)
            .execute(&mut *tx)
            .await?;
        let trimmed_candidate_scope = input
            .candidate_account_scope_key
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let insert_job = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                candidate_revision, candidate_ciphertext, candidate_last4,
                candidate_hmac_sha256, candidate_account_scope_key, status, phase,
                probe_budget_authorized, probe_budget_cap_nanos, probe_payer,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES (
                $1, $2, $3, 'rotate_candidate', $4, $5, $6, $7, $8, $9,
                'queued', 'auth_check', $10, $11, $12, $13, $14, $15, $16)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_job)
            .bind(input.job_id)
            .bind(input.vendor_id)
            .bind(provider_id)
            .bind(current_revision)
            .bind(candidate_revision)
            .bind(input.candidate_ciphertext)
            .bind(input.candidate_last4)
            .bind(input.candidate_hmac_sha256.as_slice())
            .bind(trimmed_candidate_scope)
            .bind(input.probe_budget_authorized)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;

        self.commit_route_write(tx).await?;
        Ok(StartCandidateRotationOutcome::Started(job))
    }

    /// Claim a leased onboarding/rotation job, atomically incrementing its
    /// monotonic `claim_generation` fencing token. Only queued/waiting jobs or
    /// jobs whose prior lease has genuinely expired (`lease_expires_at <= clock_timestamp()`)
    /// may be claimed.
    #[allow(clippy::type_complexity)]
    pub async fn claim_vendor_onboarding_job(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        lease_seconds: i64,
    ) -> Result<Option<(VendorOnboardingJob, Option<Vec<u8>>, Option<Vec<u8>>)>, StoreError> {
        if lease_owner.trim().is_empty() {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_bounded_recording().await?;
        // Before claiming a scheduled `waiting_pricing` retry, cancel it immediately if a newer
        // verification job already exists, if the credential changed revision/paused, or if the
        // credential already has callable models at this revision (zero duplicate paid probes!).
        let stale_waiting: Option<Uuid> = sqlx::query_scalar(
            "UPDATE vendor_onboarding_jobs j
             SET status = 'cancelled',
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             FROM vendors v
             WHERE j.id = $1
               AND v.id = j.vendor_id
               AND j.status = 'waiting_pricing'
               AND (
                   NOT v.enabled
                   OR v.revision <> j.expected_vendor_revision
                   OR EXISTS (
                       SELECT 1 FROM vendor_onboarding_jobs newer
                       WHERE newer.vendor_id = j.vendor_id
                         AND newer.id <> j.id
                         AND newer.job_kind IN ('connect', 'reverify', 'refresh_pricing')
                         AND newer.created_at >= j.created_at
                         AND newer.status IN ('queued', 'running', 'succeeded', 'waiting_pricing', 'waiting_verification')
                   )
                   OR EXISTS (
                       SELECT 1 FROM vendor_model_readiness r
                       WHERE r.vendor_id = v.id
                         AND r.vendor_revision = v.revision
                         AND (
                             r.callable_ready = TRUE
                             OR (
                                 r.probe_status = 'verified'
                                 AND r.pricing_status IN ('verified_official', 'verified_contract', 'verified_free')
                             )
                         )
                   )
               )
             RETURNING j.id",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        if stale_waiting.is_some() {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        let claimed: Option<Uuid> = sqlx::query_scalar(
            "UPDATE vendor_onboarding_jobs
             SET status = 'running',
                 lease_owner = $2,
                 lease_expires_at = clock_timestamp() + make_interval(secs => $3),
                 claim_generation = claim_generation + 1,
                 attempt_count = attempt_count + 1,
                 updated_at = clock_timestamp()
             WHERE id = $1
               AND job_kind <> 'protocol_qualification'
               AND status IN ('queued', 'running', 'waiting_pricing')
               AND (lease_expires_at IS NULL OR lease_expires_at <= clock_timestamp())
             RETURNING id",
        )
        .bind(job_id)
        .bind(lease_owner)
        .bind(lease_seconds.max(1) as f64)
        .fetch_optional(&mut *tx)
        .await?;
        if claimed.is_none() {
            return Ok(None);
        }
        let job_query = format!("SELECT {JOB_COLS} FROM vendor_onboarding_jobs WHERE id = $1");
        let job: VendorOnboardingJob = sqlx::query_as(&job_query)
            .bind(job_id)
            .fetch_one(&mut *tx)
            .await?;
        let secrets: (Option<Vec<u8>>, Option<Vec<u8>>) = sqlx::query_as(
            "SELECT candidate_ciphertext, candidate_hmac_sha256
             FROM vendor_onboarding_jobs WHERE id = $1",
        )
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(Some((job, secrets.0, secrets.1)))
    }

    /// Renew an active lease while strictly checking `(lease_owner, claim_generation)`
    /// and `lease_expires_at > clock_timestamp()`. Returns `false` if fenced/expired.
    pub async fn renew_vendor_onboarding_job_lease(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        lease_seconds: i64,
    ) -> Result<bool, StoreError> {
        let rows = sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET lease_expires_at = clock_timestamp() + make_interval(secs => $4),
                 updated_at = clock_timestamp()
             WHERE id = $1
               AND lease_owner = $2
               AND claim_generation = $3
               AND lease_expires_at > clock_timestamp()
               AND status = 'running'",
        )
        .bind(job_id)
        .bind(lease_owner)
        .bind(claim_generation)
        .bind(lease_seconds.max(10) as f64)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(rows == 1)
    }

    /// Atomically reserve a paid upstream probe slot in `vendor_onboarding_job_probes`
    /// and record the pre-dispatch `platform_probe_expenses` (`reconciliation_required`)
    /// entry under the active `(lease_owner, claim_generation, lease_expires_at > now)` fence.
    /// `reserved_bound_nanos` MUST be computed from verified applicable model rates and
    /// constrained probe token bounds—never a fixed magic constant.
    /// Reclaiming a job at a higher `claim_generation` NEVER re-dispatches an already
    /// verified, unverified-2xx, or uncertain-outcome paid probe!
    pub async fn reserve_job_probe_dispatch(
        &self,
        input: ReserveJobProbeInput<'_>,
    ) -> Result<ProbeDispatchDecision, StoreError> {
        self.reserve_probe(input, None).await
    }

    /// A single approval can cover multiple HTTP calls. Check the reviewed
    /// mapping for each new reservation, including protocol-specific slots
    /// whose ledger alias differs from the saved model alias.
    pub async fn reserve_model_probe_dispatch(
        &self,
        input: ReserveJobProbeInput<'_>,
        alias: &str,
        revision: i64,
    ) -> Result<ProbeDispatchDecision, StoreError> {
        self.reserve_probe(input, Some((alias, revision))).await
    }

    async fn reserve_probe(
        &self,
        input: ReserveJobProbeInput<'_>,
        model: Option<(&str, i64)>,
    ) -> Result<ProbeDispatchDecision, StoreError> {
        if input.reserved_bound_nanos < 0
            || input.currency.len() != 3
            || !input.currency.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let job_row: Option<(bool, i64, i64, String, String, bool)> = sqlx::query_as(
            "SELECT probe_budget_authorized, probe_budget_cap_nanos, probe_spent_nanos, probe_payer, probe_budget_currency, job_kind='auto_recovery'
             FROM vendor_onboarding_jobs
             WHERE id = $1
               AND lease_owner = $2
               AND claim_generation = $3
               AND lease_expires_at > clock_timestamp()
               AND status = 'running'
             FOR UPDATE",
        )
        .bind(input.job_id)
        .bind(input.lease_owner)
        .bind(input.claim_generation)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((authorized, cap_nanos, spent_nanos, probe_payer, denomination, automatic)) =
            job_row
        else {
            return Err(StoreError::Conflict);
        };

        // Check existing durable probe ledger entry for `(job_id, model_alias)` first.
        type ExistingProbeRow = (
            String,
            Option<i32>,
            Option<String>,
            Option<Value>,
            i64,
            Option<i64>,
            i64,
            Option<String>,
        );
        let existing: Option<ExistingProbeRow> = sqlx::query_as(
            "SELECT probe_state, http_status, response_model, usage_json,
                    reserved_cost_nanos, actual_cost_nanos, cost_nanos, rate_snapshot->>'reviewed_model_revision'
             FROM vendor_onboarding_job_probes
             WHERE job_id = $1 AND model_alias = $2",
        )
        .bind(input.job_id)
        .bind(input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((
            state,
            http_status,
            response_model,
            usage_json,
            reserved_cost_nanos,
            actual_cost_nanos,
            cost_nanos,
            original_revision,
        )) = existing
        {
            crate::commit_tx(tx).await?;
            // Reclaiming a lease must never relabel old evidence with a
            // mapping read by the new worker. Preserve the original expense.
            if state == "confirmed_verified"
                && let Some((_, revision)) = model
                && original_revision.and_then(|s| s.parse::<i64>().ok()) != Some(revision)
            {
                return Ok(ProbeDispatchDecision::TargetChanged);
            }
            return Ok(match state.as_str() {
                "confirmed_verified" => ProbeDispatchDecision::ReuseVerified {
                    response_model,
                    usage_json,
                    http_status,
                    cost_nanos: actual_cost_nanos.unwrap_or(cost_nanos),
                },
                "confirmed_unverified" => ProbeDispatchDecision::AlreadyUnverified {
                    response_model,
                    usage_json,
                    http_status,
                    cost_nanos: actual_cost_nanos.unwrap_or(cost_nanos),
                },
                "dispatched_uncertain" => ProbeDispatchDecision::UncertainDoNotRetry {
                    reserved_cost_nanos,
                },
                "confirmed_not_executed" => ProbeDispatchDecision::AlreadyFailed { http_status },
                _ => ProbeDispatchDecision::BudgetExhausted,
            });
        }

        // Replay a recorded outcome before this check. For new work, hold
        // shared locks through the reservation and release them before HTTP.
        let mut snapshot = input.rate_snapshot.clone();
        if let Some((alias, revision)) = model {
            if !lock_probe_mapping(
                &mut tx,
                input.job_id,
                input.vendor_id,
                input.vendor_revision,
                alias,
                revision,
                input.upstream_model,
            )
            .await?
            {
                crate::commit_tx(tx).await?;
                return Ok(ProbeDispatchDecision::TargetChanged);
            }
            snapshot
                .as_object_mut()
                .ok_or(StoreError::InvalidPrice)?
                .insert("reviewed_model_revision".to_owned(), json!(revision));
        }

        // A template or price overrun invalidates the remaining paid dispatch
        // assumptions for this authorization. The lease row is locked, and
        // already recorded attempts above remain replayable without new spend.
        if !authorized
            || (input.reserved_bound_nanos > 0 && denomination != input.currency)
            || input.reserved_bound_nanos > cap_nanos - spent_nanos
            || (input.reserved_bound_nanos > 0
                && spent_nanos > 0
                && sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM vendor_onboarding_job_probes
                 WHERE job_id=$1 AND actual_cost_nanos > reserved_cost_nanos)",
                )
                .bind(input.job_id)
                .fetch_one(&mut *tx)
                .await?)
        {
            crate::commit_tx(tx).await?;
            return Ok(ProbeDispatchDecision::BudgetExhausted);
        }

        if automatic && input.reserved_bound_nanos > 0 {
            crate::rate_recovery::reserve_rate_recovery(&mut tx, &input).await?;
        }
        // Correlate the dispatch with a provider receipt using an opaque random
        // reference. It contains no customer, credential or model identity.
        let expense_id = Uuid::new_v4();
        snapshot
            .as_object_mut()
            .ok_or(StoreError::InvalidPrice)?
            .insert("client_request_id".to_owned(), json!(expense_id));
        // Persist `dispatched_uncertain` + platform probe expense reserve BEFORE any external HTTP call!
        sqlx::query(
            "INSERT INTO vendor_onboarding_job_probes (
                job_id, vendor_id, vendor_revision, model_alias, upstream_model,
                probe_state, claim_generation, currency, reserved_cost_nanos,
                actual_cost_nanos, cost_nanos, rate_snapshot
            ) VALUES ($1, $2, $3, $4, $5, 'dispatched_uncertain', $6, $7, $8, NULL, $8, $9)",
        )
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(input.vendor_revision)
        .bind(input.model_alias)
        .bind(input.upstream_model)
        .bind(input.claim_generation)
        .bind(input.currency)
        .bind(input.reserved_bound_nanos)
        .bind(&snapshot)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO platform_probe_expenses (
                id, job_id, vendor_id, provider_id, vendor_revision, model_alias,
                upstream_model, payer, currency, reserved_bound_nanos,
                actual_cost_nanos, rate_snapshot, settlement_status
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NULL, $11, 'reconciliation_required')",
        )
        .bind(expense_id)
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(input.provider_id)
        .bind(input.vendor_revision)
        .bind(input.model_alias)
        .bind(input.upstream_model)
        .bind(&probe_payer)
        .bind(input.currency)
        .bind(input.reserved_bound_nanos)
        .bind(&snapshot)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET probe_spent_nanos = probe_spent_nanos + $2,
                 updated_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(input.job_id)
        .bind(input.reserved_bound_nanos)
        .execute(&mut *tx)
        .await?;

        crate::commit_tx(tx).await?;
        Ok(ProbeDispatchDecision::DispatchNow { expense_id })
    }

    /// Record the finalized outcome of a previously reserved probe under the
    /// active `(lease_owner, claim_generation, lease_expires_at > now)` fence,
    /// settling actual post-usage platform cost (or releasing on confirmed
    /// non-execution, or leaving `reconciliation_required` with `actual_cost_nanos = NULL`
    /// on uncertain execution).
    pub async fn finalize_job_probe_result(
        &self,
        input: FinalizeJobProbeInput<'_>,
    ) -> Result<(), StoreError> {
        if !matches!(
            input.new_state,
            "confirmed_verified"
                | "confirmed_unverified"
                | "confirmed_not_executed"
                | "dispatched_uncertain"
        ) || input.actual_cost_nanos.is_some_and(|c| c < 0)
        {
            return Err(StoreError::InvalidObservation);
        }
        // Executed 2xx outcomes MUST supply actual post-usage cost (never None!).
        if matches!(
            input.new_state,
            "confirmed_verified" | "confirmed_unverified"
        ) && input.actual_cost_nanos.is_none()
        {
            return Err(StoreError::InvalidObservation);
        }
        let mut tx = self.begin_bounded_recording().await?;
        assert_active_job_lease(
            &mut tx,
            input.job_id,
            input.lease_owner,
            input.claim_generation,
        )
        .await?;

        let prev_cost: Option<i64> = sqlx::query_scalar(
            "SELECT reserved_cost_nanos FROM vendor_onboarding_job_probes
             WHERE job_id = $1 AND model_alias = $2 AND probe_state = 'dispatched_uncertain'
             FOR UPDATE",
        )
        .bind(input.job_id)
        .bind(input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(reserved_cost) = prev_cost else {
            return Err(StoreError::Conflict);
        };

        let (final_budget_cost, settled_actual, expense_status) = match input.new_state {
            "confirmed_not_executed" => (0_i64, Some(0_i64), "released_not_executed"),
            "confirmed_verified" | "confirmed_unverified" => {
                let actual = input.actual_cost_nanos.unwrap_or(0);
                (actual, Some(actual), "settled")
            }
            _ => {
                // Execution uncertain: keep conservative reserved bound against cap,
                // keep actual_cost_nanos = NULL (unknown, pending reconciliation!).
                (reserved_cost, None, "reconciliation_required")
            }
        };

        let recorded_state =
            if input.new_state == "confirmed_verified" && final_budget_cost > reserved_cost {
                "confirmed_unverified"
            } else {
                input.new_state
            };
        sqlx::query(
            "UPDATE vendor_onboarding_job_probes
             SET probe_state = $3,
                 http_status = $4,
                 response_model = $5,
                 usage_json = $6,
                 actual_cost_nanos = $7,
                 cost_nanos = $8,
                 updated_at = clock_timestamp()
             WHERE job_id = $1 AND model_alias = $2",
        )
        .bind(input.job_id)
        .bind(input.model_alias)
        .bind(recorded_state)
        .bind(input.http_status)
        .bind(input.response_model)
        .bind(input.usage_json)
        .bind(settled_actual)
        .bind(final_budget_cost)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE platform_probe_expenses
             SET actual_cost_nanos = $3,
                 prompt_tokens = $4,
                 cached_input_tokens = $5,
                 completion_tokens = $6,
                 reasoning_tokens = $7,
                 usage_snapshot = $8,
                 settlement_status = $9,
                 settled_at = CASE WHEN $9 = 'reconciliation_required' THEN NULL ELSE clock_timestamp() END
             WHERE job_id = $1 AND model_alias = $2",
        )
        .bind(input.job_id)
        .bind(input.model_alias)
        .bind(settled_actual)
        .bind(input.prompt_tokens)
        .bind(input.cached_input_tokens)
        .bind(input.completion_tokens)
        .bind(input.reasoning_tokens)
        .bind(input.usage_json)
        .bind(expense_status)
        .execute(&mut *tx)
        .await?;

        adjust_probe_budget(&mut tx, input.job_id, reserved_cost, final_budget_cost).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Strictly lease-fenced job progress update. An expired or superseded worker
    /// (wrong `lease_owner`, stale `claim_generation`, or `lease_expires_at <= now`)
    /// is unconditionally rejected with `StoreError::Conflict` and writes zero rows!
    #[allow(clippy::too_many_arguments)]
    pub async fn update_vendor_onboarding_job(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        status: &str,
        phase: &str,
        discovered_count: i32,
        priced_count: i32,
        verified_count: i32,
        ready_count: i32,
        missing_pricing_count: i32,
        error_code: Option<&str>,
        error_category: Option<&str>,
        error_message: Option<&str>,
        coverage_diff: Option<&Value>,
        next_retry_after_seconds: Option<i64>,
    ) -> Result<VendorOnboardingJob, StoreError> {
        let terminal = matches!(status, "succeeded" | "failed" | "cancelled");
        let query = format!(
            "UPDATE vendor_onboarding_jobs
             SET status = $4,
                 phase = $5,
                 discovered_count = $6,
                 priced_count = $7,
                 verified_count = $8,
                 ready_count = $9,
                 missing_pricing_count = $10,
                 error_code = $11,
                 error_category = $12,
                 error_message = $13,
                 coverage_diff = COALESCE($14, coverage_diff),
                 next_retry_at = CASE WHEN $15::double precision IS NOT NULL THEN clock_timestamp() + make_interval(secs => $15::double precision) ELSE NULL END,
                 candidate_ciphertext = CASE WHEN $16 THEN NULL ELSE candidate_ciphertext END,
                 completed_at = CASE WHEN $16 THEN clock_timestamp() ELSE completed_at END,
                 lease_expires_at = CASE WHEN $16 OR $4 IN ('waiting_confirmation', 'waiting_pricing', 'waiting_verification') THEN NULL ELSE lease_expires_at END,
                 updated_at = clock_timestamp()
             WHERE id = $1
               AND lease_owner = $2
               AND claim_generation = $3
               AND lease_expires_at > clock_timestamp()
               AND status = 'running'
             RETURNING {JOB_COLS}"
        );
        let row = sqlx::query_as::<_, VendorOnboardingJob>(&query)
            .bind(job_id)
            .bind(lease_owner)
            .bind(claim_generation)
            .bind(status)
            .bind(phase)
            .bind(discovered_count)
            .bind(priced_count)
            .bind(verified_count)
            .bind(ready_count)
            .bind(missing_pricing_count)
            .bind(error_code)
            .bind(error_category)
            .bind(error_message)
            .bind(coverage_diff)
            .bind(next_retry_after_seconds.map(|s| s.max(1) as f64))
            .bind(terminal)
            .fetch_optional(&self.pool)
            .await?;
        let updated = row.ok_or(StoreError::Conflict)?;
        if matches!(status, "succeeded" | "waiting_pricing")
            && matches!(
                updated.job_kind.as_str(),
                "connect" | "reverify" | "refresh_pricing"
            )
        {
            let _ = sqlx::query(
                "UPDATE vendor_onboarding_jobs
                 SET status = 'cancelled',
                     next_retry_at = NULL,
                     completed_at = clock_timestamp(),
                     updated_at = clock_timestamp()
                 WHERE vendor_id = $1
                   AND id <> $2
                   AND job_kind IN ('connect', 'reverify', 'refresh_pricing')
                   AND status IN ('waiting_pricing', 'waiting_verification')",
            )
            .bind(updated.vendor_id)
            .bind(updated.id)
            .execute(&self.pool)
            .await;
        }
        Ok(updated)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_vendor_verification_summary_fenced(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        vendor_id: Uuid,
        vendor_revision: i64,
        status: &str,
        summary: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        assert_active_job_lease(&mut tx, job_id, lease_owner, claim_generation).await?;
        sqlx::query(
            "UPDATE vendor_credential_metadata
             SET last_verified_at = clock_timestamp(),
                 last_verified_revision = $2,
                 last_verification_status = $3,
                 last_verification_summary = $4,
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1
               AND active_vendor_revision = $2",
        )
        .bind(vendor_id)
        .bind(vendor_revision)
        .bind(status)
        .bind(summary)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Lease-fenced write to `vendor_model_readiness` so expired/superseded workers
    /// cannot overwrite model discovery/pricing/probe evidence. Returns false
    /// if a saved mapping changed before a verified result could be published.
    pub async fn upsert_vendor_model_readiness_fenced(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        input: UpsertModelReadinessInput<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        // Serialize readiness writes with cancellation and revision reuse.
        let rotation: bool = sqlx::query_scalar(
            "SELECT job_kind='rotate_candidate' FROM vendor_onboarding_jobs
             WHERE id=$1 AND vendor_id=$2 FOR SHARE",
        )
        .bind(job_id)
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        assert_active_job_lease(&mut tx, job_id, lease_owner, claim_generation).await?;
        // This table also supplies public callable evidence independently of
        // model health. Never give an old result a fresh verification timestamp.
        if input.probe_status == "verified" && !rotation {
            let Some(revision) = input.expected_model_revision else {
                return Err(StoreError::Conflict);
            };
            if !lock_probe_mapping(
                &mut tx,
                job_id,
                input.vendor_id,
                input.vendor_revision,
                input.model_alias,
                revision,
                input.upstream_model,
            )
            .await?
            {
                crate::commit_tx(tx).await?;
                return Ok(false);
            }
        }
        // Reading prices or exhausting a batch budget is not a failed probe.
        // Keep the last execution evidence only for an identical commercial
        // schedule on the same credential revision and upstream model.
        if input.probe_status == "skipped_no_budget" {
            let refreshed = sqlx::query(
                "UPDATE vendor_model_readiness r
                    SET next_check_at=CASE WHEN $7::double precision IS NOT NULL
                            THEN clock_timestamp()+make_interval(secs=>$7::double precision) END,
                        updated_at=clock_timestamp()
                  WHERE vendor_id=$1 AND model_alias=$2 AND vendor_revision=$3 AND upstream_model=$4
                    AND probe_status='verified' AND discovery_status='discovered'
                    AND pricing_status IN ('verified_official','verified_contract','verified_free')
                    AND $5 IN ('verified_official','verified_contract','verified_free')
                    AND NOT EXISTS (
                        SELECT 1 FROM unnest(ARRAY['currency','prompt_rate_per_1m_nanos',
                            'completion_rate_per_1m_nanos','cached_prompt_rate_per_1m_nanos',
                            'cache_write_prompt_rate_per_1m_nanos','reasoning_completion_rate_per_1m_nanos',
                            'purchase_request_fee_nanos','context_tiers','effective_until_epoch','agreement_id','agreement_revision',
                            'settlement_quote','missing_meters']) AS f(k)
                        WHERE NULLIF(r.pricing_details->k,'null'::jsonb)
                           IS DISTINCT FROM NULLIF(($6::jsonb)->k,'null'::jsonb)
                    )",
            )
            .bind(input.vendor_id).bind(input.model_alias).bind(input.vendor_revision)
            .bind(input.upstream_model).bind(input.pricing_status).bind(input.pricing_details)
            .bind(input.next_check_after_seconds.map(|s| s.max(1) as f64))
            .execute(&mut *tx).await?;
            if refreshed.rows_affected() == 1 {
                crate::commit_tx(tx).await?;
                return Ok(true);
            }
        }
        sqlx::query(
            "INSERT INTO vendor_model_readiness (
                vendor_id, model_alias, upstream_model, vendor_revision,
                discovery_status, pricing_status, pricing_source_url,
                pricing_source_digest, pricing_observed_at, pricing_basis,
                pricing_details, probe_status, probe_response_model,
                probe_usage, probe_http_status, probe_verified_at,
                probe_cost_nanos, callable_ready, next_check_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8,
                CASE WHEN $7 IS NOT NULL THEN clock_timestamp() ELSE NULL END,
                $9, $10, $11, $12, $13, $14,
                CASE WHEN $11 = 'verified' THEN clock_timestamp() ELSE NULL END,
                $15, $16,
                CASE WHEN $17::double precision IS NOT NULL THEN clock_timestamp() + make_interval(secs => $17::double precision) ELSE NULL END,
                clock_timestamp()
            )
            ON CONFLICT (vendor_id, model_alias, vendor_revision) DO UPDATE SET
                upstream_model = EXCLUDED.upstream_model,
                discovery_status = EXCLUDED.discovery_status,
                pricing_status = EXCLUDED.pricing_status,
                pricing_source_url = COALESCE(EXCLUDED.pricing_source_url, vendor_model_readiness.pricing_source_url),
                pricing_source_digest = COALESCE(EXCLUDED.pricing_source_digest, vendor_model_readiness.pricing_source_digest),
                pricing_observed_at = COALESCE(EXCLUDED.pricing_observed_at, vendor_model_readiness.pricing_observed_at),
                pricing_basis = COALESCE(EXCLUDED.pricing_basis, vendor_model_readiness.pricing_basis),
                pricing_details = EXCLUDED.pricing_details,
                probe_status = EXCLUDED.probe_status,
                probe_response_model = EXCLUDED.probe_response_model,
                probe_usage = EXCLUDED.probe_usage,
                probe_http_status = EXCLUDED.probe_http_status,
                probe_verified_at = EXCLUDED.probe_verified_at,
                probe_cost_nanos = EXCLUDED.probe_cost_nanos,
                callable_ready = EXCLUDED.callable_ready,
                next_check_at = EXCLUDED.next_check_at,
                updated_at = clock_timestamp()",
        )
        .bind(input.vendor_id)
        .bind(input.model_alias)
        .bind(input.upstream_model)
        .bind(input.vendor_revision)
        .bind(input.discovery_status)
        .bind(input.pricing_status)
        .bind(input.pricing_source_url)
        .bind(input.pricing_source_digest)
        .bind(input.pricing_basis)
        .bind(input.pricing_details)
        .bind(input.probe_status)
        .bind(input.probe_response_model)
        .bind(input.probe_usage)
        .bind(input.probe_http_status)
        .bind(input.probe_cost_nanos)
        .bind(input.callable_ready)
        .bind(input.next_check_after_seconds.map(|s| s.max(1) as f64))
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_official_pricing_snapshot(
        &self,
        provider_type: &str,
        source_url: &str,
        source_digest: &str,
        normalization_version: i32,
        currency: Option<&str>,
        status: &str,
        payload_json: &Value,
    ) -> Result<Uuid, StoreError> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO official_pricing_snapshots (
                id, provider_type, source_url, source_digest, normalization_version,
                currency, status, payload_json
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (provider_type, source_url, source_digest, normalization_version)
            DO UPDATE SET last_verified_at = clock_timestamp()
            RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(provider_type)
        .bind(source_url)
        .bind(source_digest)
        .bind(normalization_version)
        .bind(currency)
        .bind(status)
        .bind(payload_json)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Atomically swap a verified rotation candidate into `vendors.credential_ciphertext`
    /// with FULL IN-TRANSACTION VERIFICATION:
    /// 1. Enforces active `(lease_owner, claim_generation, lease_expires_at > now)` fence for
    ///    worker swaps, OR active platform-admin authorization + exact `approved_lost_models`
    ///    re-verification for explicit reduction confirmations.
    /// 2. Verifies LIVE candidate evidence directly from `vendor_model_readiness` and
    ///    `vendor_onboarding_job_probes` (rejects unverified candidates and uncertain probes).
    /// 3. Computes LIVE active model coverage directly from `vendor_models` and `provider_offers`
    ///    inside the locked transaction (never trusting stale caller arrays!).
    /// 4. Verifies procurement account scope (`account_scope_key` vs `candidate_account_scope_key`)
    ///    before re-authorizing any non-official/private-agreement commercial offer—never letting
    ///    a cross-account or unproven key inherit an old account's private rates!
    pub async fn complete_candidate_key_rotation_swap(
        &self,
        job_id: Uuid,
        vendor_id: Uuid,
        re_sealed_vendor_ciphertext: &[u8],
        authorization: SwapAuthorization<'_>,
    ) -> Result<(VendorView, VendorOnboardingJob, usize), StoreError> {
        let mut tx = self.begin_route_write().await?;

        type JobLockRow = (
            String,
            i64,
            Option<i64>,
            Option<String>,
            Option<Vec<u8>>,
            Option<Vec<u8>>,
            Option<String>,
            Option<Uuid>,
            Option<String>,
            bool,
            i64,
            bool,
        );
        let job_lock: Option<JobLockRow> = sqlx::query_as(
            "SELECT status, expected_vendor_revision, candidate_revision,
                    candidate_last4, candidate_ciphertext, candidate_hmac_sha256,
                    candidate_account_scope_key, provider_id, lease_owner,
                    COALESCE(lease_expires_at > clock_timestamp(), FALSE),
                    claim_generation, probe_budget_authorized
             FROM vendor_onboarding_jobs
             WHERE id = $1 AND vendor_id = $2 AND job_kind = 'rotate_candidate'
             FOR UPDATE",
        )
        .bind(job_id)
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((
            job_status,
            expected_rev,
            Some(candidate_rev),
            candidate_last4,
            Some(_candidate_ct),
            Some(candidate_hmac),
            candidate_account_scope_key,
            provider_id,
            db_lease_owner,
            lease_valid,
            db_claim_gen,
            probe_budget_authorized,
        )) = job_lock
        else {
            return Err(StoreError::Conflict);
        };

        // 1. Strict fence & actor verification inside the locked transaction.
        let (actor, is_confirmed_reduction, approved_lost_set, allow_unproven_deactivation) =
            match authorization {
                SwapAuthorization::WorkerLease {
                    lease_owner,
                    claim_generation,
                } => {
                    if job_status != "running"
                        || db_lease_owner.as_deref() != Some(lease_owner)
                        || db_claim_gen != claim_generation
                        || !lease_valid
                    {
                        return Err(StoreError::Conflict);
                    }
                    (
                        OperatorAuditActor::Installation,
                        false,
                        BTreeSet::new(),
                        false,
                    )
                }
                SwapAuthorization::ConfirmedReduction {
                    actor,
                    approved_lost_models,
                    allow_unproven_account_deactivation,
                } => {
                    if job_status != "waiting_confirmation" {
                        return Err(StoreError::Conflict);
                    }
                    if let OperatorAuditActor::Operator(op_id) = actor {
                        sqlx::query(
                            "SELECT id FROM admin_operators
                             WHERE id = $1 AND platform_admin AND revoked_at IS NULL
                             FOR SHARE",
                        )
                        .bind(op_id)
                        .fetch_optional(&mut *tx)
                        .await?
                        .ok_or(StoreError::Unauthorized)?;
                    }
                    (
                        actor,
                        true,
                        approved_lost_models.iter().cloned().collect(),
                        allow_unproven_account_deactivation,
                    )
                }
            };

        // 2. Lock vendor and metadata; verify live revision matches expected_vendor_revision.
        let current_rev: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id = $1 FOR UPDATE")
                .bind(vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        if current_rev != Some(expected_rev) || candidate_rev != expected_rev + 1 {
            return Err(StoreError::Conflict);
        }
        let current_account_scope_key: Option<String> = sqlx::query_scalar(
            "SELECT account_scope_key FROM vendor_credential_metadata WHERE vendor_id = $1 FOR UPDATE",
        )
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();

        // 3. Read LIVE candidate evidence directly from DB tables inside the transaction.
        // Discovery alone NEVER counts as candidate verification or swap authorization:
        // EVERY candidate model MUST have BOTH `probe_status = 'verified'` in
        // `vendor_model_readiness` AND `confirmed_verified` in `vendor_onboarding_job_probes`.
        if !probe_budget_authorized {
            return Err(StoreError::Conflict);
        }
        let readiness_rows: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT model_alias, discovery_status, pricing_status, probe_status
             FROM vendor_model_readiness
             WHERE vendor_id = $1 AND vendor_revision = $2",
        )
        .bind(vendor_id)
        .bind(candidate_rev)
        .fetch_all(&mut *tx)
        .await?;
        let probe_rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT model_alias, probe_state
             FROM vendor_onboarding_job_probes
             WHERE job_id = $1 AND vendor_id = $2 AND vendor_revision = $3",
        )
        .bind(job_id)
        .bind(vendor_id)
        .bind(candidate_rev)
        .fetch_all(&mut *tx)
        .await?;

        let probe_map: BTreeMap<String, String> = probe_rows.into_iter().collect();
        let mut discovered_pricing: BTreeMap<String, String> = BTreeMap::new();
        let mut verified_candidate_models: BTreeSet<String> = BTreeSet::new();

        for (alias, disc_status, pricing_status, probe_status) in readiness_rows {
            if disc_status != "discovered" {
                continue;
            }
            discovered_pricing.insert(alias.clone(), pricing_status);
            if probe_status == "verified"
                && probe_map.get(&alias).map(String::as_str) == Some("confirmed_verified")
            {
                verified_candidate_models.insert(alias);
            }
        }
        // Any model with an uncertain paid probe blocks automated swap!
        if probe_map.values().any(|s| s == "dispatched_uncertain") {
            return Err(StoreError::Conflict);
        }
        // Must have at least one live-verified model on candidate before swapping!
        if verified_candidate_models.is_empty() {
            return Err(StoreError::Conflict);
        }

        // 4. Compute LIVE active models & active commercial offers INSIDE the transaction.
        let live_active_models: Vec<String> = sqlx::query_scalar(
            "SELECT alias FROM vendor_models WHERE niu_vendor_serves_model($1,alias) AND enabled ORDER BY alias ASC FOR UPDATE",
        )
        .bind(vendor_id)
        .fetch_all(&mut *tx)
        .await?;
        let live_active_set: BTreeSet<String> = live_active_models.iter().cloned().collect();

        let live_retained: Vec<String> = live_active_set
            .iter()
            .filter(|a| verified_candidate_models.contains(*a))
            .cloned()
            .collect();
        let live_lost: BTreeSet<String> = live_active_set
            .iter()
            .filter(|a| !verified_candidate_models.contains(*a))
            .cloned()
            .collect();

        // Enforce strict coverage authorization in-transaction:
        if !is_confirmed_reduction {
            if !live_lost.is_empty() {
                return Err(StoreError::Conflict);
            }
        } else if live_lost != approved_lost_set {
            // Active model set changed since confirmation preview — refuse stale approval!
            return Err(StoreError::Conflict);
        }

        // 5. Query LIVE active commercial offers and verify procurement account scope!
        let live_active_offers: Vec<(Uuid, Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT o.id, o.provider_id, o.current_revision, o.model_alias
             FROM provider_offers o
             JOIN vendor_models m ON m.alias = o.model_alias AND m.vendor_id = o.vendor_id
             JOIN provider_businesses p ON p.id = o.provider_id
             WHERE o.vendor_id = $1
               AND o.active
               AND o.current_revision IS NOT NULL
               AND m.enabled
               AND p.deleted_at IS NULL
               AND niu_offer_qualification_current(o.provider_id, o.id, o.current_revision)
             FOR UPDATE OF o",
        )
        .bind(vendor_id)
        .fetch_all(&mut *tx)
        .await?;

        let same_proven_account = match (
            current_account_scope_key.as_deref(),
            candidate_account_scope_key.as_deref(),
        ) {
            (Some(cur), Some(cand)) => {
                // Only `acct:...` (proven upstream account identifier) proves cross-key account identity.
                cur.starts_with("acct:") && cur == cand
            }
            _ => false,
        };

        let mut offers_to_reauthorize: Vec<(Uuid, Uuid, Uuid)> = Vec::new();
        let mut unproven_account_offers: Vec<String> = Vec::new();
        for (offer_id, pid, rate_revision, model_alias) in live_active_offers {
            if !verified_candidate_models.contains(&model_alias) {
                continue;
            }
            let is_official_verified = discovered_pricing.get(&model_alias).map(String::as_str)
                == Some("verified_official");
            if is_official_verified || same_proven_account {
                offers_to_reauthorize.push((offer_id, pid, rate_revision));
            } else {
                // Private/account-scoped contract on a different or unproven procurement account!
                unproven_account_offers.push(model_alias);
            }
        }

        if !unproven_account_offers.is_empty()
            && (!is_confirmed_reduction || !allow_unproven_deactivation)
        {
            // Refuse blind cutover that would either inherit an old account's private
            // contract onto a new account OR silently drop active commercial offers!
            return Err(StoreError::Conflict);
        }

        if is_confirmed_reduction {
            let preview: Value =
                sqlx::query_scalar("SELECT coverage_diff FROM vendor_onboarding_jobs WHERE id=$1")
                    .bind(job_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let shown: BTreeSet<_> = preview["unproven_account_offers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if shown != unproven_account_offers.iter().map(String::as_str).collect() {
                return Err(StoreError::Conflict);
            }
        }

        // 6. Atomic credential swap + metadata update + trigger-safe offer re-authorization.
        let update_vendor_query = format!(
            "UPDATE vendors
             SET credential_ciphertext = $1,
                 revision = revision + 1,
                 updated_at = now()
             WHERE id = $2 AND revision = $3
             RETURNING {VENDOR_COLS}"
        );
        let vendor: VendorView = sqlx::query_as(&update_vendor_query)
            .bind(re_sealed_vendor_ciphertext)
            .bind(vendor_id)
            .bind(expected_rev)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;

        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
             VALUES($1, NULL, 'vendor_rotated', $2)",
        )
        .bind(vendor.id)
        .bind(vendor.revision)
        .execute(&mut *tx)
        .await?;

        let disambiguator = compute_same_last4_disambiguator(
            &mut tx,
            provider_id,
            vendor_id,
            candidate_last4.as_deref(),
        )
        .await?;
        let new_account_scope = candidate_account_scope_key
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("vendor:{}:rev:{}", vendor.id, vendor.revision));

        sqlx::query(
            "UPDATE vendor_credential_metadata
             SET key_last4 = $2,
                 same_last4_disambiguator = $3,
                 credential_hmac_sha256 = $4,
                 account_scope_key = $5,
                 last_rotated_at = clock_timestamp(),
                 last_verified_at = clock_timestamp(),
                 last_verified_revision = $6,
                 last_verification_status = 'verified',
                 active_vendor_revision = $6,
                 credential_secret_revision = $6,
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1",
        )
        .bind(vendor_id)
        .bind(candidate_last4.as_deref())
        .bind(disambiguator)
        .bind(candidate_hmac.as_slice())
        .bind(&new_account_scope)
        .bind(vendor.revision)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET status = 'cancelled',
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1
               AND id <> $2
               AND job_kind IN ('connect', 'reverify', 'refresh_pricing')
               AND status IN ('waiting_pricing', 'waiting_verification')",
        )
        .bind(vendor_id)
        .bind(job_id)
        .execute(&mut *tx)
        .await?;

        let has_model_health: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('vendor_model_health')::text")
                .fetch_one(&mut *tx)
                .await?;
        if has_model_health.is_some() {
            sqlx::query("DELETE FROM vendor_model_health WHERE vendor_id = $1")
                .bind(vendor_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1")
            .bind(vendor_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE vendor_cooldowns
             SET cooldown_until = NULL,
                 retry_after_until = NULL,
                 recovery_required = FALSE,
                 recovered_at = clock_timestamp(),
                 recovery_evidence_source = 'key_rotation',
                 recovery_evidence_job_id = $2,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = 'idle',
                 auto_recheck_blocked_reason = NULL,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1",
        )
        .bind(vendor_id)
        .bind(job_id)
        .execute(&mut *tx)
        .await?;

        // Trigger-safe atomic re-authorization of ONLY verified & account-eligible active offers.
        let (actor_kind, operator_id) = actor.kind_and_id();
        let mut reauthorized = 0usize;
        for (offer_id, pid, rate_revision) in offers_to_reauthorize {
            let authorization_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO provider_offer_authorizations(id, provider_id, offer_id, rate_revision, actor_kind, actor_operator_id)
                 VALUES($1, $2, $3, $4, $5, $6)",
            )
            .bind(authorization_id)
            .bind(pid)
            .bind(offer_id)
            .bind(rate_revision)
            .bind(actor_kind)
            .bind(operator_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO provider_audit_events(provider_id, actor_kind, actor_operator_id, action, resource_id)
                 VALUES($1, $2, $3, 'offer_authorized', $4)",
            )
            .bind(pid)
            .bind(actor_kind)
            .bind(operator_id)
            .bind(authorization_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE provider_offers
                 SET current_qualification_review = NULL, current_authorization = $3
                 WHERE provider_id = $1 AND id = $2",
            )
            .bind(pid)
            .bind(offer_id)
            .bind(authorization_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE provider_offers SET active = TRUE WHERE provider_id = $1 AND id = $2",
            )
            .bind(pid)
            .bind(offer_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO provider_audit_events(provider_id, actor_kind, actor_operator_id, action, resource_id)
                 VALUES($1, $2, $3, 'offer_resumed', $4)",
            )
            .bind(pid)
            .bind(actor_kind)
            .bind(operator_id)
            .bind(offer_id)
            .execute(&mut *tx)
            .await?;
            reauthorized += 1;
        }

        // Restore only routes with current evidence on the replacement credential.
        let ready_count=sqlx::query(
            "UPDATE vendor_model_readiness r SET callable_ready=TRUE
             WHERE r.vendor_id=$1 AND r.vendor_revision=$2 AND r.probe_status='verified'
               AND EXISTS (SELECT 1 FROM vendor_onboarding_job_probes p
                  WHERE p.job_id=$3 AND p.vendor_id=r.vendor_id AND p.model_alias=r.model_alias
                    AND p.vendor_revision=r.vendor_revision AND p.probe_state='confirmed_verified')
               AND EXISTS (SELECT FROM vendor_models m WHERE niu_vendor_serves_model(r.vendor_id,m.alias) AND m.alias=r.model_alias AND m.upstream_model=r.upstream_model AND m.enabled
                    AND niu_supplier_model_route_available(m.alias) AND niu_model_has_healthy_vendor(m.alias))")
             .bind(vendor_id).bind(vendor.revision).bind(job_id).execute(&mut *tx).await?.rows_affected();
        let live_diff = json!({
            "retained_models": live_retained,
            "lost_models": live_lost.into_iter().collect::<Vec<_>>(),
            "unproven_account_deactivated_offers": unproven_account_offers,
            "reauthorized_offers": reauthorized,
            "same_proven_account": same_proven_account,
        });

        let finish_job = format!(
            "UPDATE vendor_onboarding_jobs
             SET status = 'succeeded',
                 phase = 'done',
                 coverage_diff = $2, ready_count=$3,
                 candidate_ciphertext = NULL,
                 lease_expires_at = NULL,
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE id = $1
             RETURNING {JOB_COLS}"
        );
        let finished_job: VendorOnboardingJob = sqlx::query_as(&finish_job)
            .bind(job_id)
            .bind(&live_diff)
            .bind(ready_count as i32)
            .fetch_one(&mut *tx)
            .await?;

        self.commit_route_write(tx).await?;
        Ok((vendor, finished_job, reauthorized))
    }

    pub async fn cancel_candidate_key_rotation(
        &self,
        vendor_id: Uuid,
        job_id: Uuid,
    ) -> Result<Option<VendorOnboardingJob>, StoreError> {
        let query = format!(
            "UPDATE vendor_onboarding_jobs
             SET status = 'cancelled',
                 candidate_ciphertext = NULL,
                 lease_expires_at = NULL,
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE id = $1
               AND vendor_id = $2
               AND job_kind = 'rotate_candidate'
               AND status IN ('queued', 'running', 'waiting_pricing', 'waiting_confirmation')
             RETURNING {JOB_COLS}"
        );
        let row = sqlx::query_as::<_, VendorOnboardingJob>(&query)
            .bind(job_id)
            .bind(vendor_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    pub async fn get_vendor_onboarding_job(
        &self,
        vendor_id: Uuid,
        job_id: Uuid,
    ) -> Result<Option<(VendorOnboardingJob, Option<Vec<u8>>)>, StoreError> {
        let job_query = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs WHERE id = $1 AND vendor_id = $2"
        );
        let Some(job) = sqlx::query_as::<_, VendorOnboardingJob>(&job_query)
            .bind(job_id)
            .bind(vendor_id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        let ct: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT candidate_ciphertext FROM vendor_onboarding_jobs WHERE id = $1",
        )
        .bind(job_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(Some((job, ct)))
    }

    pub async fn get_vendor_onboarding_state(
        &self,
        vendor_id: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        let vendor_query = format!("SELECT {VENDOR_COLS} FROM vendors WHERE id = $1");
        let Some(vendor) = sqlx::query_as::<_, VendorView>(&vendor_query)
            .bind(vendor_id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        let id_query =
            format!("SELECT {IDENTITY_COLS} FROM vendor_credential_metadata WHERE vendor_id = $1");
        let identity: Option<VendorCredentialIdentity> = sqlx::query_as(&id_query)
            .bind(vendor_id)
            .fetch_optional(&self.pool)
            .await?;
        let jobs_query = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT 5"
        );
        let recent_jobs: Vec<VendorOnboardingJob> = sqlx::query_as(&jobs_query)
            .bind(vendor_id)
            .fetch_all(&self.pool)
            .await?;
        // Rotation review must survive unrelated health checks filling the history window.
        let active_rotation:Option<VendorOnboardingJob> = sqlx::query_as(&format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs WHERE vendor_id=$1
             AND job_kind='rotate_candidate' AND status IN ('queued','running','waiting_pricing','waiting_confirmation')
             ORDER BY created_at DESC,id DESC LIMIT 1"))
            .bind(vendor_id).fetch_optional(&self.pool).await?;
        let latest_job = recent_jobs
            .iter()
            .find(|j| {
                !matches!(
                    j.job_kind.as_str(),
                    "protocol_qualification" | "health_probe" | "auto_recovery"
                )
            })
            .or_else(|| recent_jobs.first())
            .cloned();
        let readiness_sql = format!(
            "{LIVE_VENDOR_MODEL_READINESS_CTE}
             SELECT vendor_id, model_alias, upstream_model, vendor_revision,
                    discovery_status, pricing_status, pricing_source_url,
                    pricing_source_digest,
                    CASE WHEN pricing_observed_at IS NOT NULL THEN to_char(pricing_observed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS pricing_observed_at,
                    pricing_basis, pricing_details, probe_status, probe_response_model,
                    probe_usage, probe_http_status,
                    CASE WHEN probe_verified_at IS NOT NULL THEN to_char(probe_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS probe_verified_at,
                    probe_cost_nanos, callable_ready, operator_disabled,
                    health_isolated, health_issue, route_served_by_sibling,
                    CASE WHEN next_check_at IS NOT NULL THEN to_char(next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS next_check_at,
                    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS updated_at
             FROM live_vendor_model_readiness
             WHERE vendor_id = $1 AND vendor_revision = $2
             ORDER BY model_alias ASC"
        );
        let readiness: Vec<VendorModelReadinessRecord> = sqlx::query_as(&readiness_sql)
            .bind(vendor_id)
            .bind(vendor.revision)
            .fetch_all(&self.pool)
            .await?;

        let probe_expenses: Vec<PlatformProbeExpenseRecord> = sqlx::query_as(
            "SELECT id, job_id, vendor_id, provider_id, vendor_revision, model_alias,
                    upstream_model, payer, currency, reserved_bound_nanos, actual_cost_nanos,
                    prompt_tokens, cached_input_tokens, completion_tokens, reasoning_tokens,
                    settlement_status,
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at,
                    CASE WHEN settled_at IS NOT NULL THEN to_char(settled_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END AS settled_at
             FROM platform_probe_expenses
             WHERE vendor_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT 50",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;

        let (active_offers_count, configured_offers_count, isolated_offers_count): (i64, i64, i64) =
            sqlx::query_as(
                "SELECT count(*) FILTER (
                            WHERE v.enabled
                              AND vm.enabled
                              AND o.active
                              AND niu_supplier_model_route_available(o.model_alias)
                              AND NOT niu_vendor_cooldown_isolated($1)
                              AND NOT niu_vendor_model_health_isolated($1, o.model_alias)
                        ),
                        count(*) FILTER (
                            WHERE v.enabled
                              AND vm.enabled
                              AND o.active
                              AND niu_supplier_model_route_available(o.model_alias)
                        ),
                        count(*) FILTER (
                            WHERE v.enabled
                              AND vm.enabled
                              AND o.active
                              AND niu_supplier_model_route_available(o.model_alias)
                              AND (
                                  niu_vendor_cooldown_isolated($1)
                                  OR niu_vendor_model_health_isolated($1, o.model_alias)
                              )
                        )
                 FROM provider_offers o
                 JOIN vendor_models vm
                   ON vm.vendor_id = o.vendor_id
                  AND vm.alias = o.model_alias
                 JOIN vendors v ON v.id = $1
                 WHERE niu_vendor_serves_model($1, o.model_alias)",
            )
            .bind(vendor_id)
            .fetch_one(&self.pool)
            .await?;

        Ok(Some(json!({
            "vendor": vendor,
            "identity": identity,
            "latest_job": latest_job,
            "active_rotation": active_rotation,
            "recent_jobs": recent_jobs,
            "models": readiness,
            "probe_expenses": probe_expenses,
            "active_offers_count": active_offers_count,
            "configured_offers_count": configured_offers_count,
            "isolated_offers_count": isolated_offers_count,
        })))
    }

    /// Atomically activate ONE verified onboarding model in a SINGLE serialized
    /// `begin_route_write()` transaction under the active `(lease_owner, claim_generation,
    /// lease_expires_at > now)` fence:
    /// 1. Re-verifies active worker lease, job actor permission (never escalating a revoked
    ///    operator to installation), live vendor revision, and active/unpaused vendor state.
    /// 2. Re-verifies durable `confirmed_verified` probe evidence for this vendor revision.
    /// 3. Refuses to override operator-paused keys, manually modified models, or existing
    ///    unpublished/inactive/private `provider_offers`.
    /// 4. Refuses to activate into a missing/mismatched `platform_currency` OR any existing
    ///    standard selling price / active-or-upcoming promotion that is below purchase cost
    ///    ("倒挂") on ANY dimension or context tier.
    /// 5. Only when ALL checks pass: enables `vendor_models`, authorizes/activates
    ///    `provider_offers` (or reuses active qualified offer), and publishes/reuses the
    ///    standard selling price atomically before republishing the routing registry!
    pub async fn activate_verified_onboarding_model_fenced(
        &self,
        input: ActivateOnboardingModelInput<'_>,
    ) -> Result<OnboardingActivationOutcome, StoreError> {
        if input.purchase_request_fee_nanos < 0
            || input.prompt_rate_nanos < 0
            || input.completion_rate_nanos < 0
            || input.cached_prompt_rate_nanos.is_some_and(|v| v < 0)
            || input.cache_write_prompt_rate_nanos.is_some_and(|v| v < 0)
            || input.reasoning_completion_rate_nanos.is_some_and(|v| v < 0)
            || input.currency.len() != 3
            || !input.currency.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut normalized_input_tiers = input.context_tiers.to_vec();
        crate::normalize_context_tiers(&mut normalized_input_tiers)?;
        let parsed_input_tiers: Vec<crate::ContextTierRates> = normalized_input_tiers
            .iter()
            .map(crate::ContextPriceTier::rates)
            .collect::<Result<_, _>>()?;

        let mut tx = self.begin_route_write().await?;

        // 1. Strictly verify active worker lease & lock job row to read authoritative policy + actor.
        type JobAuthRow = (
            Option<Uuid>,
            String,
            i64,
            bool,
            bool,
            i32,
            Value,
            String,
            Option<Uuid>,
            i64,
        );
        let job_row: Option<JobAuthRow> = sqlx::query_as(
            "SELECT provider_id, job_kind, expected_vendor_revision, auto_publish_standard_price,
                    retail_publication_consent, auto_publish_retail_margin_bps,
                    retail_publication_policy, actor_kind, actor_operator_id,
                    extract(epoch from clock_timestamp())::bigint
             FROM vendor_onboarding_jobs
             WHERE id = $1
               AND vendor_id = $2
               AND job_kind IN ('connect', 'reverify')
               AND lease_owner = $3
               AND claim_generation = $4
               AND lease_expires_at > clock_timestamp()
               AND status = 'running'
             FOR UPDATE",
        )
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(input.lease_owner)
        .bind(input.claim_generation)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((
            provider_id,
            job_kind,
            expected_vendor_revision,
            auto_publish_standard_price,
            retail_publication_consent,
            auto_publish_retail_margin_bps,
            retail_publication_policy,
            actor_kind,
            actor_operator_id,
            now_epoch,
        )) = job_row
        else {
            return Err(StoreError::Conflict);
        };

        // Check effective date window of pricing evidence (never prematurely activate future rates or expired rates!).
        if input
            .effective_from_epoch
            .is_some_and(|from| now_epoch < from)
            || input
                .effective_until_epoch
                .is_some_and(|until| now_epoch >= until)
        {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "pricing_not_currently_effective",
            });
        }

        // Re-verify the real actor who initiated the job (NEVER escalate a revoked/demoted operator!).
        let actor = match actor_kind.as_str() {
            "operator" => {
                let Some(op_id) = actor_operator_id else {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "actor_unauthorized",
                    });
                };
                let valid_admin: bool = sqlx::query_scalar(
                    "SELECT EXISTS(
                        SELECT 1 FROM admin_operators
                        WHERE id = $1 AND platform_admin AND revoked_at IS NULL
                        FOR SHARE
                    )",
                )
                .bind(op_id)
                .fetch_one(&mut *tx)
                .await?;
                if !valid_admin {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "actor_unauthorized",
                    });
                }
                OperatorAuditActor::Operator(op_id)
            }
            "installation" => OperatorAuditActor::Installation,
            _ => {
                return Ok(OnboardingActivationOutcome::Held {
                    reason: "actor_unauthorized",
                });
            }
        };

        // 2. Lock vendor & metadata: refuse if paused, retired, missing credential, or rotated concurrently!
        let vendor_state: Option<(bool, i64, bool, bool, bool)> = sqlx::query_as(
            "SELECT v.enabled, v.revision, (octet_length(v.credential_ciphertext) > 0),
                    (m.paused_at IS NOT NULL), (m.retired_at IS NOT NULL)
             FROM vendors v
             JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             WHERE v.id = $1
             FOR UPDATE OF v, m",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((vendor_enabled, live_rev, has_cred, is_paused, is_retired)) = vendor_state else {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "vendor_paused_or_retired",
            });
        };
        if !has_cred || is_retired {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "vendor_paused_or_retired",
            });
        }
        let will_resume_paused_vendor =
            input.resume_paused_vendor && job_kind == "reverify" && (!vendor_enabled || is_paused);
        if (!vendor_enabled || is_paused) && !will_resume_paused_vendor {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "vendor_paused_or_retired",
            });
        }
        if live_rev != expected_vendor_revision {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "vendor_revision_changed",
            });
        }

        // 3. Re-verify durable `confirmed_verified` probe evidence for this exact job & vendor revision!
        let probe_verified: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM vendor_onboarding_job_probes
                WHERE job_id = $1
                  AND vendor_id = $2
                  AND vendor_revision = $3
                  AND model_alias = $4
                  AND probe_state = 'confirmed_verified'
            )",
        )
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(expected_vendor_revision)
        .bind(input.model_alias)
        .fetch_one(&mut *tx)
        .await?;
        if !probe_verified {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "probe_not_verified",
            });
        }

        // 4. Lock `vendor_models` row and ensure operator didn't concurrently disable/modify it.
        let model_row: Option<(bool, i64)> = sqlx::query_as(
            "SELECT enabled, revision FROM vendor_models
             WHERE vendor_id = $1 AND alias = $2
             FOR UPDATE",
        )
        .bind(input.vendor_id)
        .bind(input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((model_currently_enabled, live_model_rev)) = model_row else {
            // A verified standby key can be paused independently from the
            // route owner. Rejoin the existing pool only after a fresh paid
            // probe on this job and key; never rewrite the owner's offer.
            if retail_publication_policy["resume"] == true
                && let Some(revision) = input.expected_model_revision
            {
                let shared: Option<Uuid> = sqlx::query_scalar(
                    "SELECT o.id FROM vendor_models vm
                       JOIN provider_offers o ON o.model_alias=vm.alias AND o.vendor_id=vm.vendor_id
                       JOIN provider_offer_revisions r ON r.id=o.current_revision
                       JOIN vendor_onboarding_job_probes p ON p.job_id=$1 AND p.vendor_id=$2
                         AND p.vendor_revision=$3 AND p.model_alias=vm.alias AND p.upstream_model=vm.upstream_model
                         AND p.probe_state='confirmed_verified'
                     WHERE vm.alias=$4 AND vm.revision=$5 AND vm.vendor_id<>$2
                       AND vm.enabled AND o.active AND o.provider_id=$6 AND r.currency=$7
                       AND niu_vendor_serves_model($2,vm.alias)
                       AND NOT EXISTS (SELECT FROM vendor_models owned WHERE owned.vendor_id=$2 AND owned.enabled)
                     FOR SHARE OF vm,o",
                ).bind(input.job_id).bind(input.vendor_id).bind(live_rev).bind(input.model_alias)
                 .bind(revision).bind(provider_id).bind(input.currency).fetch_optional(&mut *tx).await?;
                if let Some(offer_id) = shared {
                    if will_resume_paused_vendor {
                        sqlx::query("UPDATE vendors SET enabled=TRUE,updated_at=now() WHERE id=$1 AND revision=$2")
                            .bind(input.vendor_id).bind(live_rev).execute(&mut *tx).await?;
                        sqlx::query("UPDATE vendor_credential_metadata SET paused_at=NULL,active_vendor_revision=$2,
                              last_verified_at=clock_timestamp(),last_verified_revision=$2,
                              last_verification_status='verified',updated_at=clock_timestamp() WHERE vendor_id=$1")
                            .bind(input.vendor_id).bind(live_rev).execute(&mut *tx).await?;
                        sqlx::query(
                            "INSERT INTO vendor_audit_events(vendor_id,model_alias,action,revision)
                              VALUES($1,NULL,'vendor_resumed',$2)",
                        )
                        .bind(input.vendor_id)
                        .bind(live_rev)
                        .execute(&mut *tx)
                        .await?;
                    }
                    let available: bool =
                        sqlx::query_scalar("SELECT niu_supplier_model_route_available($1)")
                            .bind(input.model_alias)
                            .fetch_one(&mut *tx)
                            .await?;
                    if !available {
                        return Ok(OnboardingActivationOutcome::Held {
                            reason: "existing_unpublished_or_private_offer",
                        });
                    }
                    self.commit_route_write(tx).await?;
                    return Ok(OnboardingActivationOutcome::Activated {
                        model_revision: revision,
                        offer_id: Some(offer_id),
                        retail_status: "shared_route",
                    });
                }
            }
            return Ok(OnboardingActivationOutcome::Held {
                reason: "model_missing",
            });
        };
        if let Some(exp_mrev) = input.expected_model_revision
            && live_model_rev != exp_mrev
        {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "model_manually_modified",
            });
        }

        // A fenced activation can advance the model revision itself. Return
        // that exact revision without another lookup after commit.
        let mut activated_revision = live_model_rev;
        // 5. Personal/owner-funded vendor path: no commercial offer or retail price needed.
        let is_personal: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM personal_vendor_ownership WHERE vendor_id = $1)",
        )
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        if is_personal {
            if will_resume_paused_vendor {
                // Single-transaction resume: keep all other unverified routes disabled while
                // enabling the credential + this verified model atomically.
                sqlx::query(
                    "UPDATE vendor_models
                     SET enabled = FALSE, revision = revision + 1, updated_at = now()
                     WHERE vendor_id = $1 AND alias <> $2 AND enabled = TRUE",
                )
                .bind(input.vendor_id)
                .bind(input.model_alias)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE vendors SET enabled = TRUE, updated_at = now()
                     WHERE id = $1 AND revision = $2",
                )
                .bind(input.vendor_id)
                .bind(live_rev)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                     VALUES($1, NULL, 'vendor_resumed', $2)",
                )
                .bind(input.vendor_id)
                .bind(live_rev)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE vendor_credential_metadata
                     SET paused_at = NULL,
                         active_vendor_revision = $2,
                         last_verified_at = clock_timestamp(),
                         last_verified_revision = $2,
                         last_verification_status = 'verified',
                         updated_at = clock_timestamp()
                     WHERE vendor_id = $1",
                )
                .bind(input.vendor_id)
                .bind(live_rev)
                .execute(&mut *tx)
                .await?;
            }
            if !model_currently_enabled {
                activated_revision = sqlx::query_scalar(
                    "UPDATE vendor_models
                     SET enabled = TRUE, public_catalog = FALSE, revision = revision + 1, updated_at = now()
                     WHERE vendor_id = $1 AND alias = $2
                     RETURNING revision",
                )
                .bind(input.vendor_id)
                .bind(input.model_alias)
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                     VALUES($1, $2, 'vendor_model_updated', $3)",
                )
                .bind(input.vendor_id)
                .bind(input.model_alias)
                .bind(activated_revision)
                .execute(&mut *tx)
                .await?;
            }
            self.commit_route_write(tx).await?;
            return Ok(OnboardingActivationOutcome::Activated {
                model_revision: activated_revision,
                offer_id: None,
                retail_status: "personal_route",
            });
        }

        // 6. Commercial path: verify provider ownership + inspect existing `provider_offers` inside tx!
        let Some(pid) = provider_id else {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "provider_missing",
            });
        };
        let owned_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1
                FROM provider_businesses p
                JOIN vendor_supplier_ownership own ON own.provider_id = p.id
                WHERE p.id = $1 AND p.deleted_at IS NULL AND own.vendor_id = $2
                FOR SHARE OF p
            )",
        )
        .bind(pid)
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        if !owned_ok {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "provider_missing",
            });
        }

        type ExistingOfferRow = (
            Uuid,
            Uuid,
            Uuid,
            bool,
            Option<Uuid>,
            Option<String>,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            Option<Value>,
            Option<i64>,
        );
        let existing_offer: Option<ExistingOfferRow> = sqlx::query_as(
            "SELECT o.id, o.provider_id, o.vendor_id, o.active, o.current_revision,
                    r.currency, r.prompt_rate, r.completion_rate, r.cached_prompt_rate,
                    r.cache_write_prompt_rate, r.reasoning_completion_rate, r.context_tiers, r.purchase_request_fee_nanos
             FROM provider_offers o
             LEFT JOIN provider_offer_revisions r ON r.id = o.current_revision
             WHERE o.model_alias = $1
             FOR UPDATE OF o",
        )
        .bind(input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;

        let (reuse_existing_offer_id, effective_purchase): (
            Option<Uuid>,
            EffectivePurchaseSchedule,
        ) = match existing_offer {
            Some((
                oid,
                owner_pid,
                bound_vid,
                active,
                cur_rev,
                cur_currency,
                cur_prompt,
                cur_completion,
                cur_cached,
                cur_cache_write,
                cur_reasoning,
                cur_tiers_val,
                cur_fee,
            )) => {
                if owner_pid != pid || bound_vid != input.vendor_id {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "existing_other_provider_offer_conflict",
                    });
                }
                // NEVER overwrite or force-activate an unpublished/paused/pending private contract!
                let Some(rev_id) = cur_rev else {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "existing_unpublished_or_private_offer",
                    });
                };
                // A previously verified sibling can be temporarily disabled by the first
                // resume activation. Explicitly selected models can also be re-enabled.
                let reactivating = !model_currently_enabled
                    && (retail_publication_policy["resume"] == true
                        || retail_publication_policy["upstream_models"].is_array());
                let qualified_now: bool = if will_resume_paused_vendor || reactivating {
                    // When resuming a paused credential in this transaction, `v.enabled` is
                    // still FALSE until Step 8. Check the offer's unrevoked authorization /
                    // current review independently of `v.enabled`; Step 8 re-verifies full
                    // qualification after flipping `v.enabled = TRUE` in the same tx!
                    sqlx::query_scalar(
                            "SELECT niu_media_offer_binding_current($1, $2, $3)
                                AND EXISTS (
                                    SELECT 1 FROM provider_offers o
                                    WHERE o.provider_id = $1 AND o.id = $2 AND o.current_revision = $3
                                      AND (
                                        (o.current_authorization IS NOT NULL AND EXISTS (
                                            SELECT 1 FROM provider_offer_authorizations a
                                            WHERE a.id = o.current_authorization
                                              AND a.provider_id = o.provider_id
                                              AND a.offer_id = o.id
                                              AND a.rate_revision = $3
                                              AND NOT EXISTS (
                                                  SELECT 1 FROM provider_offer_authorization_revocations r
                                                  WHERE r.authorization_id = a.id
                                              )
                                        ))
                                        OR (o.current_qualification_review IS NOT NULL
                                            AND niu_supplier_qualification_current($1)
                                            AND EXISTS (
                                                SELECT 1 FROM provider_offer_qualification_reviews q
                                                WHERE q.id = o.current_qualification_review
                                                  AND q.provider_id = o.provider_id
                                                  AND q.offer_id = o.id
                                                  AND q.rate_revision = $3
                                                  AND q.revoked_at IS NULL
                                                  AND q.valid_until > clock_timestamp()
                                            ))
                                      )
                                )",
                        )
                        .bind(pid)
                        .bind(oid)
                        .bind(rev_id)
                        .fetch_one(&mut *tx)
                        .await?
                } else {
                    sqlx::query_scalar("SELECT niu_offer_qualification_current($1, $2, $3)")
                        .bind(pid)
                        .bind(oid)
                        .bind(rev_id)
                        .fetch_one(&mut *tx)
                        .await?
                };
                if !active || !qualified_now {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "existing_unpublished_or_private_offer",
                    });
                }
                // If a scheduled official price transition occurred (e.g. a future rate
                // change date passed) and live official rates differ from the existing
                // active offer revision, refuse to silently continue under stale rates.
                if input.pricing_status == "verified_official"
                    && (cur_fee != Some(input.purchase_request_fee_nanos)
                        || cur_prompt != Some(input.prompt_rate_nanos)
                        || cur_completion != Some(input.completion_rate_nanos)
                        || cur_cached != input.cached_prompt_rate_nanos
                        || cur_cache_write != input.cache_write_prompt_rate_nanos
                        || cur_reasoning != input.reasoning_completion_rate_nanos)
                {
                    return Ok(OnboardingActivationOutcome::Held {
                        reason: "official_rate_changed_requires_review",
                    });
                }
                let tiers_raw: Vec<crate::ContextPriceTier> = cur_tiers_val
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let tiers_parsed: Vec<crate::ContextTierRates> = tiers_raw
                    .iter()
                    .map(crate::ContextPriceTier::rates)
                    .collect::<Result<_, _>>()?;
                (
                    Some(oid),
                    EffectivePurchaseSchedule {
                        request_fee: cur_fee.ok_or(StoreError::Conflict)?,
                        currency: cur_currency.ok_or(StoreError::Conflict)?,
                        prompt: cur_prompt.ok_or(StoreError::Conflict)?,
                        completion: cur_completion.ok_or(StoreError::Conflict)?,
                        cached_prompt: cur_cached,
                        cache_write_prompt: cur_cache_write,
                        reasoning_completion: cur_reasoning,
                        tiers: tiers_parsed,
                    },
                )
            }
            None => (
                None,
                EffectivePurchaseSchedule {
                    request_fee: input.purchase_request_fee_nanos,
                    currency: input.currency.to_owned(),
                    prompt: input.prompt_rate_nanos,
                    completion: input.completion_rate_nanos,
                    cached_prompt: input.cached_prompt_rate_nanos,
                    cache_write_prompt: input.cache_write_prompt_rate_nanos,
                    reasoning_completion: input.reasoning_completion_rate_nanos,
                    tiers: parsed_input_tiers,
                },
            ),
        };

        // 7. Re-verify `platform_currency`, existing standard selling price, AND active/upcoming
        //    promotions against `effective_purchase` BEFORE enabling the route!
        //    When multiple independent Providers share one canonical calling alias, verify against
        //    the shared calling alias's retail price without overwriting the first Provider's price!
        let shared_calling_alias = input
            .canonical_calling_alias
            .filter(|a| !a.trim().is_empty() && *a != input.model_alias);
        let retail_alias = shared_calling_alias.unwrap_or(input.model_alias);
        let platform_currency: Option<String> =
            sqlx::query_scalar("SELECT currency FROM platform_currency WHERE singleton FOR SHARE")
                .fetch_optional(&mut *tx)
                .await?;
        let Some(pc) = platform_currency else {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "awaiting_platform_currency",
            });
        };
        if pc != effective_purchase.currency {
            return Ok(OnboardingActivationOutcome::Held {
                reason: "currency_mismatch",
            });
        }

        let existing_head: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT id, current_revision
             FROM platform_retail_price_heads
             WHERE model_alias = $1
               AND currency = $2
               AND rate_kind = 'text'
               AND dimensions = '{}'::jsonb
               AND meter = ''
             FOR UPDATE",
        )
        .bind(retail_alias)
        .bind(&pc)
        .fetch_optional(&mut *tx)
        .await?;

        let mut schedule_to_publish: Option<crate::RetailSchedule> = None;
        let retail_status: &'static str;

        if let Some((head_id, Some(cur_rev_id))) = existing_head {
            let std_val: Value = sqlx::query_scalar(
                "SELECT schedule FROM platform_retail_standard_revisions WHERE id = $1 AND head_id = $2",
            )
            .bind(cur_rev_id)
            .bind(head_id)
            .fetch_one(&mut *tx)
            .await?;
            let std_sched: crate::RetailSchedule =
                serde_json::from_value(std_val).map_err(|_| StoreError::InvalidPrice)?;
            let crate::RetailSchedule::Text(std_text) = std_sched else {
                return Ok(OnboardingActivationOutcome::Held {
                    reason: "below_cost_retail_conflict",
                });
            };
            let norm_std = std_text.normalized_rates()?;
            if text_retail_below_purchase_cost(&norm_std, &effective_purchase) {
                return Ok(OnboardingActivationOutcome::Held {
                    reason: "below_cost_retail_conflict",
                });
            }

            // Also verify EVERY active or upcoming unretired promotion on this head is NOT below cost!
            let promo_vals: Vec<Value> = sqlx::query_scalar(
                "SELECT p.schedule
                 FROM platform_retail_promotions p
                 LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
                 WHERE p.head_id = $1
                   AND LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)) > $2",
            )
            .bind(head_id)
            .bind(now_epoch)
            .fetch_all(&mut *tx)
            .await?;
            for pval in promo_vals {
                let psched: crate::RetailSchedule =
                    serde_json::from_value(pval).map_err(|_| StoreError::InvalidPrice)?;
                if let crate::RetailSchedule::Text(ptext) = psched {
                    let norm_promo = ptext.normalized_rates()?;
                    if text_retail_below_purchase_cost(&norm_promo, &effective_purchase) {
                        return Ok(OnboardingActivationOutcome::Held {
                            reason: "below_cost_retail_conflict",
                        });
                    }
                }
            }
            retail_status = "already_published_safe";
        } else {
            if !auto_publish_standard_price || !retail_publication_consent {
                return Ok(OnboardingActivationOutcome::Held {
                    reason: "manual_retail_pending",
                });
            }
            let rp =
                apply_margin_bps_ceil(effective_purchase.prompt, auto_publish_retail_margin_bps)?;
            let rc = apply_margin_bps_ceil(
                effective_purchase.completion,
                auto_publish_retail_margin_bps,
            )?;
            let rcached = effective_purchase
                .cached_prompt
                .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                .transpose()?;
            let mut retail_tiers = Vec::with_capacity(effective_purchase.tiers.len());
            for t in &effective_purchase.tiers {
                retail_tiers.push(crate::ContextPriceTier {
                    minimum_input_tokens: t.minimum_input_tokens.to_string(),
                    prompt_rate: apply_margin_bps_ceil(
                        t.ordinary.prompt,
                        auto_publish_retail_margin_bps,
                    )?
                    .to_string(),
                    completion_rate: apply_margin_bps_ceil(
                        t.ordinary.completion,
                        auto_publish_retail_margin_bps,
                    )?
                    .to_string(),
                    cached_prompt_rate: t
                        .cached_prompt
                        .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                        .transpose()?
                        .map(|v| v.to_string()),
                    cache_write_prompt_rate: t
                        .cache_write_prompt
                        .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                        .transpose()?
                        .map(|v| v.to_string()),
                    reasoning_completion_rate: t
                        .reasoning_completion
                        .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                        .transpose()?
                        .map(|v| v.to_string()),
                });
            }
            let mut text_sched = crate::TextRetailSchedule {
                prompt_rate: rp.to_string(),
                completion_rate: rc.to_string(),
                cached_prompt_rate: rcached.map(|v| v.to_string()),
                cache_write_prompt_rate: effective_purchase
                    .cache_write_prompt
                    .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                    .transpose()?
                    .map(|v| v.to_string()),
                reasoning_completion_rate: effective_purchase
                    .reasoning_completion
                    .map(|v| apply_margin_bps_ceil(v, auto_publish_retail_margin_bps))
                    .transpose()?
                    .map(|v| v.to_string()),
                minimum_charge_nanos: "0".to_owned(),
                request_fee_nanos: apply_margin_bps_ceil(
                    effective_purchase.request_fee,
                    auto_publish_retail_margin_bps,
                )?
                .to_string(),
                context_tiers: retail_tiers,
            };
            text_sched.canonicalize()?;
            schedule_to_publish = Some(crate::RetailSchedule::Text(text_sched));
            retail_status = "auto_published";
        }

        // 8. ALL PRECONDITIONS VERIFIED IN-TRANSACTION -> ATOMIC COMMIT!
        // 8.0. If resuming a paused credential with its first qualified model, disable all
        //      other unverified routes on this credential and flip `vendors.enabled = TRUE`
        //      inside this EXACT SAME transaction so there is zero window for false resume
        //      or premature route exposure!
        if will_resume_paused_vendor {
            sqlx::query(
                "UPDATE vendor_models
                 SET enabled = FALSE, revision = revision + 1, updated_at = now()
                 WHERE vendor_id = $1 AND alias <> $2 AND enabled = TRUE",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendors SET enabled = TRUE, updated_at = now()
                 WHERE id = $1 AND revision = $2",
            )
            .bind(input.vendor_id)
            .bind(live_rev)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                 VALUES($1, NULL, 'vendor_resumed', $2)",
            )
            .bind(input.vendor_id)
            .bind(live_rev)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendor_credential_metadata
                 SET paused_at = NULL,
                     active_vendor_revision = $2,
                     last_verified_at = clock_timestamp(),
                     last_verified_revision = $2,
                     last_verification_status = 'verified',
                     updated_at = clock_timestamp()
                 WHERE vendor_id = $1",
            )
            .bind(input.vendor_id)
            .bind(live_rev)
            .execute(&mut *tx)
            .await?;
        }

        // 8a. Enable `vendor_models` route (required before `niu_guard_provider_offer_activation`).
        if !model_currently_enabled {
            activated_revision = sqlx::query_scalar(
                "UPDATE vendor_models
                 SET enabled = TRUE, public_catalog = TRUE, revision = revision + 1, updated_at = now()
                 WHERE vendor_id = $1 AND alias = $2
                 RETURNING revision",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                 VALUES($1, $2, 'vendor_model_updated', $3)",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .bind(activated_revision)
            .execute(&mut *tx)
            .await?;
        }

        // 8b. Create, authorize, and activate `provider_offers` if not already active/qualified.
        let (actor_kind_str, actor_op_id) = actor.kind_and_id();
        let active_offer_id = if let Some(oid) = reuse_existing_offer_id {
            if will_resume_paused_vendor || !model_currently_enabled {
                // Re-verify full qualification now that `v.enabled = TRUE` & `m.enabled = TRUE` in this tx.
                let still_qualified: bool = sqlx::query_scalar(
                    "SELECT niu_offer_qualification_current(provider_id, id, current_revision)
                     FROM provider_offers WHERE id = $1",
                )
                .bind(oid)
                .fetch_one(&mut *tx)
                .await?;
                if !still_qualified {
                    return Err(StoreError::Conflict);
                }
            }
            oid
        } else {
            let offer_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO provider_offers(id, provider_id, model_alias, vendor_id, active)
                 VALUES($1, $2, $3, $4, FALSE)",
            )
            .bind(offer_id)
            .bind(pid)
            .bind(input.model_alias)
            .bind(input.vendor_id)
            .execute(&mut *tx)
            .await?;

            let rev_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO provider_offer_revisions(
                    id, offer_id, currency, prompt_rate, completion_rate,
                    cached_prompt_rate, reasoning_completion_rate, cache_write_prompt_rate, context_tiers, resolved_agreement_id,purchase_request_fee_nanos
                 ) VALUES($1, $2, $3, $4, $5, $6, $8, $9, $7, $10,$11)",
            )
            .bind(rev_id)
            .bind(offer_id)
            .bind(&effective_purchase.currency)
            .bind(effective_purchase.prompt)
            .bind(effective_purchase.completion)
            .bind(effective_purchase.cached_prompt)
            .bind(sqlx::types::Json(&normalized_input_tiers))
            .bind(effective_purchase.reasoning_completion)
            .bind(effective_purchase.cache_write_prompt)
            .bind(input.resolved_agreement_id)
            .bind(effective_purchase.request_fee)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "UPDATE provider_offers
                 SET current_revision = $2, active = FALSE, current_qualification_review = NULL, current_authorization = NULL
                 WHERE id = $1",
            )
            .bind(offer_id)
            .bind(rev_id)
            .execute(&mut *tx)
            .await?;

            let media_ok: bool =
                sqlx::query_scalar("SELECT niu_media_offer_binding_current($1, $2, $3)")
                    .bind(pid)
                    .bind(offer_id)
                    .bind(rev_id)
                    .fetch_one(&mut *tx)
                    .await?;
            if !media_ok {
                return Err(StoreError::Conflict);
            }

            let auth_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO provider_offer_authorizations(id, provider_id, offer_id, rate_revision, actor_kind, actor_operator_id)
                 VALUES($1, $2, $3, $4, $5, $6)",
            )
            .bind(auth_id)
            .bind(pid)
            .bind(offer_id)
            .bind(rev_id)
            .bind(actor_kind_str)
            .bind(actor_op_id)
            .execute(&mut *tx)
            .await?;
            for (action, res_id) in [("offer_priced", rev_id), ("offer_authorized", auth_id)] {
                sqlx::query(
                    "INSERT INTO provider_audit_events(provider_id, actor_kind, actor_operator_id, action, resource_id)
                     VALUES($1, $2, $3, $4, $5)",
                )
                .bind(pid)
                .bind(actor_kind_str)
                .bind(actor_op_id)
                .bind(action)
                .bind(res_id)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query(
                "UPDATE provider_offers SET current_qualification_review = NULL, current_authorization = $3
                 WHERE provider_id = $1 AND id = $2",
            )
            .bind(pid)
            .bind(offer_id)
            .bind(auth_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE provider_offers SET active = TRUE WHERE provider_id = $1 AND id = $2",
            )
            .bind(pid)
            .bind(offer_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO provider_audit_events(provider_id, actor_kind, actor_operator_id, action, resource_id)
                 VALUES($1, $2, $3, 'offer_resumed', $4)",
            )
            .bind(pid)
            .bind(actor_kind_str)
            .bind(actor_op_id)
            .bind(offer_id)
            .execute(&mut *tx)
            .await?;
            offer_id
        };

        // 8c. Publish standard platform retail price on `retail_alias` in the SAME transaction if needed.
        //     Never overwrites an existing retail price on a shared calling alias!
        if let Some(sched) = schedule_to_publish {
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 311))")
                .bind(input.retail_idempotency_key.to_string())
                .execute(&mut *tx)
                .await?;
            let head_id = match existing_head {
                Some((id, _)) => id,
                None => {
                    let new_id = Uuid::new_v4();
                    sqlx::query(
                        "INSERT INTO platform_retail_price_heads(id, model_alias, currency, rate_kind, dimensions, meter)
                         VALUES($1, $2, $3, 'text', '{}'::jsonb, '')
                         ON CONFLICT(model_alias, currency, rate_kind, dimensions, meter) DO NOTHING",
                    )
                    .bind(new_id)
                    .bind(retail_alias)
                    .bind(&pc)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query_scalar(
                        "SELECT id FROM platform_retail_price_heads
                         WHERE model_alias = $1 AND currency = $2 AND rate_kind = 'text'
                           AND dimensions = '{}'::jsonb AND meter = ''
                         FOR NO KEY UPDATE",
                    )
                    .bind(retail_alias)
                    .bind(&pc)
                    .fetch_one(&mut *tx)
                    .await?
                }
            };
            let current_ver: i64 =
                sqlx::query_scalar("SELECT version FROM platform_retail_price_heads WHERE id = $1")
                    .bind(head_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let next_ver = current_ver.checked_add(1).ok_or(StoreError::Conflict)?;
            let basis_desc = if auto_publish_retail_margin_bps == 0 {
                "operator-authorized pass-through at verified purchase cost (0% margin)"
            } else {
                "operator-authorized margin policy over verified purchase cost"
            };
            let reason_str = format!(
                "Published from verified {} pricing and live probe under {} (same currency, non-overwriting, no automatic all-customer grant)",
                input.pricing_status, basis_desc
            );
            let intent = json!({
                "action": "standard_published",
                "authorization_policy": retail_publication_policy,
                "input": {
                    "model_alias": retail_alias,
                    "currency": pc,
                    "schedule": sched,
                    "expected_version": current_ver.to_string(),
                    "idempotency_key": input.retail_idempotency_key,
                    "reason": reason_str,
                }
            });
            let change_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO platform_retail_price_changes(
                    id, head_id, version, action, idempotency_key, intent, reason, actor_kind, actor_operator_id
                 ) VALUES($1, $2, $3, 'standard_published', $4, $5, $6, $7, $8)",
            )
            .bind(change_id)
            .bind(head_id)
            .bind(next_ver)
            .bind(input.retail_idempotency_key)
            .bind(intent)
            .bind(&reason_str)
            .bind(actor_kind_str)
            .bind(actor_op_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO platform_retail_standard_revisions(id, head_id, schedule)
                 VALUES($1, $2, $3)",
            )
            .bind(change_id)
            .bind(head_id)
            .bind(json!(sched))
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE platform_retail_price_heads SET version = $2, current_revision = $3 WHERE id = $1",
            )
            .bind(head_id)
            .bind(next_ver)
            .bind(change_id)
            .execute(&mut *tx)
            .await?;
        }

        // 8d. Multi-provider shared calling identity: atomically link both Providers'
        //     independent routes under one `provider_managed = TRUE` `pool_tariff` pool
        //     at `calling_alias` without overwriting the first Provider's retail price or cost!
        if let Some(calling_alias) = shared_calling_alias {
            sqlx::query(
                "SELECT pg_advisory_xact_lock(hashtextextended('niu-route-pool:' || $1, 0))",
            )
            .bind(calling_alias)
            .execute(&mut *tx)
            .await?;
            type PoolRow = (
                i64,
                Option<Uuid>,
                Option<String>,
                Option<String>,
                Option<String>,
                Value,
                Value,
                String,
            );
            let existing_pool: Option<PoolRow> = sqlx::query_as(
                "SELECT revision, organization_id, display_name, description, slug, candidates, rules, default_action
                 FROM model_route_pools
                 WHERE alias = $1
                 FOR UPDATE",
            )
            .bind(calling_alias)
            .fetch_optional(&mut *tx)
            .await?;
            match existing_pool {
                Some((
                    prev_rev,
                    org_id,
                    display_name,
                    description,
                    slug,
                    prev_candidates,
                    rules,
                    default_action,
                )) if org_id.is_none() => {
                    let mut cands = prev_candidates.as_array().cloned().unwrap_or_default();
                    let already_member = cands
                        .iter()
                        .any(|c| c.get("alias").and_then(Value::as_str) == Some(input.model_alias));
                    if !already_member {
                        cands.push(json!({
                            "alias": input.model_alias,
                            "priority": 0,
                            "weight": 1,
                            "enabled": true,
                        }));
                        let next_pool_rev = prev_rev + 1;
                        let cands_val = Value::Array(cands);
                        let saved_slug: Option<String> = sqlx::query_scalar(
                            "UPDATE model_route_pools
                             SET provider_managed = TRUE,
                                 public_catalog = TRUE,
                                 billing_mode = 'pool_tariff',
                                 enabled = TRUE,
                                 revision = $2,
                                 candidates = $3
                             WHERE alias = $1
                             RETURNING slug",
                        )
                        .bind(calling_alias)
                        .bind(next_pool_rev)
                        .bind(&cands_val)
                        .fetch_one(&mut *tx)
                        .await?;
                        sqlx::query(
                            "INSERT INTO model_route_pool_history(
                                alias, revision, organization_id, project_id, display_name,
                                description, slug, public_catalog, billing_mode, enabled,
                                candidates, rules, default_action
                             ) VALUES($1, $2, NULL, NULL, $3, $4, $5, TRUE, 'pool_tariff', TRUE, $6, $7, $8)",
                        )
                        .bind(calling_alias)
                        .bind(next_pool_rev)
                        .bind(&display_name)
                        .bind(&description)
                        .bind(saved_slug.or(slug))
                        .bind(&cands_val)
                        .bind(&rules)
                        .bind(&default_action)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
                None => {
                    let mut cands: Vec<Value> = Vec::new();
                    let primary_exists: bool = sqlx::query_scalar(
                        "SELECT EXISTS(
                            SELECT 1 FROM vendor_models m
                            LEFT JOIN personal_vendor_ownership po ON po.vendor_id = m.vendor_id
                            WHERE m.alias = $1 AND po.vendor_id IS NULL
                         )",
                    )
                    .bind(calling_alias)
                    .fetch_one(&mut *tx)
                    .await?;
                    if primary_exists {
                        sqlx::query(
                            "UPDATE vendor_models
                             SET public_catalog = TRUE, updated_at = now()
                             WHERE alias = $1 AND public_catalog = FALSE",
                        )
                        .bind(calling_alias)
                        .execute(&mut *tx)
                        .await?;
                        cands.push(json!({
                            "alias": calling_alias,
                            "priority": 0,
                            "weight": 1,
                            "enabled": true,
                        }));
                    }
                    cands.push(json!({
                        "alias": input.model_alias,
                        "priority": 0,
                        "weight": 1,
                        "enabled": true,
                    }));
                    let slug_seed =
                        crate::workspace_creation::workspace_slug_from_name(calling_alias);
                    let cands_val = Value::Array(cands);
                    let empty_rules = json!([]);
                    let saved_slug: Option<String> = sqlx::query_scalar(
                        "INSERT INTO model_route_pools(
                            alias, organization_id, project_id, display_name, description, slug,
                            provider_managed, public_catalog, billing_mode, enabled, revision,
                            candidates, rules, default_action
                         ) VALUES($1, NULL, NULL, $2, NULL, $3, TRUE, TRUE, 'pool_tariff', TRUE, 1, $4, $5, 'candidates')
                         RETURNING slug",
                    )
                    .bind(calling_alias)
                    .bind(calling_alias)
                    .bind(&slug_seed)
                    .bind(&cands_val)
                    .bind(&empty_rules)
                    .fetch_one(&mut *tx)
                    .await?;
                    sqlx::query(
                        "INSERT INTO model_route_pool_history(
                            alias, revision, organization_id, project_id, display_name,
                            description, slug, public_catalog, billing_mode, enabled,
                            candidates, rules, default_action
                         ) VALUES($1, 1, NULL, NULL, $2, NULL, $3, TRUE, 'pool_tariff', TRUE, $4, $5, 'candidates')",
                    )
                    .bind(calling_alias)
                    .bind(calling_alias)
                    .bind(saved_slug.as_deref().unwrap_or(slug_seed.as_str()))
                    .bind(&cands_val)
                    .bind(&empty_rules)
                    .execute(&mut *tx)
                    .await?;
                }
                _ => {}
            }
        }

        // Atomically commit route + offer + retail price + compiled routing registry generation!
        self.commit_route_write(tx).await?;
        Ok(OnboardingActivationOutcome::Activated {
            model_revision: activated_revision,
            offer_id: Some(active_offer_id),
            retail_status,
        })
    }

    /// Look up existing current commercial purchase offers (`provider_offers` +
    /// `provider_offer_revisions`) already bound to `vendor_id` so verified
    /// contract rates can be reused without re-asking the operator.
    pub async fn existing_vendor_contract_rates(
        &self,
        vendor_id: Uuid,
    ) -> Result<BTreeMap<String, ExistingVendorContractRate>, StoreError> {
        type OfferRateRow = (
            String,
            Uuid,
            Uuid,
            String,
            i64,
            i64,
            Option<i64>,
            Value,
            Option<i64>,
            Option<i64>,
            bool,
            i64,
        );
        let rows: Vec<OfferRateRow> = sqlx::query_as(
            "SELECT o.model_alias, o.id, r.id, r.currency,
                    r.prompt_rate, r.completion_rate,
                    r.cached_prompt_rate, COALESCE(r.context_tiers, '[]'::jsonb),
                    r.cache_write_prompt_rate,r.reasoning_completion_rate,o.active,r.purchase_request_fee_nanos
             FROM provider_offers o
             JOIN provider_offer_revisions r ON r.id = o.current_revision
             WHERE o.vendor_id = $1
               AND o.current_revision IS NOT NULL",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;
        let mut map = BTreeMap::new();
        for (
            alias,
            offer_id,
            rate_revision,
            currency,
            prompt_rate_nanos,
            completion_rate_nanos,
            cached_prompt_rate_nanos,
            tiers_val,
            cache_write_rate,
            reasoning_rate,
            active,
            purchase_request_fee_nanos,
        ) in rows
        {
            let context_tiers: Vec<crate::ContextPriceTier> =
                serde_json::from_value(tiers_val).unwrap_or_default();
            map.insert(
                alias,
                ExistingVendorContractRate {
                    purchase_request_fee_nanos,
                    offer_id,
                    rate_revision,
                    currency,
                    prompt_rate_nanos,
                    completion_rate_nanos,
                    cached_prompt_rate_nanos,
                    context_tiers,
                    cache_write_rate,
                    reasoning_rate,
                    active,
                },
            );
        }
        Ok(map)
    }

    /// Check whether a standard platform retail text price already exists for
    /// `(model_alias, currency)` so automated onboarding NEVER overwrites an
    /// existing operator-published selling price.
    pub async fn has_published_retail_standard(
        &self,
        model_alias: &str,
        currency: &str,
    ) -> Result<bool, StoreError> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM platform_retail_price_heads
                WHERE model_alias = $1
                  AND currency = $2
                  AND rate_kind = 'text'
                  AND current_revision IS NOT NULL
            )",
        )
        .bind(model_alias)
        .bind(currency)
        .fetch_one(&self.pool)
        .await?;
        Ok(exists)
    }

    pub async fn list_vendor_credential_identities(
        &self,
        vendor_ids: &[Uuid],
    ) -> Result<Vec<VendorCredentialIdentity>, StoreError> {
        if vendor_ids.is_empty() {
            return Ok(vec![]);
        }
        let query = format!(
            "SELECT {IDENTITY_COLS}
             FROM vendor_credential_metadata
             WHERE vendor_id = ANY($1)"
        );
        let rows = sqlx::query_as::<_, VendorCredentialIdentity>(&query)
            .bind(vendor_ids)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    pub async fn vendor_pause_impact(&self, vendor_id: Uuid) -> Result<Option<Value>, StoreError> {
        let vendor_info: Option<(String, bool, i64)> =
            sqlx::query_as("SELECT name, enabled, revision FROM vendors WHERE id = $1")
                .bind(vendor_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((vendor_name, enabled, revision)) = vendor_info else {
            return Ok(None);
        };
        let identity: Option<VendorCredentialIdentity> = sqlx::query_as(&format!(
            "SELECT {IDENTITY_COLS} FROM vendor_credential_metadata WHERE vendor_id = $1"
        ))
        .bind(vendor_id)
        .fetch_optional(&self.pool)
        .await?;

        type ImpactRow = (String, String, i64, i64);
        let rows: Vec<ImpactRow> = sqlx::query_as(
            "SELECT m.alias, m.upstream_model,
                    (
                        SELECT count(DISTINCT pool.vendor_id)
                        FROM niu_model_serving_keys pool
                        JOIN vendors other_v ON other_v.id=pool.vendor_id
                        LEFT JOIN vendor_credential_metadata other_meta ON other_meta.vendor_id=pool.vendor_id
                        WHERE pool.alias=m.alias AND pool.vendor_id<>$1
                          AND other_v.enabled AND octet_length(other_v.credential_ciphertext)>0
                          AND other_meta.paused_at IS NULL AND other_meta.retired_at IS NULL
                          AND NOT niu_vendor_cooldown_isolated(pool.vendor_id)
                          AND NOT niu_vendor_model_health_isolated(pool.vendor_id,m.alias)
                    ) AS remaining_sources,
                    (
                        SELECT count(*)
                        FROM provider_offers po
                        WHERE po.vendor_id = m.vendor_id
                          AND po.model_alias = m.alias
                          AND po.active
                    ) AS active_offers
             FROM vendor_models m
             JOIN niu_model_serving_keys affected ON affected.alias=m.alias AND affected.vendor_id=$1
             WHERE m.enabled
             ORDER BY m.alias ASC",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;

        let models: Vec<Value> = rows
            .iter()
            .map(|(alias, upstream, remaining, active_offers)| {
                json!({
                    "alias": alias,
                    "upstream_model": upstream,
                    "remaining_healthy_sources": remaining,
                    "active_offers": active_offers,
                    "loses_all_coverage": *remaining == 0,
                })
            })
            .collect();
        let models_losing_coverage = rows.iter().filter(|r| r.2 == 0).count();
        Ok(Some(json!({
            "vendor_id": vendor_id,
            "vendor_name": vendor_name,
            "vendor_revision": revision,
            "enabled": enabled,
            "identity": identity,
            "affected_models": models,
            "affected_model_count": rows.len(),
            "models_losing_all_coverage": models_losing_coverage,
        })))
    }

    pub async fn set_vendor_pause_state(
        &self,
        vendor_id: Uuid,
        expected_revision: i64,
        paused: bool,
    ) -> Result<VendorView, StoreError> {
        let mut tx = self.begin_route_write().await?;
        // A pause supersedes pending replacements. Fence the worker before
        // reusing the next revision for the original secret.
        sqlx::query("UPDATE vendor_onboarding_jobs SET status='cancelled',candidate_ciphertext=NULL,
                 lease_expires_at=NULL,next_retry_at=NULL,completed_at=clock_timestamp(),updated_at=clock_timestamp()
                 WHERE vendor_id=$1 AND expected_vendor_revision=$2 AND job_kind='rotate_candidate'
                   AND status IN ('queued','running','waiting_pricing','waiting_confirmation')")
            .bind(vendor_id).bind(expected_revision).execute(&mut *tx).await?;
        let update_query = format!(
            "UPDATE vendors
             SET enabled = $1,
                 revision = revision + 1,
                 updated_at = now()
             WHERE id = $2 AND revision = $3 AND octet_length(credential_ciphertext) > 0
             RETURNING {VENDOR_COLS}"
        );
        let vendor: VendorView = sqlx::query_as(&update_query)
            .bind(!paused)
            .bind(vendor_id)
            .bind(expected_revision)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;

        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
             VALUES($1, NULL, $2, $3)",
        )
        .bind(vendor.id)
        .bind(if paused {
            "vendor_paused"
        } else {
            "vendor_resumed"
        })
        .bind(vendor.revision)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendor_credential_metadata
             SET paused_at = CASE WHEN $2 THEN clock_timestamp() ELSE NULL END,
                 active_vendor_revision = $3,
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1",
        )
        .bind(vendor.id)
        .bind(paused)
        .bind(vendor.revision)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM vendor_model_readiness WHERE vendor_id=$1 AND vendor_revision=$2")
            .bind(vendor.id)
            .bind(vendor.revision)
            .execute(&mut *tx)
            .await?;
        // The optimistic revision changes, but this is still the same secret.
        // Preserve isolation and evidence. Resuming requires a fresh live probe.
        for statement in [
            "UPDATE vendor_model_health SET vendor_revision=$3 WHERE vendor_id=$1 AND vendor_revision=$2",
            "UPDATE vendor_cooldowns SET tripped_vendor_revision=$3 WHERE vendor_id=$1 AND tripped_vendor_revision=$2",
            "INSERT INTO vendor_model_readiness
             SELECT (jsonb_populate_record(NULL::vendor_model_readiness,
                    to_jsonb(r) || jsonb_build_object('vendor_revision',$3::bigint,
                    'callable_ready',false,'next_check_at',null))).*
             FROM vendor_model_readiness r WHERE r.vendor_id=$1 AND r.vendor_revision=$2
             ON CONFLICT (vendor_id, model_alias, vendor_revision) DO NOTHING",
        ] {
            sqlx::query(statement)
                .bind(vendor.id)
                .bind(expected_revision)
                .bind(vendor.revision)
                .execute(&mut *tx)
                .await?;
        }

        if paused {
            sqlx::query(
                "UPDATE vendor_onboarding_jobs
                 SET next_retry_at = NULL, updated_at = clock_timestamp()
                 WHERE vendor_id = $1
                   AND status IN ('queued', 'running', 'waiting_pricing')",
            )
            .bind(vendor.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendor_model_readiness
                 SET next_check_at = NULL, updated_at = clock_timestamp()
                 WHERE vendor_id = $1",
            )
            .bind(vendor.id)
            .execute(&mut *tx)
            .await?;
        }

        self.commit_route_write(tx).await?;
        Ok(vendor)
    }

    /// Rename ONLY the operator-visible `key_alias` on `vendor_credential_metadata`
    /// without mutating `vendors` or bumping `vendors.revision`, preserving all
    /// bound contracts, readiness evidence, active jobs, and verification state.
    /// Automatically initializes a metadata row for legacy connections that lack one.
    pub async fn rename_vendor_key_alias(
        &self,
        vendor_id: Uuid,
        key_alias: &str,
    ) -> Result<Option<VendorCredentialIdentity>, StoreError> {
        let trimmed = key_alias.trim();
        let char_len = trimmed.chars().count();
        if char_len == 0 || char_len > 100 {
            return Err(StoreError::InvalidVendor);
        }

        let mut tx = self.begin_bounded_recording().await?;
        let identity = Self::ensure_key_identity(&mut tx, vendor_id, Some(trimmed)).await?;
        crate::commit_tx(tx).await?;
        Ok(identity)
    }

    // Keys created through the original import API may predate the identity row.
    // Preserve the existing credential generation and never lift an isolation here.
    pub(crate) async fn ensure_key_identity(
        tx: &mut Transaction<'_, Postgres>,
        vendor_id: Uuid,
        new_alias: Option<&str>,
    ) -> Result<Option<VendorCredentialIdentity>, StoreError> {
        type VendorMetaSeed = (
            Uuid,
            Option<Uuid>,
            String,
            String,
            bool,
            i64,
            bool,
            Option<Uuid>,
        );
        let seed: Option<VendorMetaSeed> = sqlx::query_as(
            "SELECT v.id,
                    vso.provider_id,
                    v.adapter,
                    v.api_base,
                    v.enabled,
                    v.revision,
                    (octet_length(v.credential_ciphertext) > 0),
                    pvo.organization_id
             FROM vendors v
             LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
             LEFT JOIN personal_vendor_ownership pvo ON pvo.vendor_id = v.id
             WHERE v.id = $1
             FOR UPDATE OF v",
        )
        .bind(vendor_id)
        .fetch_optional(&mut **tx)
        .await?;

        let Some((vid, provider_id, adapter, api_base, enabled, revision, has_cred, personal_org)) =
            seed
        else {
            return Ok(None);
        };

        let updated_query = format!(
            "UPDATE vendor_credential_metadata
             SET key_alias = COALESCE($2, key_alias),
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1
             RETURNING {IDENTITY_COLS}"
        );
        let identity = if let Some(existing) =
            sqlx::query_as::<_, VendorCredentialIdentity>(&updated_query)
                .bind(vid)
                .bind(new_alias)
                .fetch_optional(&mut **tx)
                .await?
        {
            if existing.provider_id != provider_id {
                // A standalone key may acquire a business owner after import.
                // Move its display identity without rotating the credential.
                if existing.provider_id.is_some() || provider_id.is_none() {
                    return Err(StoreError::Conflict);
                }
                let label = allocate_next_short_label(tx, provider_id).await?;
                let suffix = compute_same_last4_disambiguator(
                    tx,
                    provider_id,
                    vid,
                    existing.key_last4.as_deref(),
                )
                .await?;
                let query = format!(
                    "UPDATE vendor_credential_metadata
                     SET provider_id=$2, short_label=$3, same_last4_disambiguator=$4
                     WHERE vendor_id=$1 AND provider_id IS NULL RETURNING {IDENTITY_COLS}"
                );
                sqlx::query_as::<_, VendorCredentialIdentity>(&query)
                    .bind(vid)
                    .bind(provider_id)
                    .bind(label)
                    .bind(suffix)
                    .fetch_one(&mut **tx)
                    .await?
            } else {
                existing
            }
        } else {
            let domain = match personal_org {
                Some(org) => format!("org:{org}"),
                None => "commercial".to_owned(),
            };
            let normalized_base = normalize_api_base(&api_base);
            let adapter_lower = adapter.trim().to_ascii_lowercase();
            let short_label = allocate_next_short_label(tx, provider_id).await?;
            let insert_query = format!(
                "INSERT INTO vendor_credential_metadata (
                    vendor_id, provider_id, short_label, key_alias,
                    security_domain_key, adapter, api_base_normalized,
                    paused_at, retired_at, active_vendor_revision
                 ) VALUES (
                    $1, $2, $3, $4, $5, $6, $7,
                    CASE WHEN NOT $8 AND $9 THEN clock_timestamp() ELSE NULL END,
                    CASE WHEN NOT $8 AND NOT $9 THEN clock_timestamp() ELSE NULL END,
                    $10
                 )
                 RETURNING {IDENTITY_COLS}"
            );
            sqlx::query_as::<_, VendorCredentialIdentity>(&insert_query)
                .bind(vid)
                .bind(provider_id)
                .bind(&short_label)
                .bind(new_alias)
                .bind(&domain)
                .bind(&adapter_lower)
                .bind(&normalized_base)
                .bind(enabled)
                .bind(has_cred)
                .bind(revision)
                .fetch_one(&mut **tx)
                .await?
        };

        Ok(Some(identity))
    }

    /// Persist a durable `reverify` job for a currently paused credential WITHOUT
    /// enabling `vendors.enabled` or clearing `paused_at`. The credential stays
    /// strictly isolated from traffic until live auth, catalog, pricing, and
    /// bounded verification succeed and `complete_resume_reverify_fenced` commits.
    pub async fn start_resume_reverify_job(
        &self,
        input: StartCredentialVerificationInput<'_>,
    ) -> Result<(VendorView, VendorOnboardingJob), StoreError> {
        if input.probe_budget_cap_nanos < 0
            || !(0..10_000).contains(&input.auto_publish_retail_margin_bps)
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_route_write().await?;
        let vendor_q = format!("SELECT {VENDOR_COLS} FROM vendors WHERE id = $1 FOR UPDATE");
        let Some(vendor) = sqlx::query_as::<_, VendorView>(&vendor_q)
            .bind(input.vendor_id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            return Err(StoreError::Conflict);
        };
        if !vendor.has_credential || vendor.revision != input.expected_vendor_revision {
            return Err(StoreError::Conflict);
        }
        let retired: bool = sqlx::query_scalar(
            "SELECT COALESCE((SELECT retired_at IS NOT NULL FROM vendor_credential_metadata WHERE vendor_id = $1), FALSE)",
        )
        .bind(input.vendor_id)
        .fetch_one(&mut *tx)
        .await?;
        if retired {
            return Err(StoreError::Conflict);
        }
        let provider_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT provider_id FROM vendor_supplier_ownership WHERE vendor_id = $1",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;

        let existing_idem = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1 AND idempotency_key = $2"
        );
        if let Some(existing) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_idem)
            .bind(input.vendor_id)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            self.commit_route_write(tx).await?;
            return Ok((vendor, existing));
        }

        // Reuse any already queued/running reverify job cleanly instead of duplicating work.
        let existing_running = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1
               AND job_kind IN ('connect', 'reverify')
               AND status IN ('queued', 'running')
             ORDER BY created_at DESC
             LIMIT 1"
        );
        if let Some(running_job) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_running)
            .bind(input.vendor_id)
            .fetch_optional(&mut *tx)
            .await?
        {
            self.commit_route_write(tx).await?;
            return Ok((vendor, running_job));
        }

        // Supersede any stale `waiting_pricing` / `waiting_verification` jobs for this
        // credential so background retries NEVER fire after an explicit resume reverify!
        sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET status = 'cancelled',
                 next_retry_at = NULL,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1
               AND id <> $2
               AND job_kind IN ('connect', 'reverify', 'refresh_pricing')
               AND status IN ('waiting_pricing', 'waiting_verification')",
        )
        .bind(input.vendor_id)
        .bind(input.job_id)
        .execute(&mut *tx)
        .await?;

        let (actor_kind, actor_op) = input.actor.kind_and_id();
        let insert_job = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                status, phase, probe_budget_authorized, probe_budget_cap_nanos,
                probe_payer, auto_publish_standard_price, retail_publication_consent,
                auto_publish_retail_margin_bps, retail_publication_policy,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES ($1, $2, $3, 'reverify', $4, 'queued', 'auth_check', $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_job)
            .bind(input.job_id)
            .bind(input.vendor_id)
            .bind(provider_id)
            .bind(vendor.revision)
            .bind(input.probe_budget_authorized)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(input.auto_publish_standard_price)
            .bind(input.retail_publication_consent)
            .bind(input.auto_publish_retail_margin_bps)
            .bind(input.retail_publication_policy)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;

        self.commit_route_write(tx).await?;
        Ok((vendor, job))
    }

    /// Lease the due price checks for this key only. A missing catalog entry
    /// stays pending without scheduling another whole-catalog read every tick.
    pub async fn due_credential_prices(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        vendor_id: Uuid,
        revision: i64,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let rows = sqlx::query_as(
            "WITH leased AS (
                SELECT vendor_id FROM vendor_onboarding_jobs
                WHERE id=$3 AND vendor_id=$1 AND expected_vendor_revision=$2
                  AND lease_owner=$4 AND claim_generation=$5 AND status='running'
                  AND lease_expires_at>clock_timestamp() AND NOT probe_budget_authorized
                FOR SHARE
             )
             UPDATE vendor_model_readiness r SET next_check_at=clock_timestamp()+interval '15 minutes'
             FROM leased
             WHERE r.vendor_id=leased.vendor_id AND r.vendor_revision=$2 AND r.next_check_at <= clock_timestamp()
               AND EXISTS (SELECT FROM vendors v WHERE v.id=$1 AND v.enabled AND v.revision=$2)
             RETURNING r.upstream_model,r.model_alias",
        )
        .bind(vendor_id).bind(revision).bind(job_id).bind(lease_owner).bind(claim_generation)
        .fetch_all(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(rows)
    }

    /// Resolve the current readiness of one key on an already mapped route.
    pub async fn credential_model_callable(
        &self,
        vendor_id: Uuid,
        revision: i64,
        alias: &str,
        upstream: &str,
    ) -> Result<bool, StoreError> {
        let sql = format!("{LIVE_VENDOR_MODEL_READINESS_CTE}
            SELECT EXISTS (SELECT 1 FROM live_vendor_model_readiness r
              JOIN vendor_models vm ON vm.alias = r.model_alias AND vm.upstream_model = r.upstream_model
              WHERE r.vendor_id=$1 AND r.vendor_revision=$2 AND r.model_alias=$3
                AND r.upstream_model=$4 AND r.callable_ready)");
        Ok(sqlx::query_scalar(&sql)
            .bind(vendor_id)
            .bind(revision)
            .bind(alias)
            .bind(upstream)
            .fetch_one(&self.pool)
            .await?)
    }

    /// Return all discovered model readiness candidates across non-retired credentials
    /// of a Provider at their current `vendors.revision`, clearly distinguishing
    /// discovered candidates awaiting pricing/verification from callable models.
    pub async fn list_provider_discovered_readiness(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        let sql = format!(
            "{LIVE_VENDOR_MODEL_READINESS_CTE}
             SELECT jsonb_build_object(
                'vendor_id', r.vendor_id,
                'vendor_revision', r.vendor_revision,
                'key_alias', r.key_alias,
                'short_label', r.short_label,
                'key_last4', r.key_last4,
                'account_scope_key', r.account_scope_key,
                'vendor_enabled', r.vendor_enabled,
                'paused_at', CASE WHEN r.paused_at IS NOT NULL THEN to_char(r.paused_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                'model_alias', r.model_alias,
                'upstream_model', r.upstream_model,
                'discovery_status', r.discovery_status,
                'pricing_status', r.pricing_status,
                'pricing_basis', r.pricing_basis,
                'pricing_details', r.pricing_details,
                'selling_price', (
                    SELECT rev.schedule || jsonb_build_object('currency',h.currency)
                    FROM platform_retail_price_heads h
                    JOIN platform_retail_standard_revisions rev ON rev.id=h.current_revision
                    WHERE h.rate_kind='text' AND h.dimensions='{{}}'::jsonb AND h.meter=''
                      AND h.model_alias=COALESCE(NULLIF(r.pricing_details->>'canonical_calling_alias',''),r.model_alias)
                    LIMIT 1
                ),
                'probe_status', r.probe_status,
                'callable_ready', r.callable_ready,
                'operator_disabled', r.operator_disabled,
                'health_isolated', r.health_isolated,
                'health_issue', r.health_issue,
                'route_served_by_sibling', r.route_served_by_sibling,
                'next_check_at', CASE WHEN r.next_check_at IS NOT NULL THEN to_char(r.next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                'updated_at', to_char(r.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             )
             FROM live_vendor_model_readiness r
             JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
             WHERE vso.provider_id = $1
               AND r.retired_at IS NULL
               AND r.has_credential
             ORDER BY r.callable_ready DESC, r.model_alias ASC, r.short_label ASC"
        );
        let rows: Vec<Value> = sqlx::query_scalar(&sql)
            .bind(provider_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// Find non-retired, enabled credentials under `provider_id` that have discovered
    /// models awaiting pricing/agreement so saving a deterministic active agreement
    /// can automatically trigger `reverify` jobs.
    pub async fn list_waiting_pricing_vendors_for_provider(
        &self,
        provider_id: Uuid,
        vendor_id_filter: Option<Uuid>,
        account_scope_filter: Option<&str>,
    ) -> Result<Vec<(Uuid, i64)>, StoreError> {
        let sql = format!(
            "{LIVE_VENDOR_MODEL_READINESS_CTE}
             SELECT DISTINCT v.id, v.revision
             FROM vendors v
             JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             WHERE vso.provider_id = $1
               AND v.enabled = TRUE
               AND octet_length(v.credential_ciphertext) > 0
               AND COALESCE(m.retired_at IS NULL, TRUE)
               AND COALESCE(m.paused_at IS NULL, TRUE)
               AND ($2::uuid IS NULL OR v.id = $2)
               AND ($3::text IS NULL OR m.account_scope_key = $3)
               AND (
                   EXISTS (
                       SELECT 1 FROM live_vendor_model_readiness r
                       WHERE r.vendor_id = v.id
                         AND r.vendor_revision = v.revision
                         AND NOT r.callable_ready
                         AND NOT r.operator_disabled
                         AND NOT r.health_isolated
                         AND (
                             r.pricing_status IN ('missing_agreement', 'awaiting_official_reference', 'channel_advertised')
                             OR NOT r.historical_callable_ready
                         )
                   )
                   OR EXISTS (
                       SELECT 1 FROM vendor_onboarding_jobs j
                       WHERE j.vendor_id = v.id
                         AND j.expected_vendor_revision = v.revision
                         AND j.status IN ('waiting_pricing', 'waiting_verification')
                   )
               )"
        );
        let rows: Vec<(Uuid, i64)> = sqlx::query_as(&sql)
            .bind(provider_id)
            .bind(vendor_id_filter)
            .bind(account_scope_filter)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// List due onboarding retry jobs (`next_retry_at <= clock_timestamp()`) and
    /// enabled non-retired credentials whose `vendor_model_readiness.next_check_at`
    /// has elapsed (including scheduled official price change dates such as
    /// `next_rate_change_at`) so the background worker re-fetches and re-verifies
    /// pricing without silently continuing under expired rates.
    pub async fn list_due_onboarding_rechecks(
        &self,
        limit: i64,
    ) -> Result<(Vec<Uuid>, Vec<(Uuid, i64)>), StoreError> {
        let clamped = limit.clamp(1, 50);
        let due_jobs: Vec<Uuid> = sqlx::query_scalar(
            "SELECT j.id
             FROM vendor_onboarding_jobs j
             JOIN vendors v ON v.id = j.vendor_id
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             WHERE j.status IN ('queued', 'waiting_pricing')
               AND j.job_kind NOT IN ('protocol_qualification', 'health_probe', 'auto_recovery')
               AND v.enabled = TRUE
               AND octet_length(v.credential_ciphertext) > 0
               AND j.expected_vendor_revision = v.revision
               AND COALESCE(m.retired_at IS NULL, TRUE)
               AND COALESCE(m.paused_at IS NULL, TRUE)
               AND j.next_retry_at IS NOT NULL
               AND j.next_retry_at <= clock_timestamp()
               AND NOT EXISTS (
                   SELECT 1 FROM vendor_onboarding_jobs newer
                   WHERE newer.vendor_id = j.vendor_id
                     AND newer.id <> j.id
                     AND newer.job_kind IN ('connect', 'reverify', 'refresh_pricing')
                     AND newer.created_at >= j.created_at
                     AND newer.status IN ('queued', 'running', 'succeeded', 'waiting_pricing', 'waiting_verification')
               )
               AND (
                   j.status <> 'waiting_pricing'
                   OR NOT EXISTS (
                       SELECT 1 FROM vendor_model_readiness r
                       WHERE r.vendor_id = v.id
                         AND r.vendor_revision = v.revision
                         AND (
                             r.callable_ready = TRUE
                             OR (
                                 r.probe_status = 'verified'
                                 AND r.pricing_status IN ('verified_official', 'verified_contract', 'verified_free')
                             )
                         )
                   )
               )
             ORDER BY j.next_retry_at ASC
             LIMIT $1",
        )
        .bind(clamped)
        .fetch_all(&self.pool)
        .await?;

        let due_vendors: Vec<(Uuid, i64)> = sqlx::query_as(
            "SELECT DISTINCT v.id, v.revision
             FROM vendor_model_readiness r
             JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             WHERE v.enabled = TRUE
               AND octet_length(v.credential_ciphertext) > 0
               AND COALESCE(m.retired_at IS NULL, TRUE)
               AND COALESCE(m.paused_at IS NULL, TRUE)
               AND r.next_check_at IS NOT NULL
               AND r.next_check_at <= clock_timestamp()
               AND NOT EXISTS (
                   SELECT 1 FROM vendor_onboarding_jobs j
                   WHERE j.vendor_id = v.id
                     AND j.expected_vendor_revision = v.revision
                     AND j.status IN ('queued', 'running')
               )
             ORDER BY v.id ASC
             LIMIT $1",
        )
        .bind(clamped)
        .fetch_all(&self.pool)
        .await?;

        Ok((due_jobs, due_vendors))
    }

    pub async fn save_request_modality_token_details(
        &self,
        attempt_id: Uuid,
        details: &[ModalityTokenDetail],
    ) -> Result<(), StoreError> {
        if details.is_empty() {
            return Ok(());
        }
        let mut tx = self.begin_tx().await?;
        for item in details {
            let modality = match item.modality.trim().to_ascii_uppercase().as_str() {
                "TEXT" => "TEXT",
                "IMAGE" => "IMAGE",
                "VIDEO" => "VIDEO",
                "AUDIO" => "AUDIO",
                "DOCUMENT" => "DOCUMENT",
                _ => "OTHER",
            };
            if item.input_tokens < 0
                || item.cached_input_tokens < 0
                || item.output_tokens < 0
                || item.cached_input_tokens > item.input_tokens
            {
                return Err(StoreError::InvalidUsage);
            }
            sqlx::query(
                "INSERT INTO request_modality_token_details (
                    attempt_id, modality, input_tokens, cached_input_tokens, output_tokens
                ) VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (attempt_id, modality) DO UPDATE SET
                    input_tokens = GREATEST(request_modality_token_details.input_tokens, EXCLUDED.input_tokens),
                    cached_input_tokens = GREATEST(request_modality_token_details.cached_input_tokens, EXCLUDED.cached_input_tokens),
                    output_tokens = GREATEST(request_modality_token_details.output_tokens, EXCLUDED.output_tokens)",
            )
            .bind(attempt_id)
            .bind(modality)
            .bind(item.input_tokens)
            .bind(item.cached_input_tokens)
            .bind(item.output_tokens)
            .execute(&mut *tx)
            .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub async fn request_modality_token_details(
        &self,
        attempt_id: Uuid,
    ) -> Result<Vec<ModalityTokenDetail>, StoreError> {
        let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
            "SELECT modality, input_tokens, cached_input_tokens, output_tokens
             FROM request_modality_token_details
             WHERE attempt_id = $1
             ORDER BY modality ASC",
        )
        .bind(attempt_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(modality, input_tokens, cached_input_tokens, output_tokens)| {
                    ModalityTokenDetail {
                        modality,
                        input_tokens,
                        cached_input_tokens,
                        output_tokens,
                    }
                },
            )
            .collect())
    }

    /// Resolve a non-colliding `vendor_models.alias` for a discovered model on
    /// `vendor_id`. If `canonical_alias` is unclaimed or already served by this
    /// vendor (or a same-Provider pooled key), returns `canonical_alias`.
    /// Otherwise (when another independent Provider already claims `canonical_alias`),
    /// derives a deterministic Provider-namespaced route alias (e.g.
    /// `magnolia/qwen2.5-0.5b-instruct`) so `ON CONFLICT (alias) DO NOTHING`
    /// never silently drops the second Provider's candidate!
    pub async fn resolve_onboarding_route_alias(
        &self,
        vendor_id: Uuid,
        provider_id: Option<Uuid>,
        canonical_alias: &str,
        upstream_model: &str,
    ) -> Result<String, StoreError> {
        let taken_by_other: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM vendor_models m
                WHERE m.alias = $1
                  AND m.vendor_id <> $2
                  AND NOT niu_vendor_matches_model_pool($2, m.alias)
             )",
        )
        .bind(canonical_alias)
        .bind(vendor_id)
        .fetch_one(&self.pool)
        .await?;
        if !taken_by_other {
            return Ok(canonical_alias.to_owned());
        }
        let provider_slug: Option<String> = if let Some(pid) = provider_id {
            sqlx::query_scalar(
                "SELECT COALESCE(NULLIF(btrim(slug), ''), NULLIF(btrim(name), ''))
                 FROM provider_businesses WHERE id = $1",
            )
            .bind(pid)
            .fetch_optional(&self.pool)
            .await?
            .flatten()
        } else {
            None
        };
        let raw_prefix = provider_slug.as_deref().unwrap_or("provider");
        let mut clean_prefix = String::new();
        for ch in raw_prefix.chars() {
            if ch.is_ascii_alphanumeric() {
                clean_prefix.push(ch.to_ascii_lowercase());
            } else if !clean_prefix.is_empty() && !clean_prefix.ends_with('-') {
                clean_prefix.push('-');
            }
        }
        while clean_prefix.ends_with('-') {
            clean_prefix.pop();
        }
        if clean_prefix.is_empty() {
            clean_prefix.push_str("provider");
        }
        clean_prefix.truncate(48);
        let candidate = format!("{clean_prefix}/{upstream_model}");
        let candidate_taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM vendor_models m
                WHERE m.alias = $1
                  AND m.vendor_id <> $2
                  AND NOT niu_vendor_matches_model_pool($2, m.alias)
             )",
        )
        .bind(&candidate)
        .bind(vendor_id)
        .fetch_one(&self.pool)
        .await?;
        if !candidate_taken && candidate.len() <= 200 {
            return Ok(candidate);
        }
        let short_id = &vendor_id.simple().to_string()[..8];
        let fallback = format!("{clean_prefix}-{short_id}/{upstream_model}");
        Ok(fallback.chars().take(200).collect())
    }

    /// Resolve verified procurement text pricing for a vendor model before dispatching
    /// any paid native protocol qualification probe. Returns `None` when no verified
    /// rate exists (never fabricates zero rates).
    pub async fn resolve_verified_protocol_probe_pricing(
        &self,
        vendor_id: Uuid,
        alias: &str,
    ) -> Result<Option<VerifiedProtocolProbePricing>, StoreError> {
        type VerifiedOfferPricingRow = (
            Uuid,
            String,
            i64,
            i64,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            Value,
            Uuid,
            i64,
        );
        let offer_row: Option<VerifiedOfferPricingRow> = sqlx::query_as(
            "SELECT o.provider_id, r.currency, r.prompt_rate, r.completion_rate,
                    r.cached_prompt_rate, r.cache_write_prompt_rate, r.reasoning_completion_rate, r.context_tiers, r.id,r.purchase_request_fee_nanos
             FROM provider_offers o
             JOIN provider_offer_revisions r ON r.id = o.current_revision
             WHERE o.model_alias = $2
               AND niu_vendor_serves_model($1, o.model_alias)
               AND r.rate_kind = 'text'
               AND (o.active = TRUE OR o.current_authorization IS NOT NULL)
             ORDER BY (o.vendor_id = $1) DESC, o.active DESC, r.created_at DESC
             LIMIT 1",
        )
        .bind(vendor_id)
        .bind(alias)
        .fetch_optional(&self.pool)
        .await?;
        if let Some((
            provider_id,
            currency,
            prompt_rate,
            completion_rate,
            cached_prompt_rate,
            cache_write_prompt_rate,
            reasoning_completion_rate,
            tiers,
            offer_revision,
            purchase_request_fee_nanos,
        )) = offer_row
        {
            return Ok(Some(VerifiedProtocolProbePricing {
                purchase_request_fee_nanos,
                provider_id: Some(provider_id),
                currency,
                prompt_rate,
                completion_rate,
                cached_prompt_rate,
                cache_write_prompt_rate,
                reasoning_completion_rate,
                offer_revision: Some(offer_revision),
                context_tiers: probe_tiers(tiers)?,
                source: "provider_offer".to_owned(),
            }));
        }

        let readiness_row: Option<(Option<Uuid>, String, Value)> = sqlx::query_as(
            "SELECT vso.provider_id, r.pricing_status, r.pricing_details
             FROM vendor_model_readiness r
             JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision
             LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
             WHERE r.model_alias = $2
               AND niu_vendor_serves_model($1, r.model_alias)
               AND (r.vendor_id = $1 OR EXISTS (
                   SELECT 1 FROM vendor_models vm
                   WHERE vm.alias = r.model_alias AND vm.vendor_id = r.vendor_id
               ))
               AND r.pricing_status IN ('verified_official', 'verified_contract', 'verified_free')
             ORDER BY (r.vendor_id = $1) DESC, r.updated_at DESC
             LIMIT 1",
        )
        .bind(vendor_id)
        .bind(alias)
        .fetch_optional(&self.pool)
        .await?;
        if let Some((provider_id, pricing_status, details)) = readiness_row {
            let parse_opt_i64 = |key: &str| {
                details.get(key).and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                })
            };
            let currency = details
                .get("currency")
                .and_then(Value::as_str)
                .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()));
            let context_tiers = probe_tiers(
                details
                    .get("context_tiers")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            )?;
            if pricing_status == "verified_free" {
                return Ok(Some(VerifiedProtocolProbePricing {
                    purchase_request_fee_nanos: parse_opt_i64("purchase_request_fee_nanos")
                        .unwrap_or_default(),
                    provider_id,
                    currency: currency.unwrap_or("USD").to_owned(),
                    prompt_rate: 0,
                    completion_rate: 0,
                    cached_prompt_rate: Some(0),
                    cache_write_prompt_rate: Some(0),
                    reasoning_completion_rate: Some(0),
                    offer_revision: None,
                    context_tiers,
                    source: "readiness_verified_free".to_owned(),
                }));
            }
            let prompt_rate = parse_opt_i64("prompt_rate_per_1m_nanos")
                .or_else(|| parse_opt_i64("prompt_rate_nanos"))
                .or_else(|| parse_opt_i64("prompt_rate"));
            let completion_rate = parse_opt_i64("completion_rate_per_1m_nanos")
                .or_else(|| parse_opt_i64("completion_rate_nanos"))
                .or_else(|| parse_opt_i64("completion_rate"));
            if let (Some(currency), Some(prompt_rate), Some(completion_rate)) =
                (currency, prompt_rate, completion_rate)
            {
                return Ok(Some(VerifiedProtocolProbePricing {
                    purchase_request_fee_nanos: parse_opt_i64("purchase_request_fee_nanos")
                        .unwrap_or_default(),
                    provider_id,
                    currency: currency.to_owned(),
                    prompt_rate,
                    completion_rate,
                    cached_prompt_rate: parse_opt_i64("cached_prompt_rate_per_1m_nanos")
                        .or_else(|| parse_opt_i64("cached_prompt_rate_nanos"))
                        .or_else(|| parse_opt_i64("cached_prompt_rate")),
                    cache_write_prompt_rate: parse_opt_i64("cache_write_prompt_rate_per_1m_nanos")
                        .or_else(|| parse_opt_i64("cache_write_prompt_rate_nanos"))
                        .or_else(|| parse_opt_i64("cache_write_prompt_rate")),
                    reasoning_completion_rate: parse_opt_i64(
                        "reasoning_completion_rate_per_1m_nanos",
                    )
                    .or_else(|| parse_opt_i64("reasoning_completion_rate_nanos"))
                    .or_else(|| parse_opt_i64("reasoning_completion_rate")),
                    offer_revision: None,
                    context_tiers,
                    source: "readiness_verified".to_owned(),
                }));
            }
        }

        Ok(None)
    }

    /// Idempotently create or load a durable `protocol_qualification` job under
    /// `(vendor_id, idempotency_key)` so every live native protocol probe shares
    /// `vendor_onboarding_job_probes` and `platform_probe_expenses`.
    pub async fn begin_protocol_qualification_job(
        &self,
        input: BeginProtocolQualificationJobInput<'_>,
    ) -> Result<ProtocolQualificationJobStart, StoreError> {
        if !input.probe_budget_authorized
            || input.probe_budget_cap_nanos < 0
            || !matches!(input.probe_payer, "platform" | "owner_account")
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let existing_query = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1 AND idempotency_key = $2
             FOR UPDATE"
        );
        if let Some(existing) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_query)
            .bind(input.vendor_id)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            let stored_fp = existing
                .retail_publication_policy
                .get("request_fingerprint")
                .and_then(Value::as_str);
            if existing.job_kind != "protocol_qualification"
                || existing.expected_vendor_revision != input.expected_vendor_revision
                || existing
                    .retail_publication_policy
                    .get("expected_model_revision")
                    .is_some_and(|value| value.as_i64() != input.expected_model_revision)
                || stored_fp != Some(input.request_fingerprint)
                || existing.probe_budget_currency != input.probe_budget_currency
                || existing.probe_budget_cap_nanos != input.probe_budget_cap_nanos
                || existing.probe_payer != input.probe_payer
            {
                return Err(StoreError::Conflict);
            }
            crate::commit_tx(tx).await?;
            return Ok(ProtocolQualificationJobStart::Existing(existing));
        }

        let vendor_rev: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id = $1 FOR SHARE")
                .bind(input.vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(current_revision) = vendor_rev else {
            return Err(StoreError::Conflict);
        };
        if current_revision != input.expected_vendor_revision
            || input.model.vendor_id != input.vendor_id
        {
            return Err(StoreError::Conflict);
        }
        check_probe_model(
            &mut tx,
            input.model,
            input
                .expected_model_revision
                .unwrap_or(input.model.revision),
        )
        .await?;
        let provider_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT provider_id FROM vendor_supplier_ownership WHERE vendor_id = $1",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (actor_kind, actor_op) = input.actor.kind_and_id();
        let policy_meta = json!({
            "request_fingerprint": input.request_fingerprint,
            "scope": "single_run_protocol_qualification",
            "expected_model_revision": input.expected_model_revision,
        });
        let insert_query = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                status, phase, probe_budget_authorized, probe_budget_cap_nanos,
                probe_payer, auto_publish_standard_price, retail_publication_policy,
                lease_owner, lease_expires_at, claim_generation, attempt_count,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES (
                $1, $2, $3, 'protocol_qualification', $4,
                'running', 'bounded_probe', TRUE, $5,
                $6, FALSE, $7,
                $8, clock_timestamp() + interval '120 seconds', 1, 1,
                $9, $10, $11, $12)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_query)
            .bind(Uuid::new_v4())
            .bind(input.vendor_id)
            .bind(provider_id.or(input.provider_id))
            .bind(current_revision)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(&policy_meta)
            .bind(input.lease_owner)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(ProtocolQualificationJobStart::Created(job))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finish_protocol_qualification_job(
        &self,
        job_id: Uuid,
        lease_owner: &str,
        claim_generation: i64,
        status: &str,
        coverage_diff: Value,
        error_code: Option<&str>,
        error_category: Option<&str>,
        error_message: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        assert_active_job_lease(&mut tx, job_id, lease_owner, claim_generation).await?;
        sqlx::query(
            "UPDATE vendor_onboarding_jobs
             SET status = $2,
                 phase = 'done',
                 coverage_diff = $3,
                 error_code = $4,
                 error_category = $5,
                 error_message = $6,
                 completed_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(status)
        .bind(coverage_diff)
        .bind(error_code)
        .bind(error_category)
        .bind(error_message)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Check whether any probe for `vendor_id` at its current revision / active
    /// credential generation is still `dispatched_uncertain` (which blocks
    /// automatic background recovery retries until reconciled).
    pub async fn has_uncertain_probe_on_current_revision(
        &self,
        vendor_id: Uuid,
    ) -> Result<bool, StoreError> {
        let rev_row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT v.revision,
                    COALESCE(meta.active_vendor_revision, v.revision) AS active_rev
             FROM vendors v
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
             WHERE v.id = $1",
        )
        .bind(vendor_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((vendor_revision, active_vendor_revision)) = rev_row else {
            return Ok(false);
        };
        let has_uncertain: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1
                FROM vendor_onboarding_job_probes p
                WHERE p.vendor_id = $1
                  AND p.vendor_revision IN ($2, $3)
                  AND p.probe_state = 'dispatched_uncertain'
             )",
        )
        .bind(vendor_id)
        .bind(vendor_revision)
        .bind(active_vendor_revision)
        .fetch_one(&self.pool)
        .await?;
        Ok(has_uncertain)
    }

    /// Idempotently start a durable `health_probe` or `auto_recovery` job under
    /// `(vendor_id, idempotency_key)` so every live execution probe shares
    /// `vendor_onboarding_job_probes` and `platform_probe_expenses`.
    ///
    /// Strict authorization & replay invariants:
    /// - Background `auto_recovery` is structurally restricted to `probe_budget_cap_nanos == 0`
    ///   (free read-only checks and verified-free `$0` models ONLY; historical one-time
    ///   `connect`/`reverify`/`rotate_candidate`/`health_probe` budgets are NEVER reused!)
    ///   and refuses to run whenever any unresolved `dispatched_uncertain` probe exists.
    /// - Replaying an `idempotency_key` MUST match the exact `job_kind`,
    ///   `expected_vendor_revision`, and SHA-256 `request_fingerprint` (targets, budget,
    ///   limit, payer); mismatched targets or parameters fail closed with `Conflict` so
    ///   one model's probe receipt can NEVER be replayed for a different model or request.
    pub async fn begin_health_probe_job(
        &self,
        input: BeginHealthProbeJobInput<'_>,
    ) -> Result<HealthProbeJobStart, StoreError> {
        self.begin_health_job(input, None).await
    }

    /// Separate from one-time health checks. The grant is also checked and
    /// debited inside the expense reservation transaction before dispatch.
    pub async fn begin_rate_recovery_job(
        &self,
        input: BeginHealthProbeJobInput<'_>,
        recovery_lease: &str,
    ) -> Result<HealthProbeJobStart, StoreError> {
        if input.job_kind != "auto_recovery"
            || input.probe_payer != "platform"
            || recovery_lease.is_empty()
        {
            return Err(StoreError::InvalidPrice);
        }
        self.begin_health_job(input, Some(recovery_lease)).await
    }

    async fn begin_health_job(
        &self,
        input: BeginHealthProbeJobInput<'_>,
        recovery_lease: Option<&str>,
    ) -> Result<HealthProbeJobStart, StoreError> {
        if !matches!(input.job_kind, "health_probe" | "auto_recovery")
            || !input.probe_budget_authorized
            || input.probe_budget_cap_nanos < 0
            || !matches!(input.probe_payer, "platform" | "owner_account")
            || input.request_fingerprint.is_empty()
        {
            return Err(StoreError::InvalidPrice);
        }
        // Structural authorization boundary: background automatic recovery NEVER spends
        // paid budget without dedicated standing authorization (verified-free $0 only).
        if input.job_kind == "auto_recovery"
            && input.probe_budget_cap_nanos > 0
            && recovery_lease.is_none()
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let existing_query = format!(
            "SELECT {JOB_COLS} FROM vendor_onboarding_jobs
             WHERE vendor_id = $1 AND idempotency_key = $2
             FOR UPDATE"
        );
        if let Some(existing) = sqlx::query_as::<_, VendorOnboardingJob>(&existing_query)
            .bind(input.vendor_id)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            let stored_fp = existing
                .retail_publication_policy
                .get("request_fingerprint")
                .and_then(Value::as_str);
            let rev_matches = input
                .expected_vendor_revision
                .is_none_or(|rev| existing.expected_vendor_revision == rev);
            if existing.job_kind != input.job_kind
                || stored_fp != Some(input.request_fingerprint)
                || !rev_matches
                || existing.probe_budget_currency != input.probe_budget_currency
                || existing.probe_budget_cap_nanos != input.probe_budget_cap_nanos
                || existing.probe_payer != input.probe_payer
            {
                return Err(StoreError::Conflict);
            }
            crate::commit_tx(tx).await?;
            return Ok(HealthProbeJobStart::Existing(existing));
        }

        let vendor_row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT v.revision, COALESCE(meta.active_vendor_revision, v.revision)
             FROM vendors v
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
             WHERE v.id = $1
             FOR SHARE OF v",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((current_revision, active_vendor_revision)) = vendor_row else {
            return Err(StoreError::Conflict);
        };
        if let Some(expected) = input.expected_vendor_revision
            && expected != current_revision
        {
            return Err(StoreError::Conflict);
        }

        if let Some((model, revision)) = input.expected_model {
            check_probe_model(&mut tx, model, revision).await?;
        }

        if input.job_kind == "auto_recovery" {
            let has_uncertain: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1
                    FROM vendor_onboarding_job_probes p
                    WHERE p.vendor_id = $1
                      AND p.vendor_revision IN ($2, $3)
                      AND p.probe_state = 'dispatched_uncertain'
                 )",
            )
            .bind(input.vendor_id)
            .bind(current_revision)
            .bind(active_vendor_revision)
            .fetch_one(&mut *tx)
            .await?;
            if has_uncertain {
                return Err(StoreError::Conflict);
            }
        }

        let provider_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT provider_id FROM vendor_supplier_ownership WHERE vendor_id = $1",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (actor_kind, actor_op) = input.actor.kind_and_id();
        let recovery_version = if recovery_lease.is_some() {
            Some(
                sqlx::query_scalar::<_, i64>(
                    "SELECT version FROM provider_rate_recovery WHERE vendor_id=$1
                 AND version=(SELECT max(version) FROM provider_rate_recovery WHERE vendor_id=$1)
                 AND vendor_revision=$2 AND currency=$3 AND expires_at>clock_timestamp()
                 AND cap_nanos-allocated_nanos >= $4",
                )
                .bind(input.vendor_id)
                .bind(current_revision)
                .bind(input.probe_budget_currency)
                .bind(input.probe_budget_cap_nanos)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(StoreError::Conflict)?,
            )
        } else {
            None
        };
        let policy_meta = json!({
            "request_fingerprint": input.request_fingerprint,
            "recovery_version":recovery_version, "recovery_lease":recovery_lease,
            "scope": if recovery_version.is_some() { "authorized_rate_recovery" } else if input.job_kind == "auto_recovery" { "free_auto_recovery" } else { "single_run_health_probe" },
        });
        let insert_query = format!(
            "INSERT INTO vendor_onboarding_jobs (
                id, vendor_id, provider_id, job_kind, expected_vendor_revision,
                status, phase, probe_budget_authorized, probe_budget_cap_nanos,
                probe_payer, auto_publish_standard_price, retail_publication_policy,
                lease_owner, lease_expires_at, claim_generation, attempt_count,
                idempotency_key, actor_kind, actor_operator_id, probe_budget_currency
            ) VALUES (
                $1, $2, $3, $4, $5,
                'running', 'bounded_probe', TRUE, $6,
                $7, FALSE, $8,
                $9, clock_timestamp() + interval '120 seconds', 1, 1,
                $10, $11, $12, $13)
            RETURNING {JOB_COLS}"
        );
        let job: VendorOnboardingJob = sqlx::query_as(&insert_query)
            .bind(Uuid::new_v4())
            .bind(input.vendor_id)
            .bind(provider_id.or(input.provider_id))
            .bind(input.job_kind)
            .bind(current_revision)
            .bind(input.probe_budget_cap_nanos)
            .bind(input.probe_payer)
            .bind(&policy_meta)
            .bind(input.lease_owner)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_op)
            .bind(input.probe_budget_currency)
            .fetch_one(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(HealthProbeJobStart::Created(job))
    }
}

pub struct BeginHealthProbeJobInput<'a> {
    pub expected_model: Option<(&'a crate::VendorModelView, i64)>,
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub job_kind: &'a str,
    pub expected_vendor_revision: Option<i64>,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: &'a str,
    pub probe_payer: &'a str,
    pub lease_owner: &'a str,
    pub idempotency_key: Uuid,
    pub request_fingerprint: &'a str,
    pub actor: OperatorAuditActor,
}

pub enum HealthProbeJobStart {
    Created(VendorOnboardingJob),
    Existing(VendorOnboardingJob),
}

#[derive(Clone, Debug)]
pub struct VerifiedProtocolProbePricing {
    pub purchase_request_fee_nanos: i64,
    pub offer_revision: Option<Uuid>,
    pub provider_id: Option<Uuid>,
    pub currency: String,
    pub prompt_rate: i64,
    pub completion_rate: i64,
    pub cached_prompt_rate: Option<i64>,
    pub cache_write_prompt_rate: Option<i64>,
    pub reasoning_completion_rate: Option<i64>,
    pub context_tiers: Vec<crate::ContextPriceTier>,
    pub source: String,
}

fn probe_tiers(value: Value) -> Result<Vec<crate::ContextPriceTier>, StoreError> {
    let mut tiers: Vec<crate::ContextPriceTier> =
        serde_json::from_value(value).map_err(|_| StoreError::InvalidPrice)?;
    crate::normalize_context_tiers(&mut tiers)?;
    Ok(tiers)
}

pub struct BeginProtocolQualificationJobInput<'a> {
    pub expected_vendor_revision: i64,
    pub model: &'a crate::VendorModelView,
    pub expected_model_revision: Option<i64>,
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: i64,
    pub probe_budget_currency: &'a str,
    pub probe_payer: &'a str,
    pub lease_owner: &'a str,
    pub idempotency_key: Uuid,
    pub request_fingerprint: &'a str,
    pub actor: OperatorAuditActor,
}

pub enum ProtocolQualificationJobStart {
    Created(VendorOnboardingJob),
    Existing(VendorOnboardingJob),
}
