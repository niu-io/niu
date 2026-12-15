//! Preset credential identity, protected equality deduplication, versioned
//! business usage attribution, revision- and lease-generation-fenced
//! onboarding/replacement/resumption jobs, pause impact calculation, and safe
//! legacy backfill.
//!
//! Security & durability invariants:
//! - Never return `credential_ciphertext`, `credential_fingerprint`, or
//!   `candidate_ciphertext` in any JSON projection.
//! - Every mutating operation on `vendors` cancels prior open
//!   `provider_credential_jobs` and erases `candidate_ciphertext = NULL` inside
//!   the serialized route-write lock so no late background job can overwrite a
//!   newer pause, replacement, or edit.
//! - Every `'running'` job carries a bounded `lease_expires_at` and monotonic
//!   `lease_generation`; crashed workers (including confirmed first-time
//!   `connect` jobs whose `vendor_id` is still `NULL`) are reclaimed in place
//!   using AEAD-encrypted candidate storage and fenced on
//!   `(lease_generation, expected_vendor_revision)`.
//! - Partial unique index `provider_credential_jobs_active_fp_uniq` ensures at
//!   most one unfinished reservation per scoped `candidate_fingerprint` across
//!   both `connect` and `replace`, preventing duplicate probe spend.
//! - `last_used_at` tracks only real dispatched business attempts for the active
//!   credential version (`vendor_revision >= credential_effective_revision`),
//!   preserving historical version attribution in `vendor_credential_versions`
//!   and never counting verification traffic.
use crate::{OperatorAuditActor, Store, StoreError, VendorAccessScope, VendorView};
use serde_json::{Value, json};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

pub const MAX_CREDENTIAL_JOB_ATTEMPTS: i32 = 12;
/// Maximum billable execution probes dispatched in a single worker turn/batch
/// before yielding cleanly back to the durable background queue (`status = 'queued'`)
/// while preserving all already-verified probe progress and encrypted candidate.
pub const MAX_EXECUTION_PROBES_PER_BATCH: usize = 20;
/// Default safety spend limit per job per currency (in currency nanounits):
/// USD/EUR/GBP/etc. = 0.25 unit; CNY/JPY/HKD scaled appropriately by currency.
pub const MAX_JOB_VERIFICATION_COST_NANOS: i64 = 250_000_000;
pub const DEFAULT_FALLBACK_PROBE_COST_NANOS: i64 = 1_000_000;
pub const RETRY_EXHAUSTED_ERROR_CODE: &str = "retry_exhausted";
pub const UNCERTAIN_PROBE_ERROR_CODE: &str = "probe_execution_uncertain";
pub const BUDGET_EXCEEDED_ERROR_CODE: &str = "verification_budget_exceeded";
pub const RETRY_EXHAUSTED_REPLACE_MESSAGE: &str = "Upstream did not respond across scheduled verification checks. The current key remains active with no service interruption; automatic checks for the pending replacement have paused.";
pub const RETRY_EXHAUSTED_CONNECT_MESSAGE: &str = "Upstream did not respond across scheduled verification checks. This key has not been activated for traffic; automatic background checks have paused.";
pub const RETRY_EXHAUSTED_RESUME_MESSAGE: &str = "Upstream did not respond across scheduled verification checks. This key remains paused to protect traffic; automatic background checks have paused.";
pub const UNCERTAIN_PROBE_REPLACE_MESSAGE: &str = "A model verification call did not confirm its outcome after sending. The current key remains active with no service interruption, and no duplicate paid check was sent.";
pub const UNCERTAIN_PROBE_RESUME_MESSAGE: &str = "A model verification call did not confirm its outcome after sending. This key remains paused to protect traffic, and no duplicate paid check was sent.";
pub const BUDGET_EXCEEDED_REPLACE_MESSAGE: &str = "Verification reached its safety spend limit before checking every active model. The current key remains active with no service interruption.";
pub const BUDGET_EXCEEDED_RESUME_MESSAGE: &str = "Verification reached its safety spend limit before checking every active model. This key remains paused to protect traffic.";

pub fn max_verification_cost_nanos_for_currency(currency: &str) -> i64 {
    match currency {
        "CNY" => 2_000_000_000,   // 2.00 CNY
        "HKD" => 2_000_000_000,   // 2.00 HKD
        "JPY" => 40_000_000_000,  // 40 JPY
        "KRW" => 350_000_000_000, // 350 KRW
        _ => MAX_JOB_VERIFICATION_COST_NANOS,
    }
}

pub fn estimated_probe_reserve_nanos(
    prompt_rate: Option<i64>,
    completion_rate: Option<i64>,
) -> i64 {
    if prompt_rate.is_none() && completion_rate.is_none() {
        return DEFAULT_FALLBACK_PROBE_COST_NANOS;
    }
    let p = u128::try_from(prompt_rate.unwrap_or(0).max(0)).unwrap_or(0);
    let c = u128::try_from(completion_rate.unwrap_or(0).max(0)).unwrap_or(0);
    let prompt_part = 64_u128.saturating_mul(p).div_ceil(1_000_000);
    let completion_part = 32_u128.saturating_mul(c).div_ceil(1_000_000);
    let total = prompt_part.saturating_add(completion_part);
    i64::try_from(total).unwrap_or(i64::MAX)
}

pub fn settled_probe_cost_nanos(
    prompt_rate: Option<i64>,
    completion_rate: Option<i64>,
    prompt_tokens: i64,
    completion_tokens: i64,
    fallback_reserve: i64,
) -> i64 {
    if prompt_rate.is_none() && completion_rate.is_none() {
        return fallback_reserve.max(0);
    }
    let pt = u128::try_from(prompt_tokens.max(0)).unwrap_or(0);
    let ct = u128::try_from(completion_tokens.max(0)).unwrap_or(0);
    if pt == 0 && ct == 0 {
        return fallback_reserve.max(0);
    }
    let p = u128::try_from(prompt_rate.unwrap_or(0).max(0)).unwrap_or(0);
    let c = u128::try_from(completion_rate.unwrap_or(0).max(0)).unwrap_or(0);
    let total = pt
        .saturating_mul(p)
        .div_ceil(1_000_000)
        .saturating_add(ct.saturating_mul(c).div_ceil(1_000_000));
    i64::try_from(total).unwrap_or(i64::MAX)
}

pub(crate) fn retry_exhausted_message(operation: &str) -> &'static str {
    match operation {
        "replace" => RETRY_EXHAUSTED_REPLACE_MESSAGE,
        "resume" => RETRY_EXHAUSTED_RESUME_MESSAGE,
        _ => RETRY_EXHAUSTED_CONNECT_MESSAGE,
    }
}

pub(crate) const VENDOR_DETAIL_JSON_SQL: &str = r#"jsonb_build_object(
    'id', v.id,
    'name', v.name,
    'adapter', v.adapter,
    'api_base', v.api_base,
    'enabled', v.enabled,
    'revision', v.revision,
    'has_credential', octet_length(v.credential_ciphertext) > 0,
    'integration_type', COALESCE(vis.integration_type, pis.integration_type, 'custom'),
    'key_ordinal', v.key_ordinal,
    'credential_hint', CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN v.credential_hint ELSE NULL END,
    'credential_effective_revision', v.credential_effective_revision,
    'credential_rotated_at', CASE WHEN v.credential_effective_revision > 1 THEN v.credential_rotated_at ELSE NULL END,
    'created_at', v.created_at,
    'updated_at', v.updated_at,
    'verification_status', v.verification_status,
    'verification_started_at', v.verification_started_at,
    'last_verified_at', v.last_verified_at,
    'last_verification_error_code', v.last_verification_error_code,
    'last_verification_error', v.last_verification_error,
    'next_verification_at', v.next_verification_at,
    'pending_operation', v.pending_operation,
    'pending_started_at', v.pending_started_at,
    'pending_error_code', v.pending_error_code,
    'pending_error', v.pending_error,
    'pending_next_check_at', v.pending_next_check_at,
    'last_used_at', CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN GREATEST(
        (SELECT MAX(COALESCE(a.dispatched_at, a.created_at))
         FROM managed_attempt_routes r
         JOIN attempts a ON a.id = r.attempt_id
         WHERE r.vendor_id = v.id
           AND r.vendor_revision >= v.credential_effective_revision
           AND a.execution <> 'not_sent'),
        (SELECT MAX(COALESCE(a.dispatched_at, a.created_at))
         FROM personal_attempt_routes r
         JOIN attempts a ON a.id = r.attempt_id
         WHERE r.vendor_id = v.id
           AND r.vendor_revision >= v.credential_effective_revision
           AND a.execution <> 'not_sent')
    ) ELSE NULL END,
    'owner_funded', EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id),
    'access_scope', COALESCE((SELECT po.access_scope FROM personal_vendor_ownership po WHERE po.vendor_id = v.id), 'commercial'),
    'cooling_down', niu_vendor_cooldown_active(v.id),
    'cooldown_until', (SELECT c.cooldown_until FROM vendor_cooldowns c WHERE c.vendor_id = v.id AND niu_vendor_cooldown_active(v.id)),
    'isolation_cause', (SELECT c.isolation_cause FROM vendor_cooldowns c WHERE c.vendor_id = v.id AND niu_vendor_cooldown_active(v.id)),
    'requires_recovery_evidence', COALESCE((SELECT c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision FROM vendor_cooldowns c WHERE c.vendor_id = v.id), FALSE),
    'revalidation_next_check_at', (SELECT c.revalidation_next_check_at FROM vendor_cooldowns c WHERE c.vendor_id = v.id AND c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision),
    'revalidation_checking', COALESCE((SELECT c.revalidation_lease_until > statement_timestamp() FROM vendor_cooldowns c WHERE c.vendor_id = v.id AND c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision), FALSE),
    'last_revalidation_at', (SELECT c.last_revalidation_at FROM vendor_cooldowns c WHERE c.vendor_id = v.id),
    'last_revalidation_outcome', (SELECT c.last_revalidation_outcome FROM vendor_cooldowns c WHERE c.vendor_id = v.id),
    'active_incident_count', (
        SELECT COUNT(*) FROM connection_incidents ci
        WHERE ci.vendor_id = v.id
          AND ci.resolved_at IS NULL
          AND (ci.credential_version IS NULL OR ci.credential_version >= v.credential_effective_revision)
    ),
    'supplier', CASE WHEN p.id IS NULL THEN NULL ELSE jsonb_build_object(
        'id', p.id,
        'slug', p.slug,
        'name', p.name
    ) END,
    'active_job', (
        SELECT jsonb_build_object(
            'id', j.id,
            'idempotency_key', j.idempotency_key,
            'operation', j.operation,
            'status', j.status,
            'stage', j.stage,
            'ready_count', j.ready_count,
            'recovering_count', j.recovering_count,
            'failed_count', j.failed_count,
            'last_error_code', j.last_error_code,
            'last_error', j.last_error,
            'attempt_count', j.attempt_count,
            'next_attempt_at', j.next_attempt_at,
            'started_at', j.started_at,
            'finished_at', j.finished_at
        )
        FROM provider_credential_jobs j
        WHERE j.vendor_id = v.id
        ORDER BY j.created_at DESC, j.id DESC
        LIMIT 1
    )
)"#;

/// Metadata for startup or on-demand safe backfill of legacy credentials.
/// Deliberately does not implement `Debug` or `Serialize`.
pub struct VendorBackfillRecord {
    pub id: Uuid,
    pub api_base: String,
    pub provider_id: Option<Uuid>,
    pub personal_organization_id: Option<Uuid>,
    pub access_scope: VendorAccessScope,
    pub credential_ciphertext: Vec<u8>,
}

/// Open job candidate ciphertext validated on startup so restarts fail closed
/// if the master encryption key cannot authenticate pending connect or replace
/// candidates. Deliberately does not implement `Debug` or `Serialize`.
pub enum JobCandidateValidationRow {
    Connect {
        id: Uuid,
        access_scope: VendorAccessScope,
        personal_organization_id: Option<Uuid>,
        preset_id: String,
        api_base: String,
        candidate_ciphertext: Vec<u8>,
    },
    Replace {
        id: Uuid,
        vendor_id: Uuid,
        expected_vendor_revision: i64,
        candidate_ciphertext: Vec<u8>,
    },
}

/// Claimed due background credential job for automatic retry/reclaim across restarts.
/// Deliberately does not implement `Debug` or `Serialize`.
pub struct ClaimedCredentialJob {
    pub id: Uuid,
    pub vendor_id: Option<Uuid>,
    pub provider_id: Option<Uuid>,
    pub preset_id: Option<String>,
    pub adapter: Option<String>,
    pub api_base: Option<String>,
    pub access_scope: VendorAccessScope,
    pub personal_organization_id: Option<Uuid>,
    pub operation: String,
    pub stage: String,
    pub expected_vendor_revision: Option<i64>,
    pub lease_generation: i64,
    pub candidate_ciphertext: Option<Vec<u8>>,
    pub candidate_hint: Option<String>,
    pub candidate_fingerprint: Option<Vec<u8>>,
    pub attempt_count: i32,
}

#[derive(Clone, Debug)]
pub enum ConnectBeginOutcome {
    Idempotent {
        job: Value,
        vendor: Option<Value>,
    },
    Duplicate {
        vendor: Value,
    },
    InProgress {
        job: Value,
        vendor: Option<Value>,
    },
    Started {
        job_id: Uuid,
        lease_generation: i64,
        resolved_provider_id: Option<Uuid>,
        reclaimed: bool,
        stage: String,
    },
}

#[derive(Clone, Debug)]
pub enum PresetConnectCommit {
    Idempotent {
        vendor: Value,
        job: Value,
    },
    Duplicate {
        vendor: Value,
    },
    Superseded,
    Created {
        vendor: Value,
        job_id: Uuid,
        provider_id: Uuid,
    },
}

#[derive(Clone, Debug)]
pub enum ReplaceBeginOutcome {
    Idempotent {
        vendor: Value,
        job: Value,
    },
    Duplicate {
        vendor: Value,
    },
    InProgress {
        job: Value,
        vendor: Option<Value>,
    },
    Started {
        job_id: Uuid,
        lease_generation: i64,
        vendor: Value,
        reclaimed: bool,
        stage: String,
    },
}

#[derive(Clone, Debug)]
pub enum ReplaceSwapOutcome {
    Replaced {
        vendor: Value,
        reauthorized_offers: usize,
    },
    Duplicate {
        vendor: Value,
    },
    VerificationIncomplete,
    StaleRevision,
    Superseded,
}

#[derive(Clone, Debug)]
pub enum ResumeBeginOutcome {
    Idempotent {
        vendor: Value,
        job: Value,
    },
    InProgress {
        vendor: Value,
        job: Value,
    },
    Started {
        job_id: Uuid,
        lease_generation: i64,
        reclaimed: bool,
        stage: String,
    },
}

#[derive(Clone, Debug)]
pub enum ResumeOutcome {
    Resumed {
        vendor: Value,
        reauthorized_offers: usize,
    },
    VerificationIncomplete,
    StaleRevision,
    Superseded,
}

#[derive(Clone, Debug)]
pub enum PauseVendorOutcome {
    Paused { vendor: Value },
    ImpactChanged { impact: Value },
}

#[derive(Clone, Debug)]
pub struct ActiveModelVerificationTarget {
    pub alias: String,
    pub vendor_model_revision: i64,
    pub upstream_model: String,
    pub supports_embeddings: bool,
    pub is_video_only: bool,
    pub provider_id: Option<Uuid>,
    pub offer_id: Option<Uuid>,
    pub offer_revision_id: Option<Uuid>,
    pub qualification_review_id: Option<Uuid>,
    pub authorization_id: Option<Uuid>,
    pub currency: String,
    pub prompt_rate: Option<i64>,
    pub completion_rate: Option<i64>,
}

#[derive(Clone, Debug)]
pub enum ProbeReservation {
    ReadyToDispatch {
        probe_id: Uuid,
        reserved_cost_nanos: i64,
        currency: String,
    },
    AlreadyVerified,
    AlreadyCatalogOnlyUnprobed,
    AlreadyRejected {
        code: String,
        message: String,
    },
    UncertainRequiresReconciliation,
    BudgetExceeded,
    StaleOrSuperseded,
}

/// Non-secret intent-before-dispatch parameters bound to credential generation,
/// route revision, and commercial qualification/authorization.
pub struct ModelProbePrepareInput<'a> {
    pub job_id: Uuid,
    pub expected_lease_generation: i64,
    pub vendor_id: Uuid,
    pub expected_vendor_revision: i64,
    pub candidate_fingerprint: Option<&'a [u8]>,
    pub target: &'a ActiveModelVerificationTarget,
    pub probe_kind: &'a str,
}

pub struct ModelProbeFinalizeInput<'a> {
    pub job_id: Uuid,
    pub expected_lease_generation: i64,
    pub model_alias: &'a str,
    pub execution_state: &'a str,
    pub http_status: Option<i32>,
    pub error_code: Option<&'a str>,
    pub error_message: Option<&'a str>,
    pub settled_cost_nanos: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
}

/// Deliberately does not implement `Debug` or `Serialize`.
pub struct ConnectBeginInput {
    pub job_id: Uuid,
    pub preset_id: String,
    pub adapter: String,
    pub api_base: String,
    pub access_scope: VendorAccessScope,
    pub personal_owner: Option<Uuid>,
    pub provider_id_hint: Option<Uuid>,
    pub request_scope_key: String,
    pub idempotency_key: Option<String>,
    pub lease_owner: String,
    pub lease_seconds: i64,
    pub candidate_ciphertext: Vec<u8>,
    pub candidate_hint: Option<String>,
    pub candidate_fingerprint: Vec<u8>,
}

/// Deliberately does not implement `Debug` or `Serialize`.
pub struct PresetConnectCommitInput {
    pub job_id: Uuid,
    pub expected_lease_generation: i64,
    pub preset_id: String,
    pub preset_name: String,
    pub preset_website: String,
    pub adapter: String,
    pub api_base: String,
    pub provider_id_hint: Option<Uuid>,
    pub personal_owner: Option<Uuid>,
    pub access_scope: VendorAccessScope,
    pub vendor_id: Uuid,
    pub credential_ciphertext: Vec<u8>,
    pub credential_hint: Option<String>,
    pub credential_fingerprint: Vec<u8>,
    pub verified: bool,
    pub unverified_open_catalog: bool,
    pub transient_error_code: Option<String>,
    pub transient_error_message: Option<String>,
    pub retry_after_seconds: Option<i64>,
}

/// Deliberately does not implement `Debug` or `Serialize`.
pub struct ReplaceBeginInput {
    pub job_id: Uuid,
    pub vendor_id: Uuid,
    pub expected_revision: i64,
    pub request_scope_key: String,
    pub idempotency_key: Option<String>,
    pub lease_owner: String,
    pub lease_seconds: i64,
    pub candidate_ciphertext: Vec<u8>,
    pub candidate_hint: Option<String>,
    pub candidate_fingerprint: Vec<u8>,
}

#[derive(FromRow)]
struct VendorScopeRow {
    id: Uuid,
    api_base: String,
    provider_id: Option<Uuid>,
    personal_organization_id: Option<Uuid>,
    access_scope: Option<String>,
    credential_ciphertext: Vec<u8>,
}

#[derive(FromRow)]
struct UnfinishedReservationRow {
    id: Uuid,
    vendor_id: Option<Uuid>,
    provider_id: Option<Uuid>,
    preset_id: Option<String>,
    api_base: Option<String>,
    access_scope: Option<String>,
    personal_organization_id: Option<Uuid>,
    operation: String,
    stage: String,
    expected_vendor_revision: Option<i64>,
    attempt_count: i32,
    lease_expired_or_due: bool,
}

pub(crate) async fn cancel_open_credential_jobs_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET status = 'canceled', \
             candidate_ciphertext = NULL, \
             lease_owner = NULL, \
             lease_expires_at = NULL, \
             finished_at = COALESCE(finished_at, now()), \
             updated_at = now() \
         WHERE vendor_id = $1 \
           AND status IN ('queued', 'running', 'transient_error')",
    )
    .bind(vendor_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn record_credential_version_created_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
    hint: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO vendor_credential_versions(vendor_id, effective_from_revision, credential_hint, activated_at) \
         VALUES($1, 1, $2, now()) \
         ON CONFLICT (vendor_id, effective_from_revision) DO NOTHING",
    )
    .bind(vendor_id)
    .bind(hint)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn record_credential_version_rotated_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
    previous_revision: i64,
    new_revision: i64,
    new_hint: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE vendor_credential_versions \
         SET effective_until_revision = GREATEST(effective_from_revision, $2), \
             retired_at = now() \
         WHERE vendor_id = $1 AND effective_until_revision IS NULL",
    )
    .bind(vendor_id)
    .bind(previous_revision.max(1))
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO vendor_credential_versions(vendor_id, effective_from_revision, credential_hint, activated_at) \
         VALUES($1, $2, $3, now())",
    )
    .bind(vendor_id)
    .bind(new_revision)
    .bind(new_hint)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn close_credential_version_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
    previous_revision: i64,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE vendor_credential_versions \
         SET effective_until_revision = GREATEST(effective_from_revision, $2), \
             retired_at = now() \
         WHERE vendor_id = $1 AND effective_until_revision IS NULL",
    )
    .bind(vendor_id)
    .bind(previous_revision.max(1))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn check_scoped_duplicate_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    fingerprint: &[u8],
    exclude_vendor_id: Option<Uuid>,
) -> Result<bool, StoreError> {
    if fingerprint.len() != 32 {
        return Err(StoreError::InvalidVendor);
    }
    let existing_vendor: bool = sqlx::query_scalar(
        "SELECT EXISTS( \
             SELECT 1 FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
               AND ($2::uuid IS NULL OR id <> $2) \
         )",
    )
    .bind(fingerprint)
    .bind(exclude_vendor_id)
    .fetch_one(&mut **tx)
    .await?;
    if existing_vendor {
        return Ok(true);
    }
    let existing_job: bool = sqlx::query_scalar(
        "SELECT EXISTS( \
             SELECT 1 FROM provider_credential_jobs \
             WHERE candidate_fingerprint = $1 \
               AND status IN ('queued', 'running', 'transient_error') \
               AND ($2::uuid IS NULL OR vendor_id IS DISTINCT FROM $2) \
         )",
    )
    .bind(fingerprint)
    .bind(exclude_vendor_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(existing_job)
}

pub(crate) async fn next_key_ordinal_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    provider_id: Option<Uuid>,
) -> Result<i32, StoreError> {
    let Some(provider) = provider_id else {
        return Ok(1);
    };
    let next: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(v.key_ordinal), 0)::INTEGER + 1 \
         FROM vendors v \
         JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
         WHERE o.provider_id = $1",
    )
    .bind(provider)
    .fetch_one(&mut **tx)
    .await?;
    Ok(next.max(1))
}

async fn unique_vendor_name_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    base_name: &str,
    ordinal: i32,
) -> Result<String, StoreError> {
    let trimmed = base_name.trim();
    let base = if trimmed.is_empty() {
        "Provider"
    } else {
        trimmed
    };
    let preferred = if ordinal <= 1 {
        base.to_owned()
    } else {
        format!("{base} #{ordinal}")
    };
    let mut candidate = truncate_name(&preferred, 100);
    let mut suffix = ordinal.max(2);
    loop {
        let taken: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vendors WHERE name = $1)")
                .bind(&candidate)
                .fetch_one(&mut **tx)
                .await?;
        if !taken {
            return Ok(candidate);
        }
        let next = format!("{base} #{suffix}");
        candidate = truncate_name(&next, 100);
        suffix = suffix.saturating_add(1);
    }
}

fn truncate_name(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn canonical_base_eq(a: &str, b: &str) -> bool {
    a.trim()
        .trim_end_matches('/')
        .eq_ignore_ascii_case(b.trim().trim_end_matches('/'))
}

fn canonical_endpoint_match_key(api_base: &str) -> String {
    let trimmed = api_base.trim().trim_end_matches('/');
    match url::Url::parse(trimmed) {
        Ok(parsed) => parsed.as_str().trim_end_matches('/').to_owned(),
        Err(_) => trimmed.to_owned(),
    }
}

async fn resolve_preset_provider_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    preset_id: &str,
    api_base: &str,
    provider_id_hint: Option<Uuid>,
) -> Result<Option<Uuid>, StoreError> {
    if let Some(hint) = provider_id_hint {
        let exists: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM provider_businesses WHERE id = $1 AND deleted_at IS NULL FOR KEY SHARE",
        )
        .bind(hint)
        .fetch_optional(&mut **tx)
        .await?;
        if exists.is_some() {
            return Ok(exists);
        }
    }
    let normalized_base = canonical_endpoint_match_key(api_base);
    if preset_id == "custom" {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            r#"
            SELECT p.id, v.api_base
            FROM provider_businesses p
            JOIN vendor_supplier_ownership o ON o.provider_id = p.id
            JOIN vendors v ON v.id = o.vendor_id
            WHERE p.deleted_at IS NULL
            ORDER BY p.created_at, p.id
            "#,
        )
        .fetch_all(&mut **tx)
        .await?;
        let matched = rows
            .into_iter()
            .find(|(_, base)| canonical_endpoint_match_key(base) == normalized_base)
            .map(|(id, _)| id);
        return Ok(matched);
    }
    let matched: Option<Uuid> = sqlx::query_scalar(
        "SELECT p.id \
         FROM provider_businesses p \
         LEFT JOIN provider_integration_settings pis ON pis.provider_id = p.id \
         WHERE p.deleted_at IS NULL \
           AND ( \
               pis.integration_type = $1 \
               OR lower(p.slug) = lower($1) \
           ) \
         ORDER BY (pis.integration_type = $1) DESC NULLS LAST, \
                  (lower(p.slug) = lower($1)) DESC, \
                  p.created_at, p.id \
         LIMIT 1",
    )
    .bind(preset_id)
    .fetch_optional(&mut **tx)
    .await?;
    if matched.is_some() {
        return Ok(matched);
    }
    let fallback_rows: Vec<(Uuid, String)> = sqlx::query_as(
        r#"
        SELECT p.id, v.api_base
        FROM provider_businesses p
        LEFT JOIN provider_integration_settings pis ON pis.provider_id = p.id
        JOIN vendor_supplier_ownership o ON o.provider_id = p.id
        JOIN vendors v ON v.id = o.vendor_id
        WHERE p.deleted_at IS NULL
          AND pis.integration_type IS NULL
        ORDER BY p.created_at, p.id
        "#,
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(fallback_rows
        .into_iter()
        .find(|(_, base)| canonical_endpoint_match_key(base) == normalized_base)
        .map(|(id, _)| id))
}

async fn vendor_detail_json_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<Option<Value>, StoreError> {
    let query = format!(
        "SELECT {VENDOR_DETAIL_JSON_SQL} \
         FROM vendors v \
         LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
         LEFT JOIN provider_businesses p ON p.id = o.provider_id \
         LEFT JOIN vendor_integration_settings vis ON vis.vendor_id = v.id \
         LEFT JOIN provider_integration_settings pis ON pis.provider_id = p.id \
         WHERE v.id = $1"
    );
    Ok(sqlx::query_scalar(&query)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?)
}

async fn job_json_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<Option<Value>, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(\
            'id', j.id,\
            'idempotency_key', j.idempotency_key,\
            'vendor_id', j.vendor_id,\
            'provider_id', j.provider_id,\
            'preset_id', j.preset_id,\
            'operation', j.operation,\
            'status', j.status,\
            'stage', j.stage,\
            'candidate_hint', j.candidate_hint,\
            'ready_count', j.ready_count,\
            'recovering_count', j.recovering_count,\
            'failed_count', j.failed_count,\
            'last_error_code', j.last_error_code,\
            'last_error', j.last_error,\
            'attempt_count', j.attempt_count,\
            'next_attempt_at', j.next_attempt_at,\
            'started_at', j.started_at,\
            'finished_at', j.finished_at,\
            'detail', j.detail\
         ) FROM provider_credential_jobs j WHERE j.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?)
}

async fn vendor_active_models_for_verification_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
) -> Result<Vec<ActiveModelVerificationTarget>, StoreError> {
    #[derive(FromRow)]
    struct Row {
        alias: String,
        vendor_model_revision: i64,
        upstream_model: String,
        supports_embeddings: bool,
        is_video_only: bool,
        provider_id: Option<Uuid>,
        offer_id: Option<Uuid>,
        offer_revision_id: Option<Uuid>,
        qualification_review_id: Option<Uuid>,
        authorization_id: Option<Uuid>,
        currency: Option<String>,
        prompt_rate: Option<i64>,
        completion_rate: Option<i64>,
    }
    let rows: Vec<Row> = sqlx::query_as(
        r#"SELECT m.alias,
                  m.revision AS vendor_model_revision,
                  m.upstream_model,
                  COALESCE((m.capabilities->>'supports_embeddings')::boolean, false) AS supports_embeddings,
                  (m.capabilities ? 'video_schema') AS is_video_only,
                  o.provider_id,
                  o.id AS offer_id,
                  o.current_revision AS offer_revision_id,
                  o.current_qualification_review AS qualification_review_id,
                  o.current_authorization AS authorization_id,
                  COALESCE(r.currency, (SELECT pc.currency FROM platform_currency pc WHERE pc.singleton LIMIT 1), 'USD') AS currency,
                  r.prompt_rate,
                  r.completion_rate
           FROM vendor_models m
           JOIN vendors v ON v.id = m.vendor_id
           LEFT JOIN provider_offers o
                  ON o.model_alias = m.alias
                 AND o.vendor_id = m.vendor_id
                 AND o.active = TRUE
                 AND o.current_revision IS NOT NULL
           LEFT JOIN provider_offer_revisions r
                  ON r.id = o.current_revision
           WHERE m.enabled = TRUE
             AND niu_vendor_serves_model($1, m.alias)
             AND (
                 EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                 OR o.id IS NOT NULL
             )
           ORDER BY m.upstream_model, m.alias"#,
    )
    .bind(vendor_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| ActiveModelVerificationTarget {
            alias: r.alias,
            vendor_model_revision: r.vendor_model_revision,
            upstream_model: r.upstream_model,
            supports_embeddings: r.supports_embeddings,
            is_video_only: r.is_video_only,
            provider_id: r.provider_id,
            offer_id: r.offer_id,
            offer_revision_id: r.offer_revision_id,
            qualification_review_id: r.qualification_review_id,
            authorization_id: r.authorization_id,
            currency: r.currency.unwrap_or_else(|| "USD".to_owned()),
            prompt_rate: r.prompt_rate,
            completion_rate: r.completion_rate,
        })
        .collect())
}

async fn refresh_job_probe_detail_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
) -> Result<(), StoreError> {
    #[derive(FromRow)]
    struct ProbeSummary {
        upstream_model: String,
        execution_state: String,
        dispatch_attempts: i32,
        reserved_cost_nanos: i64,
        settled_cost_nanos: i64,
        prompt_tokens: i64,
        completion_tokens: i64,
    }
    let rows: Vec<ProbeSummary> = sqlx::query_as(
        r#"SELECT upstream_model, execution_state, dispatch_attempts,
                  reserved_cost_nanos, settled_cost_nanos, prompt_tokens, completion_tokens
           FROM provider_credential_job_probes
           WHERE job_id = $1
           ORDER BY upstream_model, model_alias"#,
    )
    .bind(job_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut verified_models = std::collections::BTreeSet::new();
    let mut catalog_only_models = std::collections::BTreeSet::new();
    let mut uncertain_models = std::collections::BTreeSet::new();
    let mut total_dispatched_probes: i64 = 0;
    let mut total_reserved_cost_nanos: i64 = 0;
    let mut total_settled_cost_nanos: i64 = 0;
    let mut total_prompt_tokens: i64 = 0;
    let mut total_completion_tokens: i64 = 0;

    for row in rows {
        total_dispatched_probes =
            total_dispatched_probes.saturating_add(i64::from(row.dispatch_attempts));
        total_prompt_tokens = total_prompt_tokens.saturating_add(row.prompt_tokens);
        total_completion_tokens = total_completion_tokens.saturating_add(row.completion_tokens);
        match row.execution_state.as_str() {
            "confirmed_verified" => {
                verified_models.insert(row.upstream_model);
                total_settled_cost_nanos =
                    total_settled_cost_nanos.saturating_add(row.settled_cost_nanos);
            }
            "catalog_only_unprobed" => {
                catalog_only_models.insert(row.upstream_model);
            }
            "may_have_executed" => {
                uncertain_models.insert(row.upstream_model);
                total_reserved_cost_nanos =
                    total_reserved_cost_nanos.saturating_add(row.reserved_cost_nanos);
            }
            "confirmed_rejected" => {
                total_settled_cost_nanos =
                    total_settled_cost_nanos.saturating_add(row.settled_cost_nanos);
            }
            _ => {}
        }
    }

    let detail_patch = json!({
        "execution_verified_models": verified_models.into_iter().collect::<Vec<_>>(),
        "catalog_only_unprobed_models": catalog_only_models.into_iter().collect::<Vec<_>>(),
        "uncertain_models": uncertain_models.into_iter().collect::<Vec<_>>(),
        "verification_accounting": {
            "total_dispatched_probes": total_dispatched_probes,
            "total_reserved_cost_nanos": total_reserved_cost_nanos,
            "total_settled_cost_nanos": total_settled_cost_nanos,
            "total_prompt_tokens": total_prompt_tokens,
            "total_completion_tokens": total_completion_tokens
        }
    });
    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET detail = detail || $2, updated_at = now() \
         WHERE id = $1",
    )
    .bind(job_id)
    .bind(&detail_patch)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Final commit-time check inside the serialized route-write transaction:
/// refuses traffic swap/activation if ANY probe on `job_id` is unresolved
/// (`may_have_executed`) OR if ANY currently active executable model lacks a
/// `confirmed_verified` probe bound to the exact current vendor revision,
/// route revision, and commercial qualification/authorization!
async fn verify_job_probe_evidence_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    vendor_id: Uuid,
    expected_vendor_revision: i64,
) -> Result<bool, StoreError> {
    let has_uncertain: bool = sqlx::query_scalar(
        "SELECT EXISTS( \
             SELECT 1 FROM provider_credential_job_probes \
             WHERE job_id = $1 AND execution_state = 'may_have_executed' \
         )",
    )
    .bind(job_id)
    .fetch_one(&mut **tx)
    .await?;
    if has_uncertain {
        return Ok(false);
    }

    let active_models = vendor_active_models_for_verification_in_tx(tx, vendor_id).await?;
    let executable_models: Vec<ActiveModelVerificationTarget> = active_models
        .into_iter()
        .filter(|m| !m.is_video_only)
        .collect();
    if executable_models.is_empty() {
        return Ok(true);
    }

    #[derive(FromRow)]
    struct VerifiedProbeRow {
        model_alias: String,
        vendor_id: Uuid,
        expected_vendor_revision: i64,
        vendor_model_revision: i64,
        offer_id: Option<Uuid>,
        offer_revision_id: Option<Uuid>,
        qualification_review_id: Option<Uuid>,
        authorization_id: Option<Uuid>,
    }
    let verified: Vec<VerifiedProbeRow> = sqlx::query_as(
        r#"SELECT model_alias, vendor_id, expected_vendor_revision, vendor_model_revision,
                  offer_id, offer_revision_id, qualification_review_id, authorization_id
           FROM provider_credential_job_probes
           WHERE job_id = $1 AND execution_state = 'confirmed_verified'"#,
    )
    .bind(job_id)
    .fetch_all(&mut **tx)
    .await?;

    for model in &executable_models {
        let matched = verified.iter().any(|p| {
            p.model_alias == model.alias
                && p.vendor_id == vendor_id
                && p.expected_vendor_revision == expected_vendor_revision
                && p.vendor_model_revision == model.vendor_model_revision
                && p.offer_id == model.offer_id
                && p.offer_revision_id == model.offer_revision_id
                && p.qualification_review_id == model.qualification_review_id
                && p.authorization_id == model.authorization_id
        });
        if !matched {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn reauthorize_active_offers_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
    actor: OperatorAuditActor,
) -> Result<usize, StoreError> {
    let active_offers: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT o.id, o.provider_id, o.current_revision \
         FROM provider_offers o \
         JOIN vendor_models m ON m.alias = o.model_alias AND m.vendor_id = o.vendor_id \
         JOIN provider_businesses p ON p.id = o.provider_id \
         WHERE o.vendor_id = $1 \
           AND o.active \
           AND o.current_revision IS NOT NULL \
           AND m.enabled \
           AND p.deleted_at IS NULL \
           AND niu_offer_qualification_current(o.provider_id, o.id, o.current_revision) \
         FOR UPDATE OF o",
    )
    .bind(vendor_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut reauthorized = 0usize;
    let (actor_kind, operator) = actor.kind_and_id();
    for (offer_id, provider_id, rate_revision) in active_offers {
        let authorization = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_offer_authorizations(id,provider_id,offer_id,rate_revision,actor_kind,actor_operator_id) \
             VALUES($1,$2,$3,$4,$5,$6)",
        )
        .bind(authorization)
        .bind(provider_id)
        .bind(offer_id)
        .bind(rate_revision)
        .bind(actor_kind)
        .bind(operator)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) \
             VALUES($1,$2,$3,'offer_authorized',$4)",
        )
        .bind(provider_id)
        .bind(actor_kind)
        .bind(operator)
        .bind(authorization)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "UPDATE provider_offers \
             SET current_qualification_review=NULL,current_authorization=$3 \
             WHERE provider_id=$1 AND id=$2",
        )
        .bind(provider_id)
        .bind(offer_id)
        .bind(authorization)
        .execute(&mut **tx)
        .await?;
        sqlx::query("UPDATE provider_offers SET active=TRUE WHERE provider_id=$1 AND id=$2")
            .bind(provider_id)
            .bind(offer_id)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) \
             VALUES($1,$2,$3,'offer_activated',$4)",
        )
        .bind(provider_id)
        .bind(actor_kind)
        .bind(operator)
        .bind(offer_id)
        .execute(&mut **tx)
        .await?;
        reauthorized += 1;
    }
    Ok(reauthorized)
}

/// Exhaust ONLY jobs that have genuinely reached `MAX_CREDENTIAL_JOB_ATTEMPTS`
/// (never fail a recoverable first-time `connect` job on its first expired lease!).
/// Uses factual, evidence-based messages reflecting service impact and paused
/// background checks — never claiming the key itself was rejected.
async fn exhaust_expired_jobs_in_tx(tx: &mut Transaction<'_, Postgres>) -> Result<(), StoreError> {
    #[derive(FromRow)]
    struct ExhaustedRow {
        id: Uuid,
        vendor_id: Option<Uuid>,
        expected_vendor_revision: Option<i64>,
        operation: String,
    }
    let rows: Vec<ExhaustedRow> = sqlx::query_as(
        "UPDATE provider_credential_jobs j \
         SET status = 'failed', \
             candidate_ciphertext = NULL, \
             last_error_code = $1, \
             last_error = CASE j.operation \
                 WHEN 'replace' THEN $2 \
                 WHEN 'resume' THEN $3 \
                 ELSE $4 \
             END, \
             next_attempt_at = NULL, \
             lease_owner = NULL, \
             lease_expires_at = NULL, \
             finished_at = now(), \
             updated_at = now() \
         WHERE j.attempt_count >= $5 \
           AND ( \
               j.status IN ('queued', 'transient_error') \
               OR (j.status = 'running' AND j.lease_expires_at IS NOT NULL AND j.lease_expires_at <= now()) \
           ) \
         RETURNING j.id, j.vendor_id, j.expected_vendor_revision, j.operation",
    )
    .bind(RETRY_EXHAUSTED_ERROR_CODE)
    .bind(RETRY_EXHAUSTED_REPLACE_MESSAGE)
    .bind(RETRY_EXHAUSTED_RESUME_MESSAGE)
    .bind(RETRY_EXHAUSTED_CONNECT_MESSAGE)
    .bind(MAX_CREDENTIAL_JOB_ATTEMPTS)
    .fetch_all(&mut **tx)
    .await?;

    for row in rows {
        let Some(vendor_id) = row.vendor_id else {
            let _ = row.id;
            continue;
        };
        let Some(expected_rev) = row.expected_vendor_revision else {
            let _ = row.id;
            continue;
        };
        let msg = retry_exhausted_message(&row.operation);
        if row.operation == "replace" {
            // Live key & service state remain untouched; only pending replacement stops.
            sqlx::query(
                "UPDATE vendors \
                 SET pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = $3, \
                     pending_error = $4, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2 AND pending_operation = 'replace'",
            )
            .bind(vendor_id)
            .bind(expected_rev)
            .bind(RETRY_EXHAUSTED_ERROR_CODE)
            .bind(msg)
            .execute(&mut **tx)
            .await?;
        } else if row.operation == "resume" {
            // Key remains paused; do not mark verification_status='failed' without definitive rejection.
            sqlx::query(
                "UPDATE vendors \
                 SET next_verification_at = NULL, \
                     pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = $3, \
                     pending_error = $4, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2 AND pending_operation = 'resume'",
            )
            .bind(vendor_id)
            .bind(expected_rev)
            .bind(RETRY_EXHAUSTED_ERROR_CODE)
            .bind(msg)
            .execute(&mut **tx)
            .await?;
        } else {
            // Keep verification_status='transient_error' with next_verification_at=NULL so UI
            // shows reconciled upstream-unavailability status without demanding a new secret.
            sqlx::query(
                "UPDATE vendors \
                 SET verification_status = 'transient_error', \
                     last_verification_error_code = $3, \
                     last_verification_error = $4, \
                     next_verification_at = NULL, \
                     pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = NULL, \
                     pending_error = NULL, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2",
            )
            .bind(vendor_id)
            .bind(expected_rev)
            .bind(RETRY_EXHAUSTED_ERROR_CODE)
            .bind(msg)
            .execute(&mut **tx)
            .await?;
        }
        let _ = row.id;
    }
    Ok(())
}

impl Store {
    pub async fn vendor_detail_json(&self, id: Uuid) -> Result<Option<Value>, StoreError> {
        let query = format!(
            "SELECT {VENDOR_DETAIL_JSON_SQL} \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             LEFT JOIN provider_businesses p ON p.id = o.provider_id \
             LEFT JOIN vendor_integration_settings vis ON vis.vendor_id = v.id \
             LEFT JOIN provider_integration_settings pis ON pis.provider_id = p.id \
             WHERE v.id = $1"
        );
        Ok(sqlx::query_scalar(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Return immutable per-key version intervals with historical real business
    /// usage attribution (strictly excluding verification probes and un-dispatched attempts).
    pub async fn vendor_credential_versions(
        &self,
        vendor_id: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(\
                 'effective_from_revision', vc.effective_from_revision,\
                 'effective_until_revision', vc.effective_until_revision,\
                 'credential_hint', vc.credential_hint,\
                 'activated_at', vc.activated_at,\
                 'retired_at', vc.retired_at,\
                 'business_attempt_count', (\
                     (SELECT COUNT(*) FROM managed_attempt_routes r JOIN attempts a ON a.id = r.attempt_id \
                      WHERE r.vendor_id = vc.vendor_id \
                        AND r.vendor_revision >= vc.effective_from_revision \
                        AND (vc.effective_until_revision IS NULL OR r.vendor_revision <= vc.effective_until_revision) \
                        AND a.execution <> 'not_sent') \
                     + (SELECT COUNT(*) FROM personal_attempt_routes r JOIN attempts a ON a.id = r.attempt_id \
                        WHERE r.vendor_id = vc.vendor_id \
                          AND r.vendor_revision >= vc.effective_from_revision \
                          AND (vc.effective_until_revision IS NULL OR r.vendor_revision <= vc.effective_until_revision) \
                          AND a.execution <> 'not_sent')\
                 ),\
                 'last_used_at', GREATEST(\
                     (SELECT MAX(COALESCE(a.dispatched_at, a.created_at)) \
                      FROM managed_attempt_routes r JOIN attempts a ON a.id = r.attempt_id \
                      WHERE r.vendor_id = vc.vendor_id \
                        AND r.vendor_revision >= vc.effective_from_revision \
                        AND (vc.effective_until_revision IS NULL OR r.vendor_revision <= vc.effective_until_revision) \
                        AND a.execution <> 'not_sent'),\
                     (SELECT MAX(COALESCE(a.dispatched_at, a.created_at)) \
                      FROM personal_attempt_routes r JOIN attempts a ON a.id = r.attempt_id \
                      WHERE r.vendor_id = vc.vendor_id \
                        AND r.vendor_revision >= vc.effective_from_revision \
                        AND (vc.effective_until_revision IS NULL OR r.vendor_revision <= vc.effective_until_revision) \
                        AND a.execution <> 'not_sent')\
                 )\
             ) \
             FROM vendor_credential_versions vc \
             WHERE vc.vendor_id = $1 \
             ORDER BY vc.effective_from_revision ASC",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn resolve_preset_provider_id(
        &self,
        preset_id: &str,
        api_base: &str,
        provider_id_hint: Option<Uuid>,
    ) -> Result<Option<Uuid>, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let found =
            resolve_preset_provider_in_tx(&mut tx, preset_id, api_base, provider_id_hint).await?;
        tx.commit().await?;
        Ok(found)
    }

    /// Page retained credentials that still lack a safe hint or equality fingerprint
    /// so startup backfill populates them without touching routing revisions.
    pub async fn vendor_credential_backfill_page(
        &self,
        after: Option<Uuid>,
    ) -> Result<Vec<VendorBackfillRecord>, StoreError> {
        let rows: Vec<VendorScopeRow> = sqlx::query_as(
            "SELECT v.id, v.api_base, o.provider_id, po.organization_id AS personal_organization_id, \
                    po.access_scope, v.credential_ciphertext \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             LEFT JOIN personal_vendor_ownership po ON po.vendor_id = v.id \
             WHERE octet_length(v.credential_ciphertext) > 0 \
               AND (v.credential_hint IS NULL OR v.credential_fingerprint IS NULL) \
               AND ($1::uuid IS NULL OR v.id > $1) \
             ORDER BY v.id \
             LIMIT 100",
        )
        .bind(after)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| VendorBackfillRecord {
                id: r.id,
                api_base: r.api_base,
                provider_id: r.provider_id,
                personal_organization_id: r.personal_organization_id,
                access_scope: VendorAccessScope::from_ownership(
                    r.personal_organization_id,
                    r.access_scope.as_deref(),
                ),
                credential_ciphertext: r.credential_ciphertext,
            })
            .collect())
    }

    /// Return any unbackfilled saved credentials targeting the same canonical
    /// endpoint (including legacy `provider_id IS NULL` rows) so add/replace/legacy
    /// writes backfill them before duplicate comparison.
    pub async fn vendor_credential_backfill_for_endpoint(
        &self,
        api_base: &str,
    ) -> Result<Vec<VendorBackfillRecord>, StoreError> {
        let normalized = api_base.trim().trim_end_matches('/');
        let rows: Vec<VendorScopeRow> = sqlx::query_as(
            "SELECT v.id, v.api_base, o.provider_id, po.organization_id AS personal_organization_id, \
                    po.access_scope, v.credential_ciphertext \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             LEFT JOIN personal_vendor_ownership po ON po.vendor_id = v.id \
             WHERE octet_length(v.credential_ciphertext) > 0 \
               AND (v.credential_hint IS NULL OR v.credential_fingerprint IS NULL) \
               AND lower(rtrim(v.api_base, '/')) = lower($1) \
             ORDER BY v.created_at, v.id \
             LIMIT 200",
        )
        .bind(normalized)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| VendorBackfillRecord {
                id: r.id,
                api_base: r.api_base,
                provider_id: r.provider_id,
                personal_organization_id: r.personal_organization_id,
                access_scope: VendorAccessScope::from_ownership(
                    r.personal_organization_id,
                    r.access_scope.as_deref(),
                ),
                credential_ciphertext: r.credential_ciphertext,
            })
            .collect())
    }

    pub async fn apply_vendor_credential_backfill(
        &self,
        id: Uuid,
        hint: Option<&str>,
        fingerprint: &[u8],
    ) -> Result<(), StoreError> {
        if fingerprint.len() != 32 {
            return Err(StoreError::InvalidVendor);
        }
        sqlx::query(
            "UPDATE vendors \
             SET credential_hint = COALESCE($2, credential_hint), \
                 credential_fingerprint = $3 \
             WHERE id = $1 AND octet_length(credential_ciphertext) > 0",
        )
        .bind(id)
        .bind(hint)
        .bind(fingerprint)
        .execute(&self.pool)
        .await?;
        if let Some(hint) = hint {
            sqlx::query(
                "UPDATE vendor_credential_versions \
                 SET credential_hint = COALESCE(credential_hint, $2) \
                 WHERE vendor_id = $1 AND effective_until_revision IS NULL",
            )
            .bind(id)
            .bind(hint)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// Page open job candidate ciphertexts (both first-time `connect` AND `replace`)
    /// so startup fails closed if the master key cannot authenticate them.
    pub async fn job_candidate_validation_page(
        &self,
        after: Option<Uuid>,
    ) -> Result<Vec<JobCandidateValidationRow>, StoreError> {
        #[derive(FromRow)]
        struct Row {
            id: Uuid,
            operation: String,
            vendor_id: Option<Uuid>,
            expected_vendor_revision: Option<i64>,
            preset_id: Option<String>,
            api_base: Option<String>,
            access_scope: Option<String>,
            personal_organization_id: Option<Uuid>,
            candidate_ciphertext: Vec<u8>,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, operation, vendor_id, expected_vendor_revision, \
                    preset_id, api_base, access_scope, personal_organization_id, \
                    candidate_ciphertext \
             FROM provider_credential_jobs \
             WHERE candidate_ciphertext IS NOT NULL \
               AND status IN ('queued', 'running', 'transient_error') \
               AND ($1::uuid IS NULL OR id > $1) \
             ORDER BY id \
             LIMIT 100",
        )
        .bind(after)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            if r.operation == "replace" {
                let (Some(vendor_id), Some(expected_vendor_revision)) =
                    (r.vendor_id, r.expected_vendor_revision)
                else {
                    return Err(StoreError::InvalidVendor);
                };
                out.push(JobCandidateValidationRow::Replace {
                    id: r.id,
                    vendor_id,
                    expected_vendor_revision,
                    candidate_ciphertext: r.candidate_ciphertext,
                });
            } else {
                let (Some(preset_id), Some(api_base)) = (r.preset_id, r.api_base) else {
                    return Err(StoreError::InvalidVendor);
                };
                out.push(JobCandidateValidationRow::Connect {
                    id: r.id,
                    access_scope: VendorAccessScope::from_ownership(
                        r.personal_organization_id,
                        r.access_scope.as_deref(),
                    ),
                    personal_organization_id: r.personal_organization_id,
                    preset_id,
                    api_base,
                    candidate_ciphertext: r.candidate_ciphertext,
                });
            }
        }
        Ok(out)
    }

    /// List open pre-vendor `connect` jobs (non-secret fields only) so interrupted
    /// first-time connects remain observable even before a vendor row commits.
    pub async fn open_pending_connect_jobs(&self) -> Result<Vec<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(\
                'id', j.id,\
                'idempotency_key', j.idempotency_key,\
                'preset_id', j.preset_id,\
                'provider_id', j.provider_id,\
                'operation', j.operation,\
                'status', j.status,\
                'stage', j.stage,\
                'candidate_hint', j.candidate_hint,\
                'last_error_code', j.last_error_code,\
                'last_error', j.last_error,\
                'attempt_count', j.attempt_count,\
                'next_attempt_at', j.next_attempt_at,\
                'started_at', j.started_at\
             ) \
             FROM provider_credential_jobs j \
             WHERE j.operation = 'connect' \
               AND j.vendor_id IS NULL \
               AND j.status IN ('queued', 'running', 'transient_error') \
             ORDER BY j.created_at, j.id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Read-only terminal/in-progress lookup of one credential job strictly by
    /// `(request_scope_key, operation, idempotency_key)` across ALL job statuses
    /// (`queued`, `running`, `transient_error`, `succeeded`, `failed`, `canceled`)
    /// so interrupted clients reconcile deterministically without blind resend.
    pub async fn lookup_credential_job_by_idempotency_key(
        &self,
        request_scope_key: &str,
        operation: &str,
        idempotency_key: &str,
    ) -> Result<Option<(Value, Option<Value>)>, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT id, vendor_id \
             FROM provider_credential_jobs \
             WHERE request_scope_key = $1 \
               AND operation = $2 \
               AND idempotency_key = $3 \
             LIMIT 1",
        )
        .bind(request_scope_key)
        .bind(operation)
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((job_id, vendor_id)) = row else {
            tx.commit().await?;
            return Ok(None);
        };
        let Some(job) = job_json_in_tx(&mut tx, job_id).await? else {
            tx.commit().await?;
            return Ok(None);
        };
        let vendor = match vendor_id {
            Some(vid) => vendor_detail_json_in_tx(&mut tx, vid).await?,
            None => None,
        };
        tx.commit().await?;
        Ok(Some((job, vendor)))
    }

    /// Atomically check idempotency, saved credentials, and ANY unfinished job
    /// reservation (across both `connect` and `replace`, including expired
    /// `'running'` leases) BEFORE any upstream probe.
    /// - Reuses live progress on concurrent submits (zero duplicate probe spend).
    /// - Reclaims an expired/due `connect` job for the same fingerprint in place
    ///   (incrementing `lease_generation` & `attempt_count`) rather than creating
    ///   a second job row.
    /// - Persists AEAD-encrypted `candidate_ciphertext` so confirmed first-time
    ///   connects survive crashes/restarts with zero plaintext on disk.
    pub async fn begin_preset_connect_job(
        &self,
        input: ConnectBeginInput,
    ) -> Result<ConnectBeginOutcome, StoreError> {
        if input.candidate_fingerprint.len() != 32 || input.candidate_ciphertext.len() < 30 {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_route_write().await?;
        exhaust_expired_jobs_in_tx(&mut tx).await?;

        // 1. Reconcile idempotent retries before duplicating work or probing.
        if let Some(idem) = input.idempotency_key.as_deref() {
            let existing: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
                "SELECT id, vendor_id FROM provider_credential_jobs \
                 WHERE request_scope_key = $1 AND operation = 'connect' AND idempotency_key = $2 \
                 LIMIT 1",
            )
            .bind(&input.request_scope_key)
            .bind(idem)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((job_id, maybe_vendor_id)) = existing
                && let Some(job) = job_json_in_tx(&mut tx, job_id).await?
            {
                let vendor = match maybe_vendor_id {
                    Some(vid) => vendor_detail_json_in_tx(&mut tx, vid).await?,
                    None => None,
                };
                self.commit_route_write(tx).await?;
                return Ok(ConnectBeginOutcome::Idempotent { job, vendor });
            }
        }

        // 2. Check saved credentials (active OR paused) BEFORE any probe.
        let duplicate_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
             ORDER BY enabled DESC, created_at, id \
             LIMIT 1",
        )
        .bind(&input.candidate_fingerprint)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(dup_id) = duplicate_id
            && let Some(vendor) = vendor_detail_json_in_tx(&mut tx, dup_id).await?
        {
            self.commit_route_write(tx).await?;
            return Ok(ConnectBeginOutcome::Duplicate { vendor });
        }

        let resolved_provider_id = resolve_preset_provider_in_tx(
            &mut tx,
            &input.preset_id,
            &input.api_base,
            input.provider_id_hint,
        )
        .await?;

        // 3. Inspect ANY unfinished job for this scoped fingerprint (no expired-lease
        //    exclusion and cross-operation across connect & replace!).
        let unfinished: Option<UnfinishedReservationRow> = sqlx::query_as(
            "SELECT id, vendor_id, provider_id, preset_id, api_base, access_scope, \
                    personal_organization_id, operation, stage, \
                    expected_vendor_revision, attempt_count, \
                    ( \
                        (status = 'running' AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                        OR (status IN ('queued', 'transient_error') AND (next_attempt_at IS NULL OR next_attempt_at <= now()) AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                    ) AS lease_expired_or_due \
             FROM provider_credential_jobs \
             WHERE candidate_fingerprint = $1 \
               AND status IN ('queued', 'running', 'transient_error') \
             FOR UPDATE \
             LIMIT 1",
        )
        .bind(&input.candidate_fingerprint)
        .fetch_optional(&mut *tx)
        .await?;

        let lease_secs = input.lease_seconds.clamp(30, 300) as f64;
        if let Some(existing) = unfinished {
            let same_connect_target = existing.operation == "connect"
                && existing.vendor_id.is_none()
                && existing.preset_id.as_deref() == Some(input.preset_id.as_str())
                && existing
                    .api_base
                    .as_deref()
                    .is_some_and(|b| canonical_base_eq(b, &input.api_base))
                && existing.access_scope.as_deref() == Some(input.access_scope.as_str())
                && existing.personal_organization_id == input.personal_owner;

            if same_connect_target
                && existing.lease_expired_or_due
                && existing.attempt_count < MAX_CREDENTIAL_JOB_ATTEMPTS
            {
                let new_gen: i64 = sqlx::query_scalar(
                    "UPDATE provider_credential_jobs \
                     SET status = 'running', \
                         provider_id = COALESCE(provider_id, $2), \
                         attempt_count = attempt_count + 1, \
                         lease_owner = $3, \
                         lease_expires_at = now() + ($4 * interval '1 second'), \
                         lease_generation = lease_generation + 1, \
                         next_attempt_at = NULL, \
                         updated_at = now() \
                     WHERE id = $1 \
                     RETURNING lease_generation",
                )
                .bind(existing.id)
                .bind(resolved_provider_id)
                .bind(&input.lease_owner)
                .bind(lease_secs)
                .fetch_one(&mut *tx)
                .await?;
                self.commit_route_write(tx).await?;
                return Ok(ConnectBeginOutcome::Started {
                    job_id: existing.id,
                    lease_generation: new_gen,
                    resolved_provider_id: existing.provider_id.or(resolved_provider_id),
                    reclaimed: true,
                    stage: existing.stage,
                });
            }

            if let Some(job) = job_json_in_tx(&mut tx, existing.id).await? {
                let vendor = match existing.vendor_id {
                    Some(vid) => vendor_detail_json_in_tx(&mut tx, vid).await?,
                    None => None,
                };
                self.commit_route_write(tx).await?;
                return Ok(ConnectBeginOutcome::InProgress { job, vendor });
            }
        }

        // 4. Insert the single unique unfinished reservation with AEAD-encrypted
        //    connect candidate so crash/restart recovery completes cleanly.
        sqlx::query(
            "INSERT INTO provider_credential_jobs(\
                id, request_scope_key, vendor_id, provider_id, \
                preset_id, adapter, api_base, access_scope, personal_organization_id, \
                operation, idempotency_key, \
                candidate_ciphertext, candidate_hint, candidate_fingerprint, \
                status, stage, attempt_count, \
                lease_owner, lease_expires_at, lease_generation, started_at\
             ) VALUES(\
                $1, $2, NULL, $3, \
                $4, $5, $6, $7, $8, \
                'connect', $9, \
                $10, $11, $12, \
                'running', 'verify_credential', 1, \
                $13, now() + ($14 * interval '1 second'), 1, now()\
             )",
        )
        .bind(input.job_id)
        .bind(&input.request_scope_key)
        .bind(resolved_provider_id)
        .bind(&input.preset_id)
        .bind(&input.adapter)
        .bind(&input.api_base)
        .bind(input.access_scope.as_str())
        .bind(input.personal_owner)
        .bind(input.idempotency_key.as_deref())
        .bind(&input.candidate_ciphertext)
        .bind(input.candidate_hint.as_deref())
        .bind(&input.candidate_fingerprint)
        .bind(&input.lease_owner)
        .bind(lease_secs)
        .execute(&mut *tx)
        .await?;

        self.commit_route_write(tx).await?;
        Ok(ConnectBeginOutcome::Started {
            job_id: input.job_id,
            lease_generation: 1,
            resolved_provider_id,
            reclaimed: false,
            stage: "verify_credential".to_owned(),
        })
    }

    /// Persist that credential verification passed (`stage = 'publish'`) before
    /// final commit/swap so crash recovery skips re-probing an already-verified key.
    pub async fn mark_credential_job_verified(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
    ) -> Result<bool, StoreError> {
        let updated = sqlx::query(
            "UPDATE provider_credential_jobs \
             SET stage = 'publish', updated_at = now() \
             WHERE id = $1 \
               AND lease_generation = $2 \
               AND status = 'running'",
        )
        .bind(job_id)
        .bind(expected_lease_generation)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Reconcile a reclaimed connect job before running any external probe:
    /// if the scoped fingerprint was already persisted in `vendors`, cancel the
    /// duplicate job cleanly with zero upstream call and return that vendor.
    pub async fn reconcile_connect_job_before_probe(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        candidate_fingerprint: &[u8],
    ) -> Result<Option<Value>, StoreError> {
        if candidate_fingerprint.len() != 32 {
            return Ok(None);
        }
        let mut tx = self.begin_route_write().await?;
        let duplicate_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
             ORDER BY enabled DESC, created_at, id \
             LIMIT 1",
        )
        .bind(candidate_fingerprint)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(dup_id) = duplicate_id
            && let Some(vendor) = vendor_detail_json_in_tx(&mut tx, dup_id).await?
        {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', vendor_id = $3, candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1 AND lease_generation = $2 \
                   AND status IN ('queued', 'running', 'transient_error')",
            )
            .bind(job_id)
            .bind(expected_lease_generation)
            .bind(dup_id)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(Some(vendor));
        }
        self.commit_route_write(tx).await?;
        Ok(None)
    }

    /// Record definitive denial on a pre-create preset connect job (zero orphan
    /// vendor/provider rows, candidate ciphertext erased).
    pub async fn fail_preset_connect_job_definitive(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        error_code: &str,
        sanitized_error: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'failed', \
                 candidate_ciphertext = NULL, \
                 last_error_code = $3, \
                 last_error = $4, \
                 next_attempt_at = NULL, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = now(), \
                 updated_at = now() \
             WHERE id = $1 AND lease_generation = $2 \
               AND status IN ('queued', 'running', 'transient_error')",
        )
        .bind(job_id)
        .bind(expected_lease_generation)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Atomically commit a verified (or transient-pending) preset credential under
    /// the global route-write lock, strictly fenced by `expected_lease_generation`,
    /// creating the initial `vendor_credential_versions` interval and erasing
    /// `candidate_ciphertext = NULL`.
    pub async fn commit_preset_connect_atomic(
        &self,
        input: PresetConnectCommitInput,
    ) -> Result<PresetConnectCommit, StoreError> {
        if input.credential_fingerprint.len() != 32 {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_route_write().await?;

        let job_state: Option<(String, i64, Option<Uuid>, i32)> = sqlx::query_as(
            "SELECT status, lease_generation, vendor_id, attempt_count \
             FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(input.job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen, existing_vendor, attempt_count)) = job_state else {
            self.commit_route_write(tx).await?;
            return Ok(PresetConnectCommit::Superseded);
        };
        if let Some(vid) = existing_vendor
            && let (Some(vendor), Some(job)) = (
                vendor_detail_json_in_tx(&mut tx, vid).await?,
                job_json_in_tx(&mut tx, input.job_id).await?,
            )
        {
            self.commit_route_write(tx).await?;
            return Ok(PresetConnectCommit::Idempotent { vendor, job });
        }
        if lease_gen != input.expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            self.commit_route_write(tx).await?;
            return Ok(PresetConnectCommit::Superseded);
        }

        // Re-check saved scoped duplicate inside the serialized write lock.
        let duplicate_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
             ORDER BY enabled DESC, created_at, id \
             LIMIT 1",
        )
        .bind(&input.credential_fingerprint)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(dup_id) = duplicate_id
            && let Some(vendor) = vendor_detail_json_in_tx(&mut tx, dup_id).await?
        {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', vendor_id = $2, \
                     candidate_ciphertext = NULL, lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(input.job_id)
            .bind(dup_id)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(PresetConnectCommit::Duplicate { vendor });
        }

        // Resolve or create the canonical Provider business for this preset.
        let existing_provider = resolve_preset_provider_in_tx(
            &mut tx,
            &input.preset_id,
            &input.api_base,
            input.provider_id_hint,
        )
        .await?;
        let provider_id = match existing_provider {
            Some(id) => id,
            None => {
                let id = Uuid::new_v4();
                let slug_seed = if input.preset_id == "custom" {
                    input.preset_name.as_str()
                } else {
                    input.preset_id.as_str()
                };
                let base_slug = crate::workspace_creation::workspace_slug_from_name(slug_seed);
                let mut slug = base_slug.clone();
                let mut suffix = 2u32;
                loop {
                    let taken: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM provider_businesses WHERE lower(slug) = lower($1))",
                    )
                    .bind(&slug)
                    .fetch_one(&mut *tx)
                    .await?;
                    if !taken {
                        break;
                    }
                    slug = format!("{base_slug}-{suffix}");
                    suffix += 1;
                }
                sqlx::query(
                    "INSERT INTO provider_businesses(id, name, slug, website_url) VALUES($1, $2, $3, $4)",
                )
                .bind(id)
                .bind(input.preset_name.trim())
                .bind(&slug)
                .bind(input.preset_website.trim())
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO provider_audit_events(provider_id, action, resource_id) \
                     VALUES($1, 'provider_created', $1)",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
                id
            }
        };

        sqlx::query(
            "INSERT INTO provider_integration_settings(provider_id, integration_type, revision) \
             VALUES($1, $2, 1) \
             ON CONFLICT (provider_id) DO NOTHING",
        )
        .bind(provider_id)
        .bind(&input.preset_id)
        .execute(&mut *tx)
        .await?;

        let key_ordinal = next_key_ordinal_in_tx(&mut tx, Some(provider_id)).await?;
        let internal_name =
            unique_vendor_name_in_tx(&mut tx, &input.preset_name, key_ordinal).await?;

        let exhausted = !input.verified && !input.unverified_open_catalog && attempt_count >= MAX_CREDENTIAL_JOB_ATTEMPTS;
        let verification_status = if input.verified {
            "verified"
        } else if input.unverified_open_catalog {
            "unverified"
        } else {
            "transient_error"
        };
        let pending_operation: Option<&str> = if input.verified || input.unverified_open_catalog || exhausted {
            None
        } else {
            Some("connect")
        };
        let error_code_out = if input.verified || input.unverified_open_catalog {
            None
        } else if exhausted {
            Some(RETRY_EXHAUSTED_ERROR_CODE)
        } else {
            input.transient_error_code.as_deref()
        };
        let error_msg_out = if input.verified || input.unverified_open_catalog {
            None
        } else if exhausted {
            Some(RETRY_EXHAUSTED_CONNECT_MESSAGE)
        } else {
            input.transient_error_message.as_deref()
        };
        let schedule_next = !input.verified && !input.unverified_open_catalog && !exhausted;
        let retry_secs = input.retry_after_seconds.unwrap_or(60).clamp(15, 900) as f64;

        sqlx::query(
            "INSERT INTO vendors(\
                id, name, adapter, api_base, enabled, credential_ciphertext,\
                key_ordinal, credential_hint, credential_fingerprint,\
                credential_effective_revision, credential_rotated_at,\
                verification_status, verification_started_at, last_verified_at,\
                last_verification_error_code, last_verification_error, next_verification_at,\
                pending_operation, pending_started_at, pending_error_code, pending_error, pending_next_check_at\
             ) VALUES(\
                $1, $2, $3, $4, $5, $6,\
                $7, $8, $9,\
                1, now(),\
                $10, now(), CASE WHEN $11 THEN now() ELSE NULL END,\
                $16, $12, CASE WHEN $13 THEN now() + ($14 * interval '1 second') ELSE NULL END,\
                $15, CASE WHEN $13 THEN now() ELSE NULL END,\
                CASE WHEN $13 THEN $16 ELSE NULL END,\
                CASE WHEN $13 THEN $12 ELSE NULL END,\
                CASE WHEN $13 THEN now() + ($14 * interval '1 second') ELSE NULL END\
             )",
        )
        .bind(input.vendor_id)
        .bind(&internal_name)
        .bind(&input.adapter)
        .bind(&input.api_base)
        .bind(input.verified)
        .bind(&input.credential_ciphertext)
        .bind(key_ordinal)
        .bind(input.credential_hint.as_deref())
        .bind(&input.credential_fingerprint)
        .bind(verification_status)
        .bind(input.verified)
        .bind(error_msg_out)
        .bind(schedule_next)
        .bind(retry_secs)
        .bind(pending_operation)
        .bind(error_code_out)
        .execute(&mut *tx)
        .await?;

        record_credential_version_created_in_tx(
            &mut tx,
            input.vendor_id,
            input.credential_hint.as_deref(),
        )
        .await?;

        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
             VALUES($1, NULL, 'vendor_created', 1)",
        )
        .bind(input.vendor_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id, provider_id) VALUES($1, $2)")
            .bind(input.vendor_id)
            .bind(provider_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
             VALUES($1, NULL, 'supplier_associated', 1)",
        )
        .bind(input.vendor_id)
        .execute(&mut *tx)
        .await?;

        if let Some(owner) = input.personal_owner {
            sqlx::query(
                "INSERT INTO personal_vendor_ownership(vendor_id, organization_id, access_scope) \
                 VALUES($1, $2, $3)",
            )
            .bind(input.vendor_id)
            .bind(owner)
            .bind(input.access_scope.as_str())
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
                 VALUES($1, NULL, 'personal_owner_assigned', 1)",
            )
            .bind(input.vendor_id)
            .execute(&mut *tx)
            .await?;
        }

        let job_status = if input.verified {
            "succeeded"
        } else if exhausted {
            "failed"
        } else {
            "transient_error"
        };
        let job_stage = if input.verified {
            "completed"
        } else {
            "verify_credential"
        };
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET vendor_id = $2, \
                 provider_id = $3, \
                 expected_vendor_revision = 1, \
                 candidate_ciphertext = NULL, \
                 candidate_fingerprint = $4, \
                 status = $5, \
                 stage = $6, \
                 last_error_code = $7, \
                 last_error = $8, \
                 next_attempt_at = CASE WHEN $9 THEN now() + ($10 * interval '1 second') ELSE NULL END, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = CASE WHEN $9 THEN NULL ELSE now() END, \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(provider_id)
        .bind(&input.credential_fingerprint)
        .bind(job_status)
        .bind(job_stage)
        .bind(error_code_out)
        .bind(error_msg_out)
        .bind(schedule_next)
        .bind(retry_secs)
        .execute(&mut *tx)
        .await?;

        let vendor_json = vendor_detail_json_in_tx(&mut tx, input.vendor_id)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(tx).await?;
        Ok(PresetConnectCommit::Created {
            vendor: vendor_json,
            job_id: input.job_id,
            provider_id,
        })
    }

    /// Begin a safe replace operation: verifies revision, checks saved AND ANY
    /// unfinished reservation (including expired `'running'` leases, across both
    /// `connect` and `replace`), reclaims an expired matching replace job in
    /// place or inserts the unique reservation with revision-bound AEAD candidate,
    /// WITHOUT modifying the live key or enabled state.
    pub async fn begin_replace_job(
        &self,
        input: ReplaceBeginInput,
    ) -> Result<ReplaceBeginOutcome, StoreError> {
        if input.candidate_fingerprint.len() != 32 || input.candidate_ciphertext.len() < 30 {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_route_write().await?;
        exhaust_expired_jobs_in_tx(&mut tx).await?;

        // 1. Reconcile idempotent retries before duplicating work.
        if let Some(idem) = input.idempotency_key.as_deref() {
            let existing: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM provider_credential_jobs \
                 WHERE request_scope_key = $1 AND operation = 'replace' AND idempotency_key = $2 \
                 LIMIT 1",
            )
            .bind(&input.request_scope_key)
            .bind(idem)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(job_id) = existing
                && let (Some(vendor), Some(job)) = (
                    vendor_detail_json_in_tx(&mut tx, input.vendor_id).await?,
                    job_json_in_tx(&mut tx, job_id).await?,
                )
            {
                self.commit_route_write(tx).await?;
                return Ok(ReplaceBeginOutcome::Idempotent { vendor, job });
            }
        }

        // 2. Check target vendor and revision fence.
        let current: Option<(i64, Option<Uuid>)> = sqlx::query_as(
            "SELECT v.revision, o.provider_id \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             WHERE v.id = $1 FOR UPDATE OF v",
        )
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((current_revision, provider_id)) = current else {
            return Err(StoreError::Conflict);
        };
        if current_revision != input.expected_revision {
            return Err(StoreError::Conflict);
        }

        // 3. Check saved credentials (catches same-key rotation AND collision with
        //    any active/paused key in the same scope before any probe).
        let duplicate_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
             ORDER BY (id = $2) DESC, enabled DESC, created_at, id \
             LIMIT 1",
        )
        .bind(&input.candidate_fingerprint)
        .bind(input.vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(dup_id) = duplicate_id
            && let Some(vendor) = vendor_detail_json_in_tx(&mut tx, dup_id).await?
        {
            self.commit_route_write(tx).await?;
            return Ok(ReplaceBeginOutcome::Duplicate { vendor });
        }

        // 4. Inspect ANY unfinished job reserving the same scoped fingerprint
        //    (across connect AND replace, including expired `'running'` leases!).
        let unfinished: Option<UnfinishedReservationRow> = sqlx::query_as(
            "SELECT id, vendor_id, provider_id, preset_id, api_base, access_scope, \
                    personal_organization_id, operation, stage, \
                    expected_vendor_revision, attempt_count, \
                    ( \
                        (status = 'running' AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                        OR (status IN ('queued', 'transient_error') AND (next_attempt_at IS NULL OR next_attempt_at <= now()) AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                    ) AS lease_expired_or_due \
             FROM provider_credential_jobs \
             WHERE candidate_fingerprint = $1 \
               AND status IN ('queued', 'running', 'transient_error') \
             FOR UPDATE \
             LIMIT 1",
        )
        .bind(&input.candidate_fingerprint)
        .fetch_optional(&mut *tx)
        .await?;

        let lease_secs = input.lease_seconds.clamp(30, 300) as f64;
        if let Some(existing) = unfinished {
            let same_replace_target = existing.operation == "replace"
                && existing.vendor_id == Some(input.vendor_id)
                && existing.expected_vendor_revision == Some(input.expected_revision);

            if same_replace_target
                && existing.lease_expired_or_due
                && existing.attempt_count < MAX_CREDENTIAL_JOB_ATTEMPTS
            {
                let new_gen: i64 = sqlx::query_scalar(
                    "UPDATE provider_credential_jobs \
                     SET status = 'running', \
                         attempt_count = attempt_count + 1, \
                         lease_owner = $2, \
                         lease_expires_at = now() + ($3 * interval '1 second'), \
                         lease_generation = lease_generation + 1, \
                         next_attempt_at = NULL, \
                         updated_at = now() \
                     WHERE id = $1 \
                     RETURNING lease_generation",
                )
                .bind(existing.id)
                .bind(&input.lease_owner)
                .bind(lease_secs)
                .fetch_one(&mut *tx)
                .await?;
                let vendor = vendor_detail_json_in_tx(&mut tx, input.vendor_id)
                    .await?
                    .ok_or(StoreError::Conflict)?;
                self.commit_route_write(tx).await?;
                return Ok(ReplaceBeginOutcome::Started {
                    job_id: existing.id,
                    lease_generation: new_gen,
                    vendor,
                    reclaimed: true,
                    stage: existing.stage,
                });
            }

            if let Some(job) = job_json_in_tx(&mut tx, existing.id).await? {
                let vendor = match existing.vendor_id {
                    Some(vid) => vendor_detail_json_in_tx(&mut tx, vid).await?,
                    None => None,
                };
                self.commit_route_write(tx).await?;
                return Ok(ReplaceBeginOutcome::InProgress { job, vendor });
            }
        }

        // 5. Supersede any older open jobs on this vendor (erases their candidate).
        cancel_open_credential_jobs_in_tx(&mut tx, input.vendor_id).await?;

        // 6. Persist durable leased job with revision-bound encrypted candidate.
        sqlx::query(
            "INSERT INTO provider_credential_jobs(\
                id, request_scope_key, vendor_id, provider_id, operation, idempotency_key,\
                expected_vendor_revision, candidate_ciphertext, candidate_hint, candidate_fingerprint,\
                status, stage, attempt_count, lease_owner, lease_expires_at, lease_generation, started_at\
             ) VALUES(\
                $1, $2, $3, $4, 'replace', $5,\
                $6, $7, $8, $9,\
                'running', 'verify_credential', 1, $10, now() + ($11 * interval '1 second'), 1, now()\
             )",
        )
        .bind(input.job_id)
        .bind(&input.request_scope_key)
        .bind(input.vendor_id)
        .bind(provider_id)
        .bind(input.idempotency_key.as_deref())
        .bind(input.expected_revision)
        .bind(&input.candidate_ciphertext)
        .bind(input.candidate_hint.as_deref())
        .bind(&input.candidate_fingerprint)
        .bind(&input.lease_owner)
        .bind(lease_secs)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendors \
             SET pending_operation = 'replace', \
                 pending_started_at = now(), \
                 pending_error_code = NULL, \
                 pending_error = NULL, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2",
        )
        .bind(input.vendor_id)
        .bind(input.expected_revision)
        .execute(&mut *tx)
        .await?;

        let vendor = vendor_detail_json_in_tx(&mut tx, input.vendor_id)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(tx).await?;
        Ok(ReplaceBeginOutcome::Started {
            job_id: input.job_id,
            lease_generation: 1,
            vendor,
            reclaimed: false,
            stage: "verify_credential".to_owned(),
        })
    }

    /// Reconcile a reclaimed `replace` job before running any external probe:
    /// if the vendor moved to a newer revision or the candidate was already
    /// committed, close the job cleanly without touching upstream.
    pub async fn reconcile_replace_job_before_probe(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        candidate_fingerprint: &[u8],
    ) -> Result<Option<ReplaceSwapOutcome>, StoreError> {
        let mut tx = self.begin_route_write().await?;
        let current: Option<(i64, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT revision, credential_fingerprint FROM vendors WHERE id = $1 FOR UPDATE",
        )
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((current_revision, current_fp)) = current else {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1 AND lease_generation = $2",
            )
            .bind(job_id)
            .bind(expected_lease_generation)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(Some(ReplaceSwapOutcome::StaleRevision));
        };
        if current_fp.as_deref() == Some(candidate_fingerprint) {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'succeeded', stage = 'completed', candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1 AND lease_generation = $2",
            )
            .bind(job_id)
            .bind(expected_lease_generation)
            .execute(&mut *tx)
            .await?;
            let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id)
                .await?
                .ok_or(StoreError::Conflict)?;
            self.commit_route_write(tx).await?;
            return Ok(Some(ReplaceSwapOutcome::Replaced {
                vendor,
                reauthorized_offers: 0,
            }));
        }
        if current_revision != expected_revision {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1 AND lease_generation = $2",
            )
            .bind(job_id)
            .bind(expected_lease_generation)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(Some(ReplaceSwapOutcome::StaleRevision));
        }
        self.commit_route_write(tx).await?;
        Ok(None)
    }

    /// Record definitive candidate denial during replace (fenced by lease_generation).
    pub async fn fail_replace_job_definitive(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        error_code: &str,
        sanitized_error: &str,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'failed', \
                 candidate_ciphertext = NULL, \
                 last_error_code = $2, \
                 last_error = $3, \
                 next_attempt_at = NULL, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = now(), \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendors \
             SET pending_operation = NULL, \
                 pending_started_at = NULL, \
                 pending_error_code = NULL, \
                 pending_error = NULL, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2 AND pending_operation = 'replace'",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .execute(&mut *tx)
        .await?;

        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Defer a replace job after a transient upstream failure (fenced by lease_generation).
    /// Explicitly exhausts to `'failed'` once `attempt_count >= MAX_CREDENTIAL_JOB_ATTEMPTS`,
    /// preserving the active key and service state uninterrupted.
    #[allow(clippy::too_many_arguments)]
    pub async fn defer_replace_job_transient(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        error_code: &str,
        sanitized_error: &str,
        retry_after_seconds: i64,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64, i32)> = sqlx::query_as(
            "SELECT status, lease_generation, attempt_count \
             FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen, attempt_count)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        if attempt_count >= MAX_CREDENTIAL_JOB_ATTEMPTS {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'failed', \
                     candidate_ciphertext = NULL, \
                     last_error_code = $2, \
                     last_error = $3, \
                     next_attempt_at = NULL, \
                     lease_owner = NULL, \
                     lease_expires_at = NULL, \
                     finished_at = now(), \
                     updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .bind(RETRY_EXHAUSTED_ERROR_CODE)
            .bind(RETRY_EXHAUSTED_REPLACE_MESSAGE)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendors \
                 SET pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = $3, \
                     pending_error = $4, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2 AND pending_operation = 'replace'",
            )
            .bind(vendor_id)
            .bind(expected_revision)
            .bind(RETRY_EXHAUSTED_ERROR_CODE)
            .bind(RETRY_EXHAUSTED_REPLACE_MESSAGE)
            .execute(&mut *tx)
            .await?;
            let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
            crate::commit_tx(tx).await?;
            return Ok(vendor);
        }

        let secs = retry_after_seconds.clamp(15, 900) as f64;
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'transient_error', \
                 last_error_code = $2, \
                 last_error = $3, \
                 next_attempt_at = now() + ($4 * interval '1 second'), \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(error_code)
        .bind(sanitized_error)
        .bind(secs)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE vendors \
             SET pending_operation = 'replace', \
                 pending_error_code = $3, \
                 pending_error = $4, \
                 pending_next_check_at = now() + ($5 * interval '1 second') \
             WHERE id = $1 AND revision = $2",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .bind(error_code)
        .bind(sanitized_error)
        .bind(secs)
        .execute(&mut *tx)
        .await?;

        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Atomically swap a verified replacement candidate into `vendors`, strictly
    /// fenced by `(job.status, job.lease_generation, vendors.revision)`.
    /// Advances `credential_effective_revision` and archives the previous key's
    /// interval in `vendor_credential_versions` so old business traffic stays
    /// attributed to the old key and the new key begins cleanly with no usage.
    #[allow(clippy::too_many_arguments)]
    pub async fn complete_replace_job_swap(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        new_vendor_ciphertext: Vec<u8>,
        new_hint: Option<&str>,
        new_fingerprint: &[u8],
        actor: OperatorAuditActor,
    ) -> Result<ReplaceSwapOutcome, StoreError> {
        if new_fingerprint.len() != 32 {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_route_write().await?;

        let job_state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((job_status, lease_gen)) = job_state else {
            self.commit_route_write(tx).await?;
            return Ok(ReplaceSwapOutcome::Superseded);
        };
        if lease_gen != expected_lease_generation
            || !matches!(
                job_status.as_str(),
                "queued" | "running" | "transient_error"
            )
        {
            self.commit_route_write(tx).await?;
            return Ok(ReplaceSwapOutcome::Superseded);
        }

        let current: Option<(i64, bool)> =
            sqlx::query_as("SELECT revision, enabled FROM vendors WHERE id = $1 FOR UPDATE")
                .bind(vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((current_revision, current_enabled)) = current else {
            return Err(StoreError::Conflict);
        };
        if current_revision != expected_revision {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(ReplaceSwapOutcome::StaleRevision);
        }

        let duplicate_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors \
             WHERE credential_fingerprint = $1 \
               AND octet_length(credential_ciphertext) > 0 \
               AND id <> $2 \
             ORDER BY enabled DESC, created_at, id \
             LIMIT 1",
        )
        .bind(new_fingerprint)
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(dup_id) = duplicate_id
            && let Some(vendor) = vendor_detail_json_in_tx(&mut tx, dup_id).await?
        {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', candidate_ciphertext = NULL, \
                     lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendors \
                 SET pending_operation = NULL, pending_started_at = NULL, \
                     pending_error_code = NULL, pending_error = NULL, pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2",
            )
            .bind(vendor_id)
            .bind(expected_revision)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(ReplaceSwapOutcome::Duplicate { vendor });
        }

        if !verify_job_probe_evidence_in_tx(&mut tx, job_id, vendor_id, expected_revision).await? {
            self.commit_route_write(tx).await?;
            return Ok(ReplaceSwapOutcome::VerificationIncomplete);
        }

        let new_revision = expected_revision + 1;
        sqlx::query(
            "UPDATE vendors \
             SET credential_ciphertext = $1, \
                 credential_hint = $2, \
                 credential_fingerprint = $3, \
                 credential_effective_revision = $4, \
                 credential_rotated_at = now(), \
                 revision = $4, \
                 updated_at = now(), \
                 verification_status = 'verified', \
                 last_verified_at = now(), \
                 last_verification_error_code = NULL, \
                 last_verification_error = NULL, \
                 next_verification_at = NULL, \
                 pending_operation = NULL, \
                 pending_started_at = NULL, \
                 pending_error_code = NULL, \
                 pending_error = NULL, \
                 pending_next_check_at = NULL \
             WHERE id = $5 AND revision = $6",
        )
        .bind(&new_vendor_ciphertext)
        .bind(new_hint)
        .bind(new_fingerprint)
        .bind(new_revision)
        .bind(vendor_id)
        .bind(expected_revision)
        .execute(&mut *tx)
        .await?;

        record_credential_version_rotated_in_tx(
            &mut tx,
            vendor_id,
            expected_revision,
            new_revision,
            new_hint,
        )
        .await?;

        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
             VALUES($1, NULL, 'vendor_updated', $2)",
        )
        .bind(vendor_id)
        .bind(new_revision)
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
        // Clear any stale cooldown/isolation state and retire open incidents from
        // the superseded credential revision (AG1 .95 / 259 / X1 .81).
        sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1")
            .bind(vendor_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE vendor_cooldowns \
             SET cooldown_until = NULL, requires_recovery_evidence = FALSE, \
                 isolated_credential_revision = NULL, isolation_cause = NULL, isolated_at = NULL \
             WHERE vendor_id = $1",
        )
        .bind(vendor_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE connection_incidents \
             SET resolved_at = clock_timestamp(), \
                 resolved_by_credential_revision = $2, \
                 resolution_kind = 'credential_replaced' \
             WHERE vendor_id = $1 \
               AND resolved_at IS NULL \
               AND (credential_version IS NULL OR credential_version < $2)",
        )
        .bind(vendor_id)
        .bind(new_revision)
        .execute(&mut *tx)
        .await?;

        let reauthorized_offers = if current_enabled {
            reauthorize_active_offers_in_tx(&mut tx, vendor_id, actor).await?
        } else {
            0
        };

        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'succeeded', \
                 stage = 'completed', \
                 candidate_ciphertext = NULL, \
                 last_error_code = NULL, \
                 last_error = NULL, \
                 next_attempt_at = NULL, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = now(), \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .execute(&mut *tx)
        .await?;

        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(tx).await?;
        Ok(ReplaceSwapOutcome::Replaced {
            vendor,
            reauthorized_offers,
        })
    }

    /// Compute real live impact before pausing a credential inside any transaction,
    /// evaluating per-model routing eligibility, key-level health exclusions,
    /// active cooldowns, verification state, and commercial offer availability.
    async fn vendor_pause_impact_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        #[derive(FromRow)]
        struct Target {
            id: Uuid,
            name: String,
            adapter: String,
            api_base: String,
            enabled: bool,
            revision: i64,
            key_ordinal: Option<i32>,
            credential_hint: Option<String>,
            provider_id: Option<Uuid>,
            personal_organization_id: Option<Uuid>,
            access_scope: Option<String>,
        }
        let target: Option<Target> = sqlx::query_as(
            r#"SELECT v.id, v.name, v.adapter, v.api_base, v.enabled, v.revision,
                      v.key_ordinal,
                      CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN v.credential_hint ELSE NULL END AS credential_hint,
                      o.provider_id,
                      po.organization_id AS personal_organization_id,
                      po.access_scope
               FROM vendors v
               LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id
               LEFT JOIN personal_vendor_ownership po ON po.vendor_id = v.id
               WHERE v.id = $1"#,
        )
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(target) = target else {
            return Ok(None);
        };

        // Only sibling keys that are enabled, non-failed, and NOT cooling down
        // can potentially take over models (per-model health is checked below!).
        #[derive(FromRow)]
        struct Sibling {
            id: Uuid,
            key_ordinal: Option<i32>,
            credential_hint: Option<String>,
        }
        let healthy_siblings: Vec<Sibling> = if let Some(provider_id) = target.provider_id {
            sqlx::query_as(
                r#"SELECT sib.id, sib.key_ordinal, sib.credential_hint
                   FROM vendors sib
                   JOIN vendor_supplier_ownership own ON own.vendor_id = sib.id
                   LEFT JOIN personal_vendor_ownership po ON po.vendor_id = sib.id
                   WHERE own.provider_id = $1
                     AND sib.id <> $2
                     AND sib.enabled = TRUE
                     AND octet_length(sib.credential_ciphertext) > 0
                     AND sib.verification_status NOT IN ('failed', 'transient_error')
                     AND sib.adapter = $3
                     AND rtrim(sib.api_base, '/') = rtrim($4, '/')
                     AND po.organization_id IS NOT DISTINCT FROM $5
                     AND po.access_scope IS NOT DISTINCT FROM $6
                     AND NOT niu_vendor_cooldown_active(sib.id)
                   ORDER BY sib.key_ordinal NULLS LAST, sib.created_at, sib.id"#,
            )
            .bind(provider_id)
            .bind(target.id)
            .bind(&target.adapter)
            .bind(&target.api_base)
            .bind(target.personal_organization_id)
            .bind(target.access_scope.as_deref())
            .fetch_all(&mut **tx)
            .await?
        } else {
            Vec::new()
        };

        // Per-model real routing eligibility: evaluate sibling key eligibility
        // (including per-model health and cooldown) AND pool alternative real
        // routing/offer/scope eligibility individually for EVERY model!
        #[derive(FromRow)]
        struct ImpactedModel {
            alias: String,
            display_id: String,
            has_eligible_sibling: bool,
            has_eligible_pool_alternative: bool,
            alternative_provider_name: Option<String>,
        }
        let models: Vec<ImpactedModel> = sqlx::query_as(
            r#"SELECT m.alias,
                      COALESCE(
                          CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                                AND NOT (m.capabilities ? 'video_schema')
                               THEN COALESCE(
                                   niu_public_model_id(v.api_base, m.upstream_model),
                                   m.canonical_model_id,
                                   (
                                       SELECT mrp.alias
                                       FROM model_route_pools mrp
                                       WHERE mrp.provider_managed
                                         AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
                                       LIMIT 1
                                   )
                               ) END,
                          m.alias
                      ) AS display_id,
                      EXISTS (
                          SELECT 1
                          FROM vendors sib
                          WHERE sib.id <> $1
                            AND sib.enabled = TRUE
                            AND octet_length(sib.credential_ciphertext) > 0
                            AND sib.verification_status NOT IN ('failed', 'transient_error')
                            AND niu_vendor_serves_model(sib.id, m.alias)
                            AND NOT niu_vendor_cooldown_active(sib.id)
                            AND NOT niu_vendor_model_health_unhealthy(sib.id, m.alias)
                      ) AS has_eligible_sibling,
                      EXISTS (
                          SELECT 1
                          FROM model_route_pools p
                          CROSS JOIN LATERAL jsonb_array_elements(p.candidates) AS cand
                          JOIN vendor_models alt_m ON alt_m.alias = cand->>'alias'
                          JOIN vendors alt_v ON alt_v.id = alt_m.vendor_id
                          LEFT JOIN personal_vendor_ownership alt_po ON alt_po.vendor_id = alt_v.id
                          WHERE p.enabled = TRUE
                            AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
                            AND (cand->>'alias') <> m.alias
                            AND COALESCE((cand->>'enabled')::boolean, true)
                            AND alt_m.enabled = TRUE
                            AND alt_po.organization_id IS NOT DISTINCT FROM $2
                            AND alt_po.access_scope IS NOT DISTINCT FROM $3
                            AND (
                                $2 IS NOT NULL
                                OR (
                                    niu_supplier_model_route_available(alt_m.alias)
                                    AND EXISTS (
                                        SELECT 1 FROM provider_offers alt_o
                                        JOIN provider_offer_revisions alt_r ON alt_r.id = alt_o.current_revision
                                        WHERE alt_o.model_alias = alt_m.alias
                                          AND alt_o.vendor_id = alt_m.vendor_id
                                          AND alt_o.active = TRUE
                                          AND alt_o.current_revision IS NOT NULL
                                          AND niu_offer_qualification_current(alt_o.provider_id, alt_o.id, alt_o.current_revision)
                                          AND (
                                              NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton)
                                              OR EXISTS (SELECT 1 FROM platform_currency pc WHERE pc.singleton AND pc.currency = alt_r.currency)
                                          )
                                    )
                                )
                            )
                            AND EXISTS (
                                SELECT 1
                                FROM vendors srv
                                WHERE srv.id <> $1
                                  AND srv.enabled = TRUE
                                  AND octet_length(srv.credential_ciphertext) > 0
                                  AND srv.verification_status NOT IN ('failed', 'transient_error')
                                  AND niu_vendor_serves_model(srv.id, alt_m.alias)
                                  AND NOT niu_vendor_cooldown_active(srv.id)
                                  AND NOT niu_vendor_model_health_unhealthy(srv.id, alt_m.alias)
                            )
                      ) AS has_eligible_pool_alternative,
                      (
                          SELECT alt_pb.name
                          FROM model_route_pools p
                          CROSS JOIN LATERAL jsonb_array_elements(p.candidates) AS cand
                          JOIN vendor_models alt_m ON alt_m.alias = cand->>'alias'
                          JOIN vendors alt_v ON alt_v.id = alt_m.vendor_id
                          JOIN vendor_supplier_ownership alt_own ON alt_own.vendor_id = alt_v.id
                          JOIN provider_businesses alt_pb ON alt_pb.id = alt_own.provider_id AND alt_pb.deleted_at IS NULL
                          WHERE p.enabled = TRUE
                            AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
                            AND (cand->>'alias') <> m.alias
                            AND COALESCE((cand->>'enabled')::boolean, true)
                            AND alt_m.enabled = TRUE
                            AND alt_v.id <> $1
                            AND alt_v.enabled = TRUE
                            AND octet_length(alt_v.credential_ciphertext) > 0
                          ORDER BY alt_pb.name ASC
                          LIMIT 1
                      ) AS alternative_provider_name
               FROM vendor_models m
               JOIN vendors v ON v.id = m.vendor_id
               WHERE m.enabled = TRUE
                 AND niu_vendor_serves_model($1, m.alias)
                 AND (
                     EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                     OR EXISTS (
                         SELECT 1 FROM provider_offers o
                         WHERE o.model_alias = m.alias AND o.vendor_id = m.vendor_id
                           AND o.active = TRUE AND o.current_revision IS NOT NULL
                     )
                 )
               ORDER BY display_id, m.alias"#,
        )
        .bind(target.id)
        .bind(target.personal_organization_id)
        .bind(target.access_scope.as_deref())
        .fetch_all(&mut **tx)
        .await?;

        let mut taken_over_models = Vec::new();
        let mut interrupted_models = Vec::new();
        let mut seen_display = std::collections::BTreeSet::new();
        for model in models {
            if !seen_display.insert(model.display_id.clone()) {
                continue;
            }
            if model.has_eligible_sibling {
                taken_over_models.push(json!({
                    "alias": model.alias,
                    "model_id": model.display_id,
                    "takeover_source": "sibling_key"
                }));
            } else if model.has_eligible_pool_alternative {
                taken_over_models.push(json!({
                    "alias": model.alias,
                    "model_id": model.display_id,
                    "takeover_source": "alternative_provider",
                    "expected_takeover_provider": model.alternative_provider_name
                }));
            } else {
                interrupted_models.push(json!({
                    "alias": model.alias,
                    "model_id": model.display_id
                }));
            }
        }

        let takeover_keys: Vec<Value> = healthy_siblings
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "key_ordinal": s.key_ordinal,
                    "credential_hint": s.credential_hint
                })
            })
            .collect();

        let automatic_takeover = !taken_over_models.is_empty() && interrupted_models.is_empty();

        Ok(Some(json!({
            "connection_id": target.id,
            "name": target.name,
            "key_ordinal": target.key_ordinal,
            "credential_hint": target.credential_hint,
            "enabled": target.enabled,
            "revision": target.revision,
            "remaining_active_keys": healthy_siblings.len(),
            "automatic_takeover": automatic_takeover,
            "has_interruption": !interrupted_models.is_empty(),
            "automatic_takeover_keys": takeover_keys,
            "taken_over_models": taken_over_models,
            "interrupted_models": interrupted_models,
            "total_impacted_models": taken_over_models.len() + interrupted_models.len()
        })))
    }

    /// Compute real live impact before pausing a credential: per-model real
    /// routing eligibility, key-level health/cooldown evidence, and automatic
    /// takeover coverage.
    pub async fn vendor_pause_impact(&self, id: Uuid) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let impact = Self::vendor_pause_impact_in_tx(&mut tx, id).await?;
        tx.commit().await?;
        Ok(impact)
    }

    /// List models served by this vendor that recover/become active when resumed.
    pub async fn vendor_served_model_ids(&self, id: Uuid) -> Result<Vec<String>, StoreError> {
        let rows: Vec<String> = sqlx::query_scalar(
            r#"SELECT DISTINCT COALESCE(
                   CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                         AND NOT (m.capabilities ? 'video_schema')
                        THEN COALESCE(
                            niu_public_model_id(v.api_base, m.upstream_model),
                            m.canonical_model_id,
                            (
                                SELECT mrp.alias
                                FROM model_route_pools mrp
                                WHERE mrp.provider_managed
                                  AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
                                LIMIT 1
                            )
                        ) END,
                   m.alias
               ) AS display_id
               FROM vendor_models m
               JOIN vendors v ON v.id = m.vendor_id
               WHERE m.enabled = TRUE
                 AND niu_vendor_serves_model($1, m.alias)
                 AND (
                     EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                     OR EXISTS (
                         SELECT 1 FROM provider_offers o
                         WHERE o.model_alias = m.alias AND o.vendor_id = m.vendor_id
                           AND o.active = TRUE AND o.current_revision IS NOT NULL
                     )
                 )
               ORDER BY display_id"#,
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// List exact active models served by this vendor along with their route
    /// revision, commercial offer/qualification bindings, and rates so
    /// replacement and resume bind every execution probe to credential
    /// generation, route, and qualification, and enforce internal spend caps.
    pub async fn vendor_active_models_for_verification(
        &self,
        id: Uuid,
    ) -> Result<Vec<ActiveModelVerificationTarget>, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let targets = vendor_active_models_for_verification_in_tx(&mut tx, id).await?;
        tx.commit().await?;
        Ok(targets)
    }

    /// Check whether a job has ANY unresolved `'may_have_executed'` execution
    /// probe so recovery reconciles BEFORE touching upstream again.
    pub async fn has_uncertain_credential_job_probes(
        &self,
        job_id: Uuid,
    ) -> Result<bool, StoreError> {
        let uncertain: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 FROM provider_credential_job_probes \
                 WHERE job_id = $1 AND execution_state = 'may_have_executed' \
             )",
        )
        .bind(job_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(uncertain)
    }

    /// Reserve a durable per-model execution probe intent (`'not_sent'`) BEFORE
    /// any network call, verifying job lease, vendor revision, route/offer
    /// qualification bindings, prior probe status, and total job/window spend
    /// caps. Refuses blind resend whenever a prior probe is `'may_have_executed'`.
    pub async fn prepare_credential_job_model_probe(
        &self,
        input: &ModelProbePrepareInput<'_>,
    ) -> Result<ProbeReservation, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let job_state: Option<(String, i64, Option<Uuid>, Option<i64>)> = sqlx::query_as(
            "SELECT status, lease_generation, vendor_id, expected_vendor_revision \
             FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(input.job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen, job_vendor_id, job_expected_rev)) = job_state else {
            crate::commit_tx(tx).await?;
            return Ok(ProbeReservation::StaleOrSuperseded);
        };
        if status != "running"
            || lease_gen != input.expected_lease_generation
            || job_vendor_id != Some(input.vendor_id)
            || job_expected_rev != Some(input.expected_vendor_revision)
        {
            crate::commit_tx(tx).await?;
            return Ok(ProbeReservation::StaleOrSuperseded);
        }

        let current_vendor_rev: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id = $1")
                .bind(input.vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        if current_vendor_rev != Some(input.expected_vendor_revision) {
            crate::commit_tx(tx).await?;
            return Ok(ProbeReservation::StaleOrSuperseded);
        }

        #[derive(FromRow)]
        struct ExistingProbe {
            id: Uuid,
            execution_state: String,
            vendor_model_revision: i64,
            offer_id: Option<Uuid>,
            offer_revision_id: Option<Uuid>,
            qualification_review_id: Option<Uuid>,
            authorization_id: Option<Uuid>,
            error_code: Option<String>,
            error_message: Option<String>,
        }
        let existing: Option<ExistingProbe> = sqlx::query_as(
            r#"SELECT id, execution_state, vendor_model_revision,
                      offer_id, offer_revision_id, qualification_review_id, authorization_id,
                      error_code, error_message
               FROM provider_credential_job_probes
               WHERE job_id = $1 AND model_alias = $2
               FOR UPDATE"#,
        )
        .bind(input.job_id)
        .bind(&input.target.alias)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(row) = existing {
            let binding_matches = row.vendor_model_revision == input.target.vendor_model_revision
                && row.offer_id == input.target.offer_id
                && row.offer_revision_id == input.target.offer_revision_id
                && row.qualification_review_id == input.target.qualification_review_id
                && row.authorization_id == input.target.authorization_id;

            match row.execution_state.as_str() {
                "confirmed_verified" => {
                    crate::commit_tx(tx).await?;
                    if binding_matches {
                        return Ok(ProbeReservation::AlreadyVerified);
                    }
                    return Ok(ProbeReservation::StaleOrSuperseded);
                }
                "catalog_only_unprobed" => {
                    crate::commit_tx(tx).await?;
                    return Ok(ProbeReservation::AlreadyCatalogOnlyUnprobed);
                }
                "confirmed_rejected" => {
                    crate::commit_tx(tx).await?;
                    return Ok(ProbeReservation::AlreadyRejected {
                        code: row
                            .error_code
                            .unwrap_or_else(|| "credential_scope_insufficient".to_owned()),
                        message: row.error_message.unwrap_or_else(|| {
                            "The candidate key cannot invoke all active models currently served by this connection; existing key remains active.".to_owned()
                        }),
                    });
                }
                "may_have_executed" => {
                    crate::commit_tx(tx).await?;
                    return Ok(ProbeReservation::UncertainRequiresReconciliation);
                }
                "not_sent" | "confirmed_not_executed" => {
                    // Safe to reserve/retry under budget cap below.
                    let _ = row.id;
                }
                _ => {
                    crate::commit_tx(tx).await?;
                    return Ok(ProbeReservation::UncertainRequiresReconciliation);
                }
            }
        }

        // Enforce per-job currency-specific verification spend cap (including
        // all confirmed AND uncertain dispatched probes in this currency).
        // Per-batch model pacing is handled separately so jobs with >20 active
        // models continue across background turns without failing or losing progress.
        let committed_or_reserved_nanos: i64 = sqlx::query_scalar(
            r#"SELECT COALESCE(SUM(
                          CASE
                              WHEN execution_state = 'confirmed_verified' THEN settled_cost_nanos
                              WHEN execution_state IN ('may_have_executed', 'confirmed_rejected')
                                  THEN GREATEST(settled_cost_nanos, reserved_cost_nanos)
                              ELSE 0
                          END
                      ), 0)::BIGINT
               FROM provider_credential_job_probes
               WHERE job_id = $1 AND currency = $2"#,
        )
        .bind(input.job_id)
        .bind(&input.target.currency)
        .fetch_one(&mut *tx)
        .await?;

        let reserved_cost_nanos =
            estimated_probe_reserve_nanos(input.target.prompt_rate, input.target.completion_rate);
        let currency_cap = max_verification_cost_nanos_for_currency(&input.target.currency);
        if committed_or_reserved_nanos.saturating_add(reserved_cost_nanos) > currency_cap {
            crate::commit_tx(tx).await?;
            return Ok(ProbeReservation::BudgetExceeded);
        }

        let probe_id = Uuid::new_v4();
        let actual_id: Uuid = sqlx::query_scalar(
            r#"INSERT INTO provider_credential_job_probes(
                   id, job_id, vendor_id, expected_vendor_revision, candidate_fingerprint,
                   model_alias, vendor_model_revision, upstream_model,
                   provider_id, offer_id, offer_revision_id, qualification_review_id, authorization_id,
                   probe_kind, execution_state, lease_generation,
                   currency, reserved_cost_nanos
               ) VALUES(
                   $1, $2, $3, $4, $5,
                   $6, $7, $8,
                   $9, $10, $11, $12, $13,
                   $14, 'not_sent', $15,
                   $16, $17
               )
               ON CONFLICT (job_id, model_alias) DO UPDATE
               SET vendor_model_revision = EXCLUDED.vendor_model_revision,
                   upstream_model = EXCLUDED.upstream_model,
                   provider_id = EXCLUDED.provider_id,
                   offer_id = EXCLUDED.offer_id,
                   offer_revision_id = EXCLUDED.offer_revision_id,
                   qualification_review_id = EXCLUDED.qualification_review_id,
                   authorization_id = EXCLUDED.authorization_id,
                   probe_kind = EXCLUDED.probe_kind,
                   execution_state = 'not_sent',
                   lease_generation = EXCLUDED.lease_generation,
                   currency = EXCLUDED.currency,
                   reserved_cost_nanos = EXCLUDED.reserved_cost_nanos,
                   updated_at = now()
               WHERE provider_credential_job_probes.execution_state IN ('not_sent', 'confirmed_not_executed')
               RETURNING id"#,
        )
        .bind(probe_id)
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(input.expected_vendor_revision)
        .bind(input.candidate_fingerprint)
        .bind(&input.target.alias)
        .bind(input.target.vendor_model_revision)
        .bind(&input.target.upstream_model)
        .bind(input.target.provider_id)
        .bind(input.target.offer_id)
        .bind(input.target.offer_revision_id)
        .bind(input.target.qualification_review_id)
        .bind(input.target.authorization_id)
        .bind(input.probe_kind)
        .bind(input.expected_lease_generation)
        .bind(&input.target.currency)
        .bind(reserved_cost_nanos)
        .fetch_one(&mut *tx)
        .await?;

        refresh_job_probe_detail_in_tx(&mut tx, input.job_id).await?;
        crate::commit_tx(tx).await?;
        Ok(ProbeReservation::ReadyToDispatch {
            probe_id: actual_id,
            reserved_cost_nanos,
            currency: input.target.currency.clone(),
        })
    }

    /// Durably commit `'may_have_executed'` RIGHT BEFORE dispatching an
    /// upstream billable HTTP request. If the worker crashes, times out, or
    /// fails to persist the post-response outcome, recovery will see
    /// `'may_have_executed'` and refuse blind resend or blind traffic swap.
    pub async fn mark_credential_job_model_probe_dispatched(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        model_alias: &str,
    ) -> Result<bool, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let job_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 FROM provider_credential_jobs \
                 WHERE id = $1 AND status = 'running' AND lease_generation = $2 \
             )",
        )
        .bind(job_id)
        .bind(expected_lease_generation)
        .fetch_one(&mut *tx)
        .await?;
        if !job_valid {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        let res = sqlx::query(
            r#"UPDATE provider_credential_job_probes
               SET execution_state = 'may_have_executed',
                   lease_generation = $2,
                   dispatch_attempts = dispatch_attempts + 1,
                   dispatched_at = now(),
                   updated_at = now()
               WHERE job_id = $1
                 AND model_alias = $3
                 AND execution_state = 'not_sent'"#,
        )
        .bind(job_id)
        .bind(expected_lease_generation)
        .bind(model_alias)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        refresh_job_probe_detail_in_tx(&mut tx, job_id).await?;
        crate::commit_tx(tx).await?;
        Ok(true)
    }

    /// Persist the final execution outcome and internal verification accounting
    /// (`settled_cost_nanos`, `prompt_tokens`, `completion_tokens`) for one
    /// model probe, fenced by `expected_lease_generation`.
    pub async fn finalize_credential_job_model_probe(
        &self,
        input: &ModelProbeFinalizeInput<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let job_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 FROM provider_credential_jobs \
                 WHERE id = $1 AND status = 'running' AND lease_generation = $2 \
             )",
        )
        .bind(input.job_id)
        .bind(input.expected_lease_generation)
        .fetch_one(&mut *tx)
        .await?;
        if !job_valid {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        let is_terminal = matches!(
            input.execution_state,
            "confirmed_verified" | "confirmed_rejected" | "confirmed_not_executed"
        );
        let res = sqlx::query(
            r#"UPDATE provider_credential_job_probes
               SET execution_state = $3,
                   http_status = $4,
                   error_code = $5,
                   error_message = $6,
                   settled_cost_nanos = $7,
                   prompt_tokens = $8,
                   completion_tokens = $9,
                   completed_at = CASE WHEN $10 THEN now() ELSE completed_at END,
                   updated_at = now()
               WHERE job_id = $1
                 AND model_alias = $2
                 AND lease_generation = $11"#,
        )
        .bind(input.job_id)
        .bind(input.model_alias)
        .bind(input.execution_state)
        .bind(input.http_status)
        .bind(input.error_code)
        .bind(input.error_message)
        .bind(input.settled_cost_nanos.max(0))
        .bind(input.prompt_tokens.max(0))
        .bind(input.completion_tokens.max(0))
        .bind(is_terminal)
        .bind(input.expected_lease_generation)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        refresh_job_probe_detail_in_tx(&mut tx, input.job_id).await?;
        crate::commit_tx(tx).await?;
        Ok(true)
    }

    /// Record a non-executable model class (e.g. async video) honestly as
    /// `'catalog_only_unprobed'` so it is NEVER recorded as execution-verified.
    pub async fn record_credential_job_model_catalog_only(
        &self,
        input: &ModelProbePrepareInput<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let job_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 FROM provider_credential_jobs \
                 WHERE id = $1 AND status = 'running' AND lease_generation = $2 \
             )",
        )
        .bind(input.job_id)
        .bind(input.expected_lease_generation)
        .fetch_one(&mut *tx)
        .await?;
        if !job_valid {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        sqlx::query(
            r#"INSERT INTO provider_credential_job_probes(
                   id, job_id, vendor_id, expected_vendor_revision, candidate_fingerprint,
                   model_alias, vendor_model_revision, upstream_model,
                   provider_id, offer_id, offer_revision_id, qualification_review_id, authorization_id,
                   probe_kind, execution_state, lease_generation,
                   currency, reserved_cost_nanos, settled_cost_nanos, completed_at
               ) VALUES(
                   $1, $2, $3, $4, $5,
                   $6, $7, $8,
                   $9, $10, $11, $12, $13,
                   'catalog_only', 'catalog_only_unprobed', $14,
                   $15, 0, 0, now()
               )
               ON CONFLICT (job_id, model_alias) DO NOTHING"#,
        )
        .bind(Uuid::new_v4())
        .bind(input.job_id)
        .bind(input.vendor_id)
        .bind(input.expected_vendor_revision)
        .bind(input.candidate_fingerprint)
        .bind(&input.target.alias)
        .bind(input.target.vendor_model_revision)
        .bind(&input.target.upstream_model)
        .bind(input.target.provider_id)
        .bind(input.target.offer_id)
        .bind(input.target.offer_revision_id)
        .bind(input.target.qualification_review_id)
        .bind(input.target.authorization_id)
        .bind(input.expected_lease_generation)
        .bind(&input.target.currency)
        .execute(&mut *tx)
        .await?;
        refresh_job_probe_detail_in_tx(&mut tx, input.job_id).await?;
        crate::commit_tx(tx).await?;
        Ok(true)
    }

    /// Yield a multi-batch `replace` or `resume` job cleanly back to `'queued'`
    /// after completing a per-turn batch of active model probes. Preserves
    /// `candidate_ciphertext`, keeps all `confirmed_verified` probe rows, does
    /// NOT increment failure exhaustion against the job (`attempt_count = GREATEST(attempt_count - 1, 0)`),
    /// and schedules the next background batch promptly so large catalogs finish
    /// automatically without user intervention.
    pub async fn continue_credential_job_next_batch(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        delay_seconds: i64,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        let secs = delay_seconds.clamp(1, 30) as f64;
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'queued', \
                 attempt_count = GREATEST(attempt_count - 1, 0), \
                 next_attempt_at = now() + ($2 * interval '1 second'), \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(secs)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vendors \
             SET pending_next_check_at = now() + ($3 * interval '1 second') \
             WHERE id = $1 AND revision = $2",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .bind(secs)
        .execute(&mut *tx)
        .await?;
        refresh_job_probe_detail_in_tx(&mut tx, job_id).await?;
        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Hold/close a `replace` job when an execution probe has an uncertain
    /// outcome (`'may_have_executed'`) or hit the verification spend cap.
    /// Erases `candidate_ciphertext` and stops automatic retries so NO blind
    /// duplicate paid probe is ever dispatched, while preserving the active
    /// key, service state, and internal probe accounting rows intact.
    #[allow(clippy::too_many_arguments)]
    pub async fn hold_replace_job_uncertain(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        error_code: &str,
        sanitized_error: &str,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'failed', \
                 candidate_ciphertext = NULL, \
                 last_error_code = $2, \
                 last_error = $3, \
                 next_attempt_at = NULL, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = now(), \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vendors \
             SET pending_operation = NULL, \
                 pending_started_at = NULL, \
                 pending_error_code = $3, \
                 pending_error = $4, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2 AND pending_operation = 'replace'",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;
        refresh_job_probe_detail_in_tx(&mut tx, job_id).await?;
        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Hold/close a `resume` (or vendor-bound enable) job when an execution
    /// probe outcome is uncertain (`'may_have_executed'`) or hit the safety
    /// spend cap. Keeps the key paused, does NOT mark `verification_status = 'failed'`,
    /// stops blind retries, and preserves probe accounting rows.
    #[allow(clippy::too_many_arguments)]
    pub async fn hold_enable_job_uncertain(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        error_code: &str,
        sanitized_error: &str,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'failed', \
                 last_error_code = $2, \
                 last_error = $3, \
                 next_attempt_at = NULL, \
                 lease_owner = NULL, \
                 lease_expires_at = NULL, \
                 finished_at = now(), \
                 updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vendors \
             SET next_verification_at = NULL, \
                 pending_operation = NULL, \
                 pending_started_at = NULL, \
                 pending_error_code = $3, \
                 pending_error = $4, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .bind(error_code)
        .bind(sanitized_error)
        .execute(&mut *tx)
        .await?;
        refresh_job_probe_detail_in_tx(&mut tx, job_id).await?;
        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Summarize internal platform verification expenses (settled + uncertain
    /// reserved) for one vendor connection. Admin-only internal accounting;
    /// strictly separate from customer billing and business `last_used_at`.
    pub async fn provider_verification_expense_summary(
        &self,
        vendor_id: Uuid,
    ) -> Result<Value, StoreError> {
        #[derive(FromRow)]
        struct SummaryRow {
            currency: String,
            total_probes: i64,
            confirmed_verified_probes: i64,
            uncertain_probes: i64,
            catalog_only_unprobed_probes: i64,
            total_dispatches: i64,
            settled_cost_nanos: i64,
            uncertain_reserved_cost_nanos: i64,
            total_prompt_tokens: i64,
            total_completion_tokens: i64,
        }
        let rows: Vec<SummaryRow> = sqlx::query_as(
            r#"SELECT currency,
                      COUNT(*)::BIGINT AS total_probes,
                      COUNT(*) FILTER (WHERE execution_state = 'confirmed_verified')::BIGINT AS confirmed_verified_probes,
                      COUNT(*) FILTER (WHERE execution_state = 'may_have_executed')::BIGINT AS uncertain_probes,
                      COUNT(*) FILTER (WHERE execution_state = 'catalog_only_unprobed')::BIGINT AS catalog_only_unprobed_probes,
                      COALESCE(SUM(dispatch_attempts), 0)::BIGINT AS total_dispatches,
                      COALESCE(SUM(settled_cost_nanos), 0)::BIGINT AS settled_cost_nanos,
                      COALESCE(SUM(CASE WHEN execution_state = 'may_have_executed' THEN reserved_cost_nanos ELSE 0 END), 0)::BIGINT AS uncertain_reserved_cost_nanos,
                      COALESCE(SUM(prompt_tokens), 0)::BIGINT AS total_prompt_tokens,
                      COALESCE(SUM(completion_tokens), 0)::BIGINT AS total_completion_tokens
               FROM provider_credential_job_probes
               WHERE vendor_id = $1
               GROUP BY currency
               ORDER BY currency"#,
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;
        let by_currency: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "currency": r.currency,
                    "total_probes": r.total_probes,
                    "confirmed_verified_probes": r.confirmed_verified_probes,
                    "uncertain_probes": r.uncertain_probes,
                    "catalog_only_unprobed_probes": r.catalog_only_unprobed_probes,
                    "total_dispatches": r.total_dispatches,
                    "settled_cost_nanos": r.settled_cost_nanos,
                    "uncertain_reserved_cost_nanos": r.uncertain_reserved_cost_nanos,
                    "total_prompt_tokens": r.total_prompt_tokens,
                    "total_completion_tokens": r.total_completion_tokens
                })
            })
            .collect();
        Ok(json!({
            "vendor_id": vendor_id,
            "by_currency": by_currency
        }))
    }

    /// Pause one credential atomically under the serialized route-write lock.
    /// Re-verifies real per-model live impact BEFORE mutating so concurrent
    /// pauses or sibling failures cannot silently cause an unauthorized outage.
    /// Cancels any open replace/resume jobs and erases pending candidates.
    pub async fn pause_vendor_atomic(
        &self,
        id: Uuid,
        expected_revision: i64,
        allow_interruption: Option<bool>,
        confirmed_interrupted_models: Option<&[String]>,
    ) -> Result<PauseVendorOutcome, StoreError> {
        let mut tx = self.begin_route_write().await?;
        let current: Option<(i64, bool)> =
            sqlx::query_as("SELECT revision, enabled FROM vendors WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((current_revision, current_enabled)) = current else {
            return Err(StoreError::Conflict);
        };
        if current_revision != expected_revision {
            return Err(StoreError::Conflict);
        }

        // Re-check live per-model impact under the global route-write lock!
        if current_enabled
            && (allow_interruption.is_some() || confirmed_interrupted_models.is_some())
            && let Some(live_impact) = Self::vendor_pause_impact_in_tx(&mut tx, id).await?
        {
            let live_interrupted: std::collections::BTreeSet<String> = live_impact
                .get("interrupted_models")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("model_id").and_then(Value::as_str))
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();

            let blocked_by_flag = allow_interruption == Some(false) && !live_interrupted.is_empty();
            let blocked_by_confirmed = confirmed_interrupted_models.is_some_and(|confirmed| {
                let confirmed_set: std::collections::BTreeSet<&str> =
                    confirmed.iter().map(String::as_str).collect();
                live_interrupted
                    .iter()
                    .any(|m| !confirmed_set.contains(m.as_str()))
            });
            if blocked_by_flag || blocked_by_confirmed {
                self.commit_route_write(tx).await?;
                return Ok(PauseVendorOutcome::ImpactChanged {
                    impact: live_impact,
                });
            }
        }

        cancel_open_credential_jobs_in_tx(&mut tx, id).await?;
        if current_enabled {
            sqlx::query(
                "UPDATE vendors \
                 SET enabled = FALSE, \
                     revision = revision + 1, \
                     updated_at = now(), \
                     pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = NULL, \
                     pending_error = NULL, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2",
            )
            .bind(id)
            .bind(expected_revision)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
                 VALUES($1, NULL, 'vendor_updated', $2)",
            )
            .bind(id)
            .bind(expected_revision + 1)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE vendors \
                 SET pending_operation = NULL, \
                     pending_started_at = NULL, \
                     pending_error_code = NULL, \
                     pending_error = NULL, \
                     pending_next_check_at = NULL \
                 WHERE id = $1 AND revision = $2",
            )
            .bind(id)
            .bind(expected_revision)
            .execute(&mut *tx)
            .await?;
        }
        let vendor = vendor_detail_json_in_tx(&mut tx, id)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(tx).await?;
        Ok(PauseVendorOutcome::Paused { vendor })
    }

    /// Start or reuse a leased resume revalidation job before calling upstream.
    #[allow(clippy::too_many_arguments)]
    pub async fn begin_resume_job(
        &self,
        job_id: Uuid,
        vendor_id: Uuid,
        expected_revision: i64,
        request_scope_key: &str,
        idempotency_key: Option<&str>,
        lease_owner: &str,
        lease_seconds: i64,
    ) -> Result<ResumeBeginOutcome, StoreError> {
        let mut tx = self.begin_route_write().await?;
        exhaust_expired_jobs_in_tx(&mut tx).await?;

        if let Some(idem) = idempotency_key {
            let existing: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM provider_credential_jobs \
                 WHERE request_scope_key = $1 AND operation = 'resume' AND idempotency_key = $2 \
                 LIMIT 1",
            )
            .bind(request_scope_key)
            .bind(idem)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(existing_id) = existing
                && let (Some(vendor), Some(job)) = (
                    vendor_detail_json_in_tx(&mut tx, vendor_id).await?,
                    job_json_in_tx(&mut tx, existing_id).await?,
                )
            {
                self.commit_route_write(tx).await?;
                return Ok(ResumeBeginOutcome::Idempotent { vendor, job });
            }
        }

        let current: Option<(i64, bool, Option<Uuid>)> = sqlx::query_as(
            "SELECT v.revision, octet_length(v.credential_ciphertext) > 0, o.provider_id \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             WHERE v.id = $1 FOR UPDATE OF v",
        )
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((current_revision, has_credential, provider_id)) = current else {
            return Err(StoreError::Conflict);
        };
        if current_revision != expected_revision || !has_credential {
            return Err(StoreError::Conflict);
        }

        let lease_secs = lease_seconds.clamp(30, 300) as f64;
        let existing_resume: Option<(Uuid, String, i32, bool)> = sqlx::query_as(
            "SELECT id, stage, attempt_count, \
                    ( \
                        (status = 'running' AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                        OR (status IN ('queued', 'transient_error') AND (next_attempt_at IS NULL OR next_attempt_at <= now()) AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                    ) AS lease_expired_or_due \
             FROM provider_credential_jobs \
             WHERE vendor_id = $1 \
               AND operation = 'resume' \
               AND expected_vendor_revision = $2 \
               AND status IN ('queued', 'running', 'transient_error') \
             FOR UPDATE \
             LIMIT 1",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some((existing_id, stage, attempt_count, lease_expired_or_due)) = existing_resume {
            if lease_expired_or_due && attempt_count < MAX_CREDENTIAL_JOB_ATTEMPTS {
                let new_gen: i64 = sqlx::query_scalar(
                    "UPDATE provider_credential_jobs \
                     SET status = 'running', \
                         attempt_count = attempt_count + 1, \
                         lease_owner = $2, \
                         lease_expires_at = now() + ($3 * interval '1 second'), \
                         lease_generation = lease_generation + 1, \
                         next_attempt_at = NULL, \
                         updated_at = now() \
                     WHERE id = $1 \
                     RETURNING lease_generation",
                )
                .bind(existing_id)
                .bind(lease_owner)
                .bind(lease_secs)
                .fetch_one(&mut *tx)
                .await?;
                self.commit_route_write(tx).await?;
                return Ok(ResumeBeginOutcome::Started {
                    job_id: existing_id,
                    lease_generation: new_gen,
                    reclaimed: true,
                    stage,
                });
            }
            if let (Some(vendor), Some(job)) = (
                vendor_detail_json_in_tx(&mut tx, vendor_id).await?,
                job_json_in_tx(&mut tx, existing_id).await?,
            ) {
                self.commit_route_write(tx).await?;
                return Ok(ResumeBeginOutcome::InProgress { vendor, job });
            }
        }

        cancel_open_credential_jobs_in_tx(&mut tx, vendor_id).await?;
        sqlx::query(
            "INSERT INTO provider_credential_jobs(\
                id, request_scope_key, vendor_id, provider_id, operation, idempotency_key,\
                expected_vendor_revision, status, stage, attempt_count,\
                lease_owner, lease_expires_at, lease_generation, started_at\
             ) VALUES(\
                $1, $2, $3, $4, 'resume', $5, $6, 'running', 'verify_credential', 1,\
                $7, now() + ($8 * interval '1 second'), 1, now()\
             )",
        )
        .bind(job_id)
        .bind(request_scope_key)
        .bind(vendor_id)
        .bind(provider_id)
        .bind(idempotency_key)
        .bind(expected_revision)
        .bind(lease_owner)
        .bind(lease_secs)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vendors \
             SET pending_operation = 'resume', \
                 pending_started_at = now(), \
                 pending_error_code = NULL, \
                 pending_error = NULL, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .execute(&mut *tx)
        .await?;
        self.commit_route_write(tx).await?;
        Ok(ResumeBeginOutcome::Started {
            job_id,
            lease_generation: 1,
            reclaimed: false,
            stage: "verify_credential".to_owned(),
        })
    }

    /// Complete a verified resume (or deferred connect) job by enabling the vendor,
    /// strictly fenced by `(job.status, job.lease_generation, vendors.revision)`.
    pub async fn complete_enable_job_atomic(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        actor: OperatorAuditActor,
    ) -> Result<ResumeOutcome, StoreError> {
        let mut tx = self.begin_route_write().await?;
        let state: Option<(String, i64)> = sqlx::query_as(
            "SELECT status, lease_generation FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen)) = state else {
            self.commit_route_write(tx).await?;
            return Ok(ResumeOutcome::Superseded);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            self.commit_route_write(tx).await?;
            return Ok(ResumeOutcome::Superseded);
        }
        let current_revision: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id = $1 FOR UPDATE")
                .bind(vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        if current_revision != Some(expected_revision) {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'canceled', lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .execute(&mut *tx)
            .await?;
            self.commit_route_write(tx).await?;
            return Ok(ResumeOutcome::StaleRevision);
        }
        if !verify_job_probe_evidence_in_tx(&mut tx, job_id, vendor_id, expected_revision).await? {
            self.commit_route_write(tx).await?;
            return Ok(ResumeOutcome::VerificationIncomplete);
        }
        sqlx::query(
            "UPDATE vendors \
             SET enabled = TRUE, \
                 revision = revision + 1, \
                 updated_at = now(), \
                 verification_status = 'verified', \
                 last_verified_at = now(), \
                 last_verification_error_code = NULL, \
                 last_verification_error = NULL, \
                 next_verification_at = NULL, \
                 pending_operation = NULL, \
                 pending_started_at = NULL, \
                 pending_error_code = NULL, \
                 pending_error = NULL, \
                 pending_next_check_at = NULL \
             WHERE id = $1 AND revision = $2",
        )
        .bind(vendor_id)
        .bind(expected_revision)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision) \
             VALUES($1, NULL, 'vendor_updated', $2)",
        )
        .bind(vendor_id)
        .bind(expected_revision + 1)
        .execute(&mut *tx)
        .await?;
        let reauthorized_offers =
            reauthorize_active_offers_in_tx(&mut tx, vendor_id, actor).await?;
        sqlx::query(
            "UPDATE provider_credential_jobs \
             SET status = 'succeeded', stage = 'completed', \
                 last_error_code = NULL, last_error = NULL, \
                 next_attempt_at = NULL, lease_owner = NULL, lease_expires_at = NULL, \
                 finished_at = now(), updated_at = now() \
             WHERE id = $1",
        )
        .bind(job_id)
        .execute(&mut *tx)
        .await?;
        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(tx).await?;
        Ok(ResumeOutcome::Resumed {
            vendor,
            reauthorized_offers,
        })
    }

    /// Record transient or definitive failure on a vendor-bound `connect` or `resume`
    /// job, fenced by `expected_lease_generation`. Only definitive key rejection
    /// marks `verification_status = 'failed'`; exhausted transient retries keep
    /// `verification_status = 'transient_error'` (or prior status for resume) with
    /// `next_verification_at = NULL` and factual impact wording.
    #[allow(clippy::too_many_arguments)]
    pub async fn fail_enable_job(
        &self,
        job_id: Uuid,
        expected_lease_generation: i64,
        vendor_id: Uuid,
        expected_revision: i64,
        transient: bool,
        error_code: &str,
        sanitized_error: &str,
        retry_after_seconds: i64,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let state: Option<(String, i64, i32, String)> = sqlx::query_as(
            "SELECT status, lease_generation, attempt_count, operation \
             FROM provider_credential_jobs WHERE id = $1 FOR UPDATE",
        )
        .bind(job_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((status, lease_gen, attempt_count, operation)) = state else {
            crate::commit_tx(tx).await?;
            return Ok(None);
        };
        if lease_gen != expected_lease_generation
            || !matches!(status.as_str(), "queued" | "running" | "transient_error")
        {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        let exhausted = transient && attempt_count >= MAX_CREDENTIAL_JOB_ATTEMPTS;
        let effective_transient = transient && !exhausted;
        let final_code = if exhausted {
            RETRY_EXHAUSTED_ERROR_CODE
        } else {
            error_code
        };
        let final_error = if exhausted {
            retry_exhausted_message(&operation)
        } else {
            sanitized_error
        };
        let secs = retry_after_seconds.clamp(15, 900) as f64;
        let is_invalid_key = matches!(final_code, "credential_rejected" | "credential_disabled");
        if effective_transient {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'transient_error', last_error_code = $2, last_error = $3, \
                     next_attempt_at = now() + ($4 * interval '1 second'), \
                     lease_owner = NULL, lease_expires_at = NULL, updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .bind(final_code)
            .bind(final_error)
            .bind(secs)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE vendors \
                 SET verification_status = 'transient_error', \
                     last_verification_error_code = $3, \
                     last_verification_error = $4, \
                     next_verification_at = now() + ($5 * interval '1 second'), \
                     pending_error_code = $3, \
                     pending_error = $4, \
                     pending_next_check_at = now() + ($5 * interval '1 second') \
                 WHERE id = $1 AND revision = $2",
            )
            .bind(vendor_id)
            .bind(expected_revision)
            .bind(final_code)
            .bind(final_error)
            .bind(secs)
            .execute(&mut *tx)
            .await?;
        } else if exhausted {
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'failed', last_error_code = $2, last_error = $3, \
                     next_attempt_at = NULL, lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .bind(final_code)
            .bind(final_error)
            .execute(&mut *tx)
            .await?;
            if operation == "resume" {
                sqlx::query(
                    "UPDATE vendors \
                     SET next_verification_at = NULL, \
                         pending_operation = NULL, \
                         pending_started_at = NULL, \
                         pending_error_code = $3, \
                         pending_error = $4, \
                         pending_next_check_at = NULL \
                     WHERE id = $1 AND revision = $2",
                )
                .bind(vendor_id)
                .bind(expected_revision)
                .bind(final_code)
                .bind(final_error)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query(
                    "UPDATE vendors \
                     SET verification_status = 'transient_error', \
                         last_verification_error_code = $3, \
                         last_verification_error = $4, \
                         next_verification_at = NULL, \
                         pending_operation = NULL, \
                         pending_started_at = NULL, \
                         pending_error_code = NULL, \
                         pending_error = NULL, \
                         pending_next_check_at = NULL \
                     WHERE id = $1 AND revision = $2",
                )
                .bind(vendor_id)
                .bind(expected_revision)
                .bind(final_code)
                .bind(final_error)
                .execute(&mut *tx)
                .await?;
            }
        } else {
            // Definitive non-transient rejection: ONLY mark verification_status = 'failed'
            // for explicit invalid/disabled credentials (`credential_rejected` /
            // `credential_disabled`). Regional (HTTP 451), quota, and scope rejections
            // preserve prior saved verification_status and expose exact `last_verification_error_code`
            // / `pending_error_code` without blaming or discarding the saved key!
            sqlx::query(
                "UPDATE provider_credential_jobs \
                 SET status = 'failed', last_error_code = $2, last_error = $3, \
                     next_attempt_at = NULL, lease_owner = NULL, lease_expires_at = NULL, \
                     finished_at = now(), updated_at = now() \
                 WHERE id = $1",
            )
            .bind(job_id)
            .bind(final_code)
            .bind(final_error)
            .execute(&mut *tx)
            .await?;
            if is_invalid_key {
                sqlx::query(
                    "UPDATE vendors \
                     SET verification_status = 'failed', \
                         last_verification_error_code = $3, \
                         last_verification_error = $4, \
                         next_verification_at = NULL, \
                         pending_operation = NULL, \
                         pending_started_at = NULL, \
                         pending_error_code = NULL, \
                         pending_error = NULL, \
                         pending_next_check_at = NULL \
                     WHERE id = $1 AND revision = $2",
                )
                .bind(vendor_id)
                .bind(expected_revision)
                .bind(final_code)
                .bind(final_error)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query(
                    "UPDATE vendors \
                     SET last_verification_error_code = $3, \
                         last_verification_error = $4, \
                         next_verification_at = NULL, \
                         pending_operation = NULL, \
                         pending_started_at = NULL, \
                         pending_error_code = $3, \
                         pending_error = $4, \
                         pending_next_check_at = NULL \
                     WHERE id = $1 AND revision = $2",
                )
                .bind(vendor_id)
                .bind(expected_revision)
                .bind(final_code)
                .bind(final_error)
                .execute(&mut *tx)
                .await?;
            }
        }
        let vendor = vendor_detail_json_in_tx(&mut tx, vendor_id).await?;
        crate::commit_tx(tx).await?;
        Ok(vendor)
    }

    /// Reclaim expired `'running'` leases (including confirmed first-time
    /// `connect` jobs with `vendor_id IS NULL` and AEAD `candidate_ciphertext`),
    /// explicitly exhaust jobs that reached `MAX_CREDENTIAL_JOB_ATTEMPTS`, and
    /// claim up to `limit` due jobs with a bumped monotonic `lease_generation`.
    pub async fn claim_due_credential_jobs(
        &self,
        lease_owner: &str,
        lease_seconds: i64,
        limit: i64,
    ) -> Result<Vec<ClaimedCredentialJob>, StoreError> {
        #[derive(FromRow)]
        struct Row {
            id: Uuid,
            vendor_id: Option<Uuid>,
            provider_id: Option<Uuid>,
            preset_id: Option<String>,
            adapter: Option<String>,
            api_base: Option<String>,
            access_scope: Option<String>,
            personal_organization_id: Option<Uuid>,
            operation: String,
            stage: String,
            expected_vendor_revision: Option<i64>,
            lease_generation: i64,
            candidate_ciphertext: Option<Vec<u8>>,
            candidate_hint: Option<String>,
            candidate_fingerprint: Option<Vec<u8>>,
            attempt_count: i32,
        }
        let mut tx = self.begin_bounded_recording().await?;
        exhaust_expired_jobs_in_tx(&mut tx).await?;
        let rows: Vec<Row> = sqlx::query_as(
            "WITH due AS ( \
                 SELECT id FROM provider_credential_jobs \
                 WHERE attempt_count < $4 \
                   AND ( \
                       (vendor_id IS NOT NULL AND expected_vendor_revision IS NOT NULL) \
                       OR (operation = 'connect' AND vendor_id IS NULL AND candidate_ciphertext IS NOT NULL) \
                   ) \
                   AND ( \
                       (status IN ('queued', 'transient_error') AND (next_attempt_at IS NULL OR next_attempt_at <= now()) AND (lease_expires_at IS NULL OR lease_expires_at <= now())) \
                       OR (status = 'running' AND lease_expires_at IS NOT NULL AND lease_expires_at <= now()) \
                   ) \
                 ORDER BY COALESCE(next_attempt_at, lease_expires_at, created_at), id \
                 LIMIT $1 \
                 FOR UPDATE SKIP LOCKED \
             ) \
             UPDATE provider_credential_jobs j \
             SET status = 'running', \
                 attempt_count = j.attempt_count + 1, \
                 lease_owner = $2, \
                 lease_expires_at = now() + ($3 * interval '1 second'), \
                 lease_generation = j.lease_generation + 1, \
                 next_attempt_at = NULL, \
                 updated_at = now() \
             FROM due \
             WHERE j.id = due.id \
             RETURNING j.id, j.vendor_id, j.provider_id, \
                       j.preset_id, j.adapter, j.api_base, \
                       j.access_scope, j.personal_organization_id, \
                       j.operation, j.stage, \
                       j.expected_vendor_revision, j.lease_generation, \
                       j.candidate_ciphertext, j.candidate_hint, \
                       j.candidate_fingerprint, j.attempt_count",
        )
        .bind(limit.clamp(1, 20))
        .bind(lease_owner)
        .bind(lease_seconds.clamp(30, 300) as f64)
        .bind(MAX_CREDENTIAL_JOB_ATTEMPTS)
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(rows
            .into_iter()
            .map(|r| ClaimedCredentialJob {
                id: r.id,
                vendor_id: r.vendor_id,
                provider_id: r.provider_id,
                preset_id: r.preset_id,
                adapter: r.adapter,
                api_base: r.api_base,
                access_scope: VendorAccessScope::from_ownership(
                    r.personal_organization_id,
                    r.access_scope.as_deref(),
                ),
                personal_organization_id: r.personal_organization_id,
                operation: r.operation,
                stage: r.stage,
                expected_vendor_revision: r.expected_vendor_revision,
                lease_generation: r.lease_generation,
                candidate_ciphertext: r.candidate_ciphertext,
                candidate_hint: r.candidate_hint,
                candidate_fingerprint: r.candidate_fingerprint,
                attempt_count: r.attempt_count,
            })
            .collect())
    }

    pub async fn vendor_scope_metadata(
        &self,
        id: Uuid,
    ) -> Result<
        Option<(
            VendorView,
            Option<Uuid>,
            Option<Uuid>,
            VendorAccessScope,
            String,
        )>,
        StoreError,
    > {
        #[derive(FromRow)]
        struct Row {
            id: Uuid,
            name: String,
            adapter: String,
            api_base: String,
            enabled: bool,
            revision: i64,
            has_credential: bool,
            provider_id: Option<Uuid>,
            personal_organization_id: Option<Uuid>,
            access_scope: Option<String>,
            integration_type: String,
        }
        let row: Option<Row> = sqlx::query_as(
            "SELECT v.id, v.name, v.adapter, v.api_base, v.enabled, v.revision, \
                    (octet_length(v.credential_ciphertext) > 0) AS has_credential, \
                    o.provider_id, \
                    po.organization_id AS personal_organization_id, \
                    po.access_scope, \
                    COALESCE(vis.integration_type, pis.integration_type, 'custom') AS integration_type \
             FROM vendors v \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id \
             LEFT JOIN personal_vendor_ownership po ON po.vendor_id = v.id \
             LEFT JOIN vendor_integration_settings vis ON vis.vendor_id = v.id \
             LEFT JOIN provider_integration_settings pis ON pis.provider_id = o.provider_id \
             WHERE v.id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| {
            let scope = VendorAccessScope::from_ownership(
                r.personal_organization_id,
                r.access_scope.as_deref(),
            );
            (
                VendorView {
                    id: r.id,
                    name: r.name,
                    adapter: r.adapter,
                    api_base: r.api_base,
                    enabled: r.enabled,
                    revision: r.revision,
                    has_credential: r.has_credential,
                },
                r.provider_id,
                r.personal_organization_id,
                scope,
                r.integration_type,
            )
        }))
    }
}
