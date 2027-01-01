//! Credential-local safe-failure cooldown and per-model upstream health tracking,
//! independent of dispatch rate limits.
//!
//! Recovery invariant (evidence-only):
//! - Cooldown / backoff expiry (`unhealthy_until <= now()` or `cooldown_until <= now()`)
//!   ONLY enables bounded recovery recheck; it NEVER restores `healthy` or `callable`.
//! - Recovery requires new valid execution evidence for the current credential
//!   generation and target model dispatched strictly after the latest failure
//!   (`dispatched_at > last_failure_at` / `dispatched_at > tripped_at`).
//! - Manual clear without new execution evidence is forbidden.
use crate::{Store, StoreError, TenantScope};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelHealthExclusion {
    pub status: String,
    pub http_status: Option<i32>,
    pub unhealthy_until: Option<String>,
    pub cooling_down: bool,
    pub awaiting_verification: bool,
    pub retry_after_seconds: Option<i32>,
    pub retry_after_until: Option<String>,
    pub retry_after_remaining_seconds: Option<i32>,
    pub auto_recheck_state: String,
    pub auto_recheck_blocked_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, sqlx::FromRow)]
pub struct VendorModelHealth {
    pub vendor_id: Uuid,
    pub model_alias: String,
    pub status: String,
    pub http_status: Option<i32>,
    pub consecutive_failures: i32,
    pub last_checked_at: String,
    pub last_failure_at: Option<String>,
    pub unhealthy_until: Option<String>,
    pub retry_after_seconds: Option<i32>,
    pub retry_after_until: Option<String>,
    pub retry_after_remaining_seconds: Option<i32>,
    pub active_unhealthy: bool,
    pub cooling_down: bool,
    pub awaiting_verification: bool,
    pub recovered_at: Option<String>,
    pub recovery_evidence_source: Option<String>,
    pub auto_recheck_state: String,
    pub auto_recheck_blocked_reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct VerifiedProbeRecoveryInput<'a> {
    pub vendor_id: Uuid,
    pub expected_vendor_revision: i64,
    /// Mapping verified by the dispatch or enabled by its fenced activation.
    pub expected_model_revision: i64,
    pub model_alias: &'a str,
    pub expected_upstream_model: &'a str,
    pub http_status: Option<i32>,
    pub source: &'a str,
    pub job_id: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct DueModelHealthRecheck {
    pub vendor_id: Uuid,
    pub vendor_revision: i64,
    pub active_vendor_revision: i64,
    pub model_revision: i64,
    pub adapter: String,
    pub api_base: String,
    pub model_alias: String,
    pub upstream_model: String,
    pub status: String,
    pub auto_recheck_attempts: i32,
    pub retry_after_seconds: Option<i32>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct DueVendorCooldownRecheck {
    pub vendor_id: Uuid,
    pub vendor_revision: i64,
    pub active_vendor_revision: i64,
    pub adapter: String,
    pub api_base: String,
    pub last_failure_http_status: Option<i32>,
    pub last_failure_kind: Option<String>,
    pub auto_recheck_attempts: i32,
}

/// Maximum Retry-After interval retained in PostgreSQL (`365 days`, safely fits
/// in `i32` / `u32` and `make_interval`). Values exceeding 1 hour are ALWAYS
/// respected in full so Niu never retries earlier than upstream requested.
pub const MAX_RETRY_AFTER_SECONDS: i32 = 31_536_000;
const MAX_AUTO_RECHECK_RETRY_AFTER_SECONDS: i32 = 2_592_000; // 30 days

/// Bounded recovery recheck backoff ladder: 30s -> 2m -> 10m -> 60m patrol,
/// always respecting an explicit upstream `Retry-After` floor in full (including
/// values longer than 1 hour) so Niu never retries early.
pub fn auto_recheck_backoff_seconds(next_attempt: i32, retry_after_seconds: Option<i32>) -> i64 {
    let ladder = match next_attempt {
        ..=1 => 30_i64,
        2 => 120_i64,
        3 => 600_i64,
        _ => 3_600_i64,
    };
    let floor = i64::from(
        retry_after_seconds
            .unwrap_or(0)
            .clamp(0, MAX_RETRY_AFTER_SECONDS),
    );
    ladder.max(floor)
}

impl Store {
    /// Selection & visibility truth: TRUE when the credential is in active
    /// cooldown OR its cooldown expired without new valid execution evidence.
    /// Pinned in-flight work and saved video recovery continue.
    pub async fn vendor_is_cooling_down(&self, vendor: Uuid) -> Result<bool, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT niu_vendor_cooldown_isolated($1)")
                .bind(vendor)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Platform-only callers expose this state; it contains no credential material.
    pub async fn vendor_cooldown(&self, vendor: Uuid) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(\
                'policy_revision','gateway-safe-cooldown-v2',\
                'failure_threshold',3,\
                'window_seconds',60,\
                'cooldown_seconds',60,\
                'active',niu_vendor_cooldown_isolated(v.id),\
                'cooling_down',COALESCE(c.cooldown_until>statement_timestamp(),false),\
                'awaiting_verification',niu_vendor_cooldown_isolated(v.id) AND NOT COALESCE(c.cooldown_until>statement_timestamp(),false),\
                'recovery_required',COALESCE(c.recovery_required,false),\
                'cooldown_until',c.cooldown_until,\
                'retry_after_until',c.retry_after_until,\
                'retry_after_remaining_seconds',CASE WHEN c.retry_after_until>statement_timestamp() THEN GREATEST(1,CEIL(EXTRACT(EPOCH FROM (c.retry_after_until-statement_timestamp())))::int) ELSE NULL END,\
                'tripped_at',c.tripped_at,\
                'last_failure_http_status',c.last_failure_http_status,\
                'last_failure_kind',c.last_failure_kind,\
                'recovered_at',c.recovered_at,\
                'recovery_evidence_source',c.recovery_evidence_source,\
                'auto_recheck_state',COALESCE(c.auto_recheck_state,'idle'),\
                'auto_recheck_blocked_reason',c.auto_recheck_blocked_reason,\
                'qualifying_failures',(SELECT count(*) FROM vendor_cooldown_failures f WHERE f.vendor_id=v.id AND f.recorded_at>statement_timestamp()-interval '60 seconds')\
             ) FROM vendors v LEFT JOIN vendor_cooldowns c ON c.vendor_id=v.id WHERE v.id=$1",
        )
        .bind(vendor)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Apply a bounded temporary connection-wide cooldown derived from an
    /// explicit upstream outage/billing Retry-After header (HTTP 402/503/529,
    /// clamped to 5..=300 seconds) and require fresh verification before recovery.
    pub async fn record_vendor_retry_after_cooldown(
        &self,
        vendor: Uuid,
        cooldown_seconds: i64,
    ) -> Result<(), StoreError> {
        self.record_vendor_retry_after_cooldown_for_revision(
            vendor,
            None,
            cooldown_seconds,
            true,
            None,
            None,
        )
        .await
    }

    /// Generation-isolated Retry-After cooldown: when `expected_revision` is
    /// provided, ignores stale rejections from an older rotated-out credential
    /// generation so they never cool down the newly active key.
    /// `has_upstream_retry_after`: TRUE ONLY when upstream returned an explicit
    /// `Retry-After` header (sets hard-wait `retry_after_until` that blocks all
    /// recheck/probe entrypoints until elapsed); FALSE for local default backoff
    /// (sets only `cooldown_until`).
    pub async fn record_vendor_retry_after_cooldown_for_revision(
        &self,
        vendor: Uuid,
        expected_revision: Option<i64>,
        cooldown_seconds: i64,
        has_upstream_retry_after: bool,
        http_status: Option<i32>,
        failure_kind: Option<&str>,
    ) -> Result<(), StoreError> {
        let clamped = cooldown_seconds.clamp(5, i64::from(MAX_RETRY_AFTER_SECONDS));
        let hard_wait_secs: Option<i64> = has_upstream_retry_after.then_some(clamped);
        // Transient overload/gateway Retry-After cooldowns (502/503/529 or
        // `overloaded`) are strictly time-bounded and self-heal automatically
        // once `cooldown_until` / `retry_after_until` elapses. Hard credential
        // or billing refusals (401/402 / `insufficient_quota`) keep
        // `recovery_required = TRUE` until verified execution succeeds.
        let requires_recovery =
            !matches!(http_status, Some(502 | 503 | 529)) && failure_kind != Some("overloaded");
        let (auto_state, blocked_reason): (&str, Option<&str>) = if !requires_recovery {
            ("idle", None)
        } else if clamped > i64::from(MAX_AUTO_RECHECK_RETRY_AFTER_SECONDS) {
            ("budget_required", Some("retry_after_exceeds_auto_window"))
        } else {
            ("scheduled", None)
        };
        if let Some(revision) = expected_revision {
            sqlx::query(
                "INSERT INTO vendor_cooldowns(
                    vendor_id, cooldown_until, retry_after_until, tripped_vendor_revision, tripped_at,
                    recovery_required, last_failure_http_status, last_failure_kind,
                    auto_recheck_attempts, auto_recheck_state, auto_recheck_blocked_reason,
                    auto_recheck_lease_owner, auto_recheck_lease_expires_at
                 )
                 SELECT v.id,
                        clock_timestamp() + make_interval(secs => $3::double precision),
                        CASE WHEN $8::bigint IS NOT NULL THEN clock_timestamp() + make_interval(secs => $8::double precision) ELSE NULL END,
                        COALESCE(m.active_vendor_revision, v.revision),
                        clock_timestamp(),
                        $9,
                        $4,
                        $5,
                        0,
                        $6,
                        $7,
                        NULL,
                        NULL
                 FROM vendors v
                 LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
                 WHERE v.id = $1 AND v.revision = $2
                 ON CONFLICT(vendor_id) DO UPDATE SET
                     cooldown_until = GREATEST(
                         COALESCE(vendor_cooldowns.cooldown_until, clock_timestamp()),
                         EXCLUDED.cooldown_until
                     ),
                     retry_after_until = CASE
                         WHEN EXCLUDED.retry_after_until IS NOT NULL THEN
                             GREATEST(COALESCE(vendor_cooldowns.retry_after_until, EXCLUDED.retry_after_until), EXCLUDED.retry_after_until)
                         WHEN vendor_cooldowns.retry_after_until > clock_timestamp() THEN
                             vendor_cooldowns.retry_after_until
                         ELSE NULL
                     END,
                     tripped_vendor_revision = EXCLUDED.tripped_vendor_revision,
                     tripped_at = GREATEST(
                         COALESCE(vendor_cooldowns.tripped_at, EXCLUDED.tripped_at),
                         EXCLUDED.tripped_at
                     ),
                     recovery_required = vendor_cooldowns.recovery_required OR EXCLUDED.recovery_required,
                     last_failure_http_status = COALESCE(EXCLUDED.last_failure_http_status, vendor_cooldowns.last_failure_http_status),
                     last_failure_kind = COALESCE(EXCLUDED.last_failure_kind, vendor_cooldowns.last_failure_kind),
                     auto_recheck_attempts = CASE
                         WHEN vendor_cooldowns.recovery_required OR EXCLUDED.recovery_required THEN 0
                         ELSE vendor_cooldowns.auto_recheck_attempts
                     END,
                     auto_recheck_state = CASE
                         WHEN vendor_cooldowns.recovery_required AND NOT EXCLUDED.recovery_required THEN vendor_cooldowns.auto_recheck_state
                         ELSE EXCLUDED.auto_recheck_state
                     END,
                     auto_recheck_blocked_reason = CASE
                         WHEN vendor_cooldowns.recovery_required AND NOT EXCLUDED.recovery_required THEN vendor_cooldowns.auto_recheck_blocked_reason
                         ELSE EXCLUDED.auto_recheck_blocked_reason
                     END,
                     auto_recheck_lease_owner = NULL,
                     auto_recheck_lease_expires_at = NULL",
            )
            .bind(vendor)
            .bind(revision)
            .bind(clamped)
            .bind(http_status)
            .bind(failure_kind)
            .bind(auto_state)
            .bind(blocked_reason)
            .bind(hard_wait_secs)
            .bind(requires_recovery)
            .execute(&self.pool)
            .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO vendor_cooldowns(
                vendor_id, cooldown_until, retry_after_until, tripped_vendor_revision, tripped_at,
                recovery_required, last_failure_http_status, last_failure_kind,
                auto_recheck_attempts, auto_recheck_state, auto_recheck_blocked_reason,
                auto_recheck_lease_owner, auto_recheck_lease_expires_at
             )
             SELECT v.id,
                    clock_timestamp() + make_interval(secs => $2::double precision),
                    CASE WHEN $7::bigint IS NOT NULL THEN clock_timestamp() + make_interval(secs => $7::double precision) ELSE NULL END,
                    COALESCE(m.active_vendor_revision, v.revision),
                    clock_timestamp(),
                    $8,
                    $3,
                    $4,
                    0,
                    $5,
                    $6,
                    NULL,
                    NULL
             FROM vendors v
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             WHERE v.id = $1
             ON CONFLICT(vendor_id) DO UPDATE SET
                 cooldown_until = GREATEST(
                     COALESCE(vendor_cooldowns.cooldown_until, clock_timestamp()),
                     EXCLUDED.cooldown_until
                 ),
                 retry_after_until = CASE
                     WHEN EXCLUDED.retry_after_until IS NOT NULL THEN
                         GREATEST(COALESCE(vendor_cooldowns.retry_after_until, EXCLUDED.retry_after_until), EXCLUDED.retry_after_until)
                     WHEN vendor_cooldowns.retry_after_until > clock_timestamp() THEN
                         vendor_cooldowns.retry_after_until
                     ELSE NULL
                 END,
                 tripped_vendor_revision = EXCLUDED.tripped_vendor_revision,
                 tripped_at = GREATEST(
                     COALESCE(vendor_cooldowns.tripped_at, EXCLUDED.tripped_at),
                     EXCLUDED.tripped_at
                 ),
                 recovery_required = vendor_cooldowns.recovery_required OR EXCLUDED.recovery_required,
                 last_failure_http_status = COALESCE(EXCLUDED.last_failure_http_status, vendor_cooldowns.last_failure_http_status),
                 last_failure_kind = COALESCE(EXCLUDED.last_failure_kind, vendor_cooldowns.last_failure_kind),
                 auto_recheck_attempts = CASE
                     WHEN vendor_cooldowns.recovery_required OR EXCLUDED.recovery_required THEN 0
                     ELSE vendor_cooldowns.auto_recheck_attempts
                 END,
                 auto_recheck_state = CASE
                     WHEN vendor_cooldowns.recovery_required AND NOT EXCLUDED.recovery_required THEN vendor_cooldowns.auto_recheck_state
                     ELSE EXCLUDED.auto_recheck_state
                 END,
                 auto_recheck_blocked_reason = CASE
                     WHEN vendor_cooldowns.recovery_required AND NOT EXCLUDED.recovery_required THEN vendor_cooldowns.auto_recheck_blocked_reason
                     ELSE EXCLUDED.auto_recheck_blocked_reason
                 END,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL",
        )
        .bind(vendor)
        .bind(clamped)
        .bind(http_status)
        .bind(failure_kind)
        .bind(auto_state)
        .bind(blocked_reason)
        .bind(hard_wait_secs)
        .bind(requires_recovery)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a model-scoped upstream refusal (`refused`, `region_unavailable`,
    /// `not_found`, or `rate_limited`) with bounded backoff without affecting
    /// healthy sibling models on the same connection.
    pub async fn record_vendor_model_unhealthy(
        &self,
        vendor_id: Uuid,
        model_alias: &str,
        status: &str,
        http_status: Option<i32>,
        base_ttl_seconds: i64,
    ) -> Result<(), StoreError> {
        self.record_vendor_model_unhealthy_for_revision(
            vendor_id,
            None,
            model_alias,
            status,
            http_status,
            base_ttl_seconds,
            None,
        )
        .await
    }

    /// Generation-isolated per-model unhealthy recording: when `expected_revision`
    /// is provided, ignores stale rejections from an older rotated-out credential
    /// generation so they never taint the newly rotated key. Supports pooled
    /// sibling keys by joining `vendor_models` on `model_alias`.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_vendor_model_unhealthy_for_revision(
        &self,
        vendor_id: Uuid,
        expected_revision: Option<i64>,
        model_alias: &str,
        status: &str,
        http_status: Option<i32>,
        base_ttl_seconds: i64,
        retry_after_seconds: Option<i32>,
    ) -> Result<(), StoreError> {
        if !matches!(
            status,
            "refused" | "not_found" | "region_unavailable" | "rate_limited"
        ) || model_alias.is_empty()
            || model_alias.len() > 200
        {
            return Err(StoreError::InvalidVendor);
        }
        let retry_after = retry_after_seconds.map(|s| s.clamp(1, MAX_RETRY_AFTER_SECONDS));
        let min_secs = if status == "rate_limited" { 1 } else { 30 };
        let effective_base = retry_after
            .map(i64::from)
            .unwrap_or(base_ttl_seconds)
            .clamp(min_secs, i64::from(MAX_RETRY_AFTER_SECONDS));
        let max_secs = if status == "rate_limited" && retry_after.is_some() {
            effective_base
        } else {
            effective_base.max(effective_base.saturating_mul(4).min(604_800))
        };
        let (auto_state, blocked_reason): (&str, Option<&str>) = if status == "region_unavailable" {
            // Never auto-probe permanent regional geo-blocks.
            ("budget_required", Some("region_restricted"))
        } else if retry_after.is_some_and(|s| s > MAX_AUTO_RECHECK_RETRY_AFTER_SECONDS) {
            ("budget_required", Some("retry_after_exceeds_auto_window"))
        } else {
            ("scheduled", None)
        };
        if let Some(revision) = expected_revision {
            sqlx::query(
                "INSERT INTO vendor_model_health(
                    vendor_id, model_alias, status, http_status, consecutive_failures,
                    last_checked_at, last_failure_at, unhealthy_until,
                    vendor_revision, model_revision, upstream_model,
                    retry_after_seconds, retry_after_until,
                    auto_recheck_attempts, auto_recheck_state, auto_recheck_blocked_reason,
                    auto_recheck_lease_owner, auto_recheck_lease_expires_at
                 )
                 SELECT v.id,
                        $3,
                        $4,
                        $5,
                        1,
                        clock_timestamp(),
                        clock_timestamp(),
                        clock_timestamp() + make_interval(secs => $6::double precision),
                        COALESCE(m.active_vendor_revision, v.revision),
                        vm.revision,
                        vm.upstream_model,
                        $8,
                        CASE WHEN $8 IS NOT NULL THEN clock_timestamp() + make_interval(secs => $8::double precision) ELSE NULL END,
                        0,
                        $9,
                        $10,
                        NULL,
                        NULL
                 FROM vendors v
                 LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
                 LEFT JOIN vendor_models vm ON vm.alias = $3
                 WHERE v.id = $1 AND v.revision = $2
                 ON CONFLICT (vendor_id, model_alias) DO UPDATE SET
                     status = EXCLUDED.status,
                     http_status = EXCLUDED.http_status,
                     consecutive_failures = LEAST(vendor_model_health.consecutive_failures + 1, 10),
                     last_checked_at = clock_timestamp(),
                     last_failure_at = clock_timestamp(),
                     unhealthy_until = GREATEST(
                         COALESCE(
                             CASE WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN vendor_model_health.retry_after_until END,
                             '-infinity'::timestamptz
                         ),
                         COALESCE(EXCLUDED.retry_after_until, '-infinity'::timestamptz),
                         clock_timestamp() + make_interval(
                             secs => LEAST(
                                 $7::bigint,
                                 GREATEST(
                                     COALESCE($8::bigint, 0),
                                     $6::bigint * (1::bigint << LEAST(vendor_model_health.consecutive_failures, 2))
                                 )
                             )::double precision
                         )
                     ),
                     vendor_revision = EXCLUDED.vendor_revision,
                     model_revision = COALESCE(EXCLUDED.model_revision, vendor_model_health.model_revision),
                     upstream_model = COALESCE(EXCLUDED.upstream_model, vendor_model_health.upstream_model),
                     retry_after_seconds = COALESCE(EXCLUDED.retry_after_seconds, CASE WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN vendor_model_health.retry_after_seconds END),
                     retry_after_until = CASE
                         WHEN EXCLUDED.retry_after_until IS NOT NULL THEN
                             GREATEST(COALESCE(vendor_model_health.retry_after_until, EXCLUDED.retry_after_until), EXCLUDED.retry_after_until)
                         WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN
                             vendor_model_health.retry_after_until
                         ELSE NULL
                     END,
                     auto_recheck_attempts = 0,
                     auto_recheck_state = EXCLUDED.auto_recheck_state,
                     auto_recheck_blocked_reason = EXCLUDED.auto_recheck_blocked_reason,
                     auto_recheck_lease_owner = NULL,
                     auto_recheck_lease_expires_at = NULL",
            )
            .bind(vendor_id)
            .bind(revision)
            .bind(model_alias)
            .bind(status)
            .bind(http_status)
            .bind(effective_base)
            .bind(max_secs)
            .bind(retry_after)
            .bind(auto_state)
            .bind(blocked_reason)
            .execute(&self.pool)
            .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO vendor_model_health(
                vendor_id, model_alias, status, http_status, consecutive_failures,
                last_checked_at, last_failure_at, unhealthy_until,
                vendor_revision, model_revision, upstream_model,
                retry_after_seconds, retry_after_until,
                auto_recheck_attempts, auto_recheck_state, auto_recheck_blocked_reason,
                auto_recheck_lease_owner, auto_recheck_lease_expires_at
             )
             SELECT v.id,
                    $2,
                    $3,
                    $4,
                    1,
                    clock_timestamp(),
                    clock_timestamp(),
                    clock_timestamp() + make_interval(secs => $5::double precision),
                    COALESCE(m.active_vendor_revision, v.revision),
                    vm.revision,
                    vm.upstream_model,
                    $7,
                    CASE WHEN $7 IS NOT NULL THEN clock_timestamp() + make_interval(secs => $7::double precision) ELSE NULL END,
                    0,
                    $8,
                    $9,
                    NULL,
                    NULL
             FROM vendors v
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
             LEFT JOIN vendor_models vm ON vm.alias = $2
             WHERE v.id = $1
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET
                 status = EXCLUDED.status,
                 http_status = EXCLUDED.http_status,
                 consecutive_failures = LEAST(vendor_model_health.consecutive_failures + 1, 10),
                 last_checked_at = clock_timestamp(),
                 last_failure_at = clock_timestamp(),
                 unhealthy_until = GREATEST(
                     COALESCE(
                         CASE WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN vendor_model_health.retry_after_until END,
                         '-infinity'::timestamptz
                     ),
                     COALESCE(EXCLUDED.retry_after_until, '-infinity'::timestamptz),
                     clock_timestamp() + make_interval(
                         secs => LEAST(
                             $6::bigint,
                             GREATEST(
                                 COALESCE($7::bigint, 0),
                                 $5::bigint * (1::bigint << LEAST(vendor_model_health.consecutive_failures, 2))
                             )
                         )::double precision
                     )
                 ),
                 vendor_revision = EXCLUDED.vendor_revision,
                 model_revision = COALESCE(EXCLUDED.model_revision, vendor_model_health.model_revision),
                 upstream_model = COALESCE(EXCLUDED.upstream_model, vendor_model_health.upstream_model),
                 retry_after_seconds = COALESCE(EXCLUDED.retry_after_seconds, CASE WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN vendor_model_health.retry_after_seconds END),
                 retry_after_until = CASE
                     WHEN EXCLUDED.retry_after_until IS NOT NULL THEN
                         GREATEST(COALESCE(vendor_model_health.retry_after_until, EXCLUDED.retry_after_until), EXCLUDED.retry_after_until)
                     WHEN vendor_model_health.retry_after_until > clock_timestamp() THEN
                         vendor_model_health.retry_after_until
                     ELSE NULL
                 END,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = EXCLUDED.auto_recheck_state,
                 auto_recheck_blocked_reason = EXCLUDED.auto_recheck_blocked_reason,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(status)
        .bind(http_status)
        .bind(effective_base)
        .bind(max_secs)
        .bind(retry_after)
        .bind(auto_state)
        .bind(blocked_reason)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Evidence-gated recovery from a confirmed live inference execution attempt.
    /// Rejects stale in-flight successes dispatched at or before the latest
    /// failure (`a.dispatched_at <= last_failure_at` / `tripped_at`) or executed
    /// against a superseded credential generation.
    pub async fn record_verified_execution_recovery_from_attempt(
        &self,
        scope: TenantScope,
        attempt_id: Uuid,
        vendor_id: Uuid,
        model_alias: &str,
        http_status: Option<i32>,
    ) -> Result<bool, StoreError> {
        if model_alias.is_empty() || model_alias.len() > 200 {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let attempt_evidence: Option<(String, i64, i64, String, i64)> = sqlx::query_as(
            "SELECT to_char(a.dispatched_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                    v.revision,
                    COALESCE(meta.active_vendor_revision, v.revision) AS active_rev,
                    vm.upstream_model,
                    vm.revision AS model_revision
             FROM attempts a
             JOIN vendors v ON v.id = $4 AND v.enabled
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
             JOIN vendor_models vm ON vm.alias = $5 AND vm.enabled
             LEFT JOIN managed_attempt_routes mar
               ON mar.attempt_id = a.id
              AND mar.vendor_id = v.id
              AND mar.vendor_revision = v.revision
              AND mar.model_alias = vm.alias
              AND mar.model_revision BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
             LEFT JOIN personal_attempt_routes par
               ON par.attempt_id = a.id
              AND par.vendor_id = v.id
              AND par.vendor_revision = v.revision
              AND a.resource_id = vm.alias
              AND par.model_revision BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
             WHERE a.id = $1
               AND a.organization_id = $2
               AND a.project_id = $3
               AND a.execution = 'confirmed_completed'
               AND a.dispatched_at IS NOT NULL
               AND (mar.attempt_id IS NOT NULL OR par.attempt_id IS NOT NULL)
               AND niu_vendor_serves_model(v.id, vm.alias)
               AND NOT EXISTS (SELECT 1 FROM request_failures f WHERE f.attempt_id = a.id)
             FOR SHARE OF v, vm",
        )
        .bind(attempt_id)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(vendor_id)
        .bind(model_alias)
        .fetch_optional(&mut *tx)
        .await?;

        let Some((dispatched_at, vendor_rev, active_rev, upstream_model, model_rev)) =
            attempt_evidence
        else {
            crate::commit_tx(tx).await?;
            return Ok(false);
        };

        // Failure isolation follows the active secret across metadata edits.
        // Success proves only the connection configuration used for this call.
        let health_updated = sqlx::query(
            "UPDATE vendor_model_health
             SET status = 'healthy',
                 http_status = COALESCE($3, 200),
                 consecutive_failures = 0,
                 last_checked_at = clock_timestamp(),
                 unhealthy_until = NULL,
                 retry_after_seconds = NULL,
                 retry_after_until = NULL,
                 vendor_revision = $9,
                 model_revision = $5,
                 upstream_model = $6,
                 recovered_at = clock_timestamp(),
                 recovery_evidence_source = 'live_execution',
                 recovery_evidence_attempt_id = $7,
                 recovery_evidence_job_id = NULL,
                 recovery_evidence_dispatched_at = $8::timestamptz,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = 'idle',
                 auto_recheck_blocked_reason = NULL,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND model_alias = $2
               AND (status <> 'healthy' OR unhealthy_until IS NOT NULL)
               AND COALESCE(last_failure_at, '-infinity'::timestamptz) < $8::timestamptz
               AND (vendor_revision IS NULL OR vendor_revision = $4)",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(http_status)
        .bind(active_rev)
        .bind(model_rev)
        .bind(&upstream_model)
        .bind(attempt_id)
        .bind(&dispatched_at)
        .bind(vendor_rev)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let cooldown_updated = sqlx::query(
            "UPDATE vendor_cooldowns
             SET cooldown_until = NULL,
                 retry_after_until = NULL,
                 recovery_required = FALSE,
                 recovered_at = clock_timestamp(),
                 recovery_evidence_source = 'live_execution',
                 recovery_evidence_attempt_id = $2,
                 recovery_evidence_job_id = NULL,
                 recovery_evidence_dispatched_at = $3::timestamptz,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = 'idle',
                 auto_recheck_blocked_reason = NULL,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND (recovery_required OR cooldown_until > statement_timestamp())
               AND COALESCE(tripped_at, '-infinity'::timestamptz) < $3::timestamptz
               AND (tripped_vendor_revision IS NULL OR tripped_vendor_revision = $4)",
        )
        .bind(vendor_id)
        .bind(attempt_id)
        .bind(&dispatched_at)
        .bind(active_rev)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if cooldown_updated > 0 {
            sqlx::query(
                "DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1 AND recorded_at < $2::timestamptz",
            )
            .bind(vendor_id)
            .bind(&dispatched_at)
            .execute(&mut *tx)
            .await?;
        }

        crate::commit_tx(tx).await?;
        Ok(health_updated > 0 || cooldown_updated > 0)
    }

    /// Evidence-gated recovery from a strictly validated bounded probe
    /// (`confirmed_verified` execution result with valid body, usage, and model
    /// match recorded in `vendor_onboarding_job_probes` / `platform_probe_expenses`).
    /// Never overwrites a newer failure observed at or after `dispatched_at` or
    /// a rotated credential generation.
    pub async fn record_verified_probe_recovery(
        &self,
        input: VerifiedProbeRecoveryInput<'_>,
    ) -> Result<bool, StoreError> {
        if input.model_alias.is_empty()
            || input.model_alias.len() > 200
            || !matches!(
                input.source,
                "bounded_probe" | "onboarding_probe" | "auto_recovery" | "key_rotation"
            )
        {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let target: Option<(i64, i64, i64, String, String)> = sqlx::query_as(
            "SELECT v.revision,
                    COALESCE(meta.active_vendor_revision, v.revision) AS active_rev,
                    vm.revision AS model_revision,
                    vm.upstream_model,
                    to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS dispatched_at
             FROM vendors v
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
             JOIN vendor_models vm ON vm.alias = $2
             JOIN vendor_onboarding_job_probes p
               ON p.job_id = $5
              AND p.vendor_id = v.id
              AND p.vendor_revision = v.revision
              AND p.model_alias = vm.alias
              AND p.probe_state = 'confirmed_verified'
              AND p.actual_cost_nanos <= p.reserved_cost_nanos
              AND p.upstream_model = vm.upstream_model
             WHERE v.id = $1
               AND v.revision = $3
               AND v.enabled
               AND vm.enabled
               AND vm.upstream_model = $4
               AND $6 BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
               AND niu_vendor_serves_model(v.id, vm.alias)
             FOR SHARE OF v, vm",
        )
        .bind(input.vendor_id)
        .bind(input.model_alias)
        .bind(input.expected_vendor_revision)
        .bind(input.expected_upstream_model)
        .bind(input.job_id)
        .bind(input.expected_model_revision)
        .fetch_optional(&mut *tx)
        .await?;

        let Some((vendor_rev, active_rev, model_rev, upstream_model, dispatched_at)) = target
        else {
            crate::commit_tx(tx).await?;
            return Ok(false);
        };

        // A successful probe is positive evidence for the checked connection
        // revision. Only the independent cooldown guard uses the secret revision.
        let health_rows = sqlx::query(
            "INSERT INTO vendor_model_health(
                vendor_id, model_alias, status, http_status, consecutive_failures,
                last_checked_at, unhealthy_until, vendor_revision, model_revision,
                upstream_model, retry_after_seconds, recovered_at,
                recovery_evidence_source, recovery_evidence_job_id,
                recovery_evidence_dispatched_at, auto_recheck_attempts,
                auto_recheck_state, auto_recheck_blocked_reason,
                auto_recheck_lease_owner, auto_recheck_lease_expires_at
             )
             VALUES(
                $1, $2, 'healthy', COALESCE($3, 200), 0,
                clock_timestamp(), NULL, $4, $5,
                $6, NULL, clock_timestamp(),
                $7, $8,
                $9::timestamptz, 0,
                'idle', NULL,
                NULL, NULL
             )
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET
                 status = 'healthy',
                 http_status = COALESCE($3, 200),
                 consecutive_failures = 0,
                 last_checked_at = clock_timestamp(),
                 unhealthy_until = NULL,
                 retry_after_seconds = NULL,
                 retry_after_until = NULL,
                 vendor_revision = $4,
                 model_revision = $5,
                 upstream_model = $6,
                 recovered_at = clock_timestamp(),
                 recovery_evidence_source = $7,
                 recovery_evidence_attempt_id = NULL,
                 recovery_evidence_job_id = $8,
                 recovery_evidence_dispatched_at = $9::timestamptz,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = 'idle',
                 auto_recheck_blocked_reason = NULL,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE COALESCE(vendor_model_health.last_failure_at, '-infinity'::timestamptz) < $9::timestamptz",
        )
        .bind(input.vendor_id)
        .bind(input.model_alias)
        .bind(input.http_status)
        .bind(vendor_rev)
        .bind(model_rev)
        .bind(&upstream_model)
        .bind(input.source)
        .bind(input.job_id)
        .bind(&dispatched_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let cooldown_rows = sqlx::query(
            "UPDATE vendor_cooldowns
             SET cooldown_until = NULL,
                 retry_after_until = NULL,
                 recovery_required = FALSE,
                 recovered_at = clock_timestamp(),
                 recovery_evidence_source = $2,
                 recovery_evidence_attempt_id = NULL,
                 recovery_evidence_job_id = $3,
                 recovery_evidence_dispatched_at = $4::timestamptz,
                 auto_recheck_attempts = 0,
                 auto_recheck_state = 'idle',
                 auto_recheck_blocked_reason = NULL,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND (recovery_required OR cooldown_until > statement_timestamp())
               AND COALESCE(tripped_at, '-infinity'::timestamptz) < $4::timestamptz
               AND (tripped_vendor_revision IS NULL OR tripped_vendor_revision = $5)",
        )
        .bind(input.vendor_id)
        .bind(input.source)
        .bind(input.job_id)
        .bind(&dispatched_at)
        .bind(active_rev)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if cooldown_rows > 0 {
            sqlx::query(
                "DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1 AND recorded_at < $2::timestamptz",
            )
            .bind(input.vendor_id)
            .bind(&dispatched_at)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                 VALUES($1, $2, 'vendor_cooldown_recovered', $3)",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .bind(vendor_rev)
            .execute(&mut *tx)
            .await?;
        }

        if health_rows > 0 {
            sqlx::query(
                "UPDATE connection_incidents i
                 SET resolved_at = clock_timestamp(), recovery_probe_job_id = $6
                 WHERE i.vendor_id = $1
                   AND i.model_alias = $2
                   AND i.resolved_at IS NULL
                   AND i.last_observed_at < $3::timestamptz
                   AND NOT EXISTS (
                       SELECT 1 FROM connection_incident_observations o
                       WHERE o.incident_id = i.id
                         AND (o.vendor_revision > $4 OR o.model_revision > $5)
                   )",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .bind(&dispatched_at)
            .bind(vendor_rev)
            .bind(model_rev)
            .bind(input.job_id)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "INSERT INTO vendor_audit_events(vendor_id, model_alias, action, revision)
                 VALUES($1, $2, 'vendor_model_health_verified', $3)",
            )
            .bind(input.vendor_id)
            .bind(input.model_alias)
            .bind(vendor_rev)
            .execute(&mut *tx)
            .await?;
        }

        crate::commit_tx(tx).await?;
        // A credential may recover while a newer model failure still blocks this alias.
        Ok(health_rows > 0)
    }

    /// Check whether an explicit upstream hard `Retry-After` wait window
    /// (`retry_after_until > clock_timestamp()`) is currently active on this
    /// credential (or on `(vendor_id, model_alias)` when `model_alias` is given).
    ///
    /// Local backoff (`unhealthy_until` / `cooldown_until` without `retry_after_until`)
    /// returns `None`, allowing explicit admin-authorized single-run verification;
    /// an active upstream `Retry-After` hard wait blocks ALL probing/re-verification
    /// entrypoints until elapsed and returns `(remaining_seconds, retry_after_until_iso)`.
    pub async fn active_upstream_retry_after_wait(
        &self,
        vendor_id: Uuid,
        model_alias: Option<&str>,
    ) -> Result<Option<(i32, String)>, StoreError> {
        let row: Option<(i32, String)> = sqlx::query_as(
            "WITH active_waits AS (
                 SELECT c.retry_after_until AS until_at
                 FROM vendor_cooldowns c
                 WHERE c.vendor_id = $1
                   AND niu_vendor_cooldown_isolated(c.vendor_id)
                   AND c.retry_after_until IS NOT NULL
                   AND c.retry_after_until > clock_timestamp()
                 UNION ALL
                 SELECT mh.retry_after_until AS until_at
                 FROM vendor_model_health mh
                 WHERE $2::text IS NOT NULL
                   AND mh.vendor_id = $1
                   AND mh.model_alias = $2
                   AND niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias)
                   AND mh.retry_after_until IS NOT NULL
                   AND mh.retry_after_until > clock_timestamp()
             ), latest AS (
                 SELECT MAX(until_at) AS until_at FROM active_waits
             )
             SELECT GREATEST(1, CEIL(EXTRACT(EPOCH FROM (until_at - clock_timestamp())))::int),
                    to_char(until_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM latest
             WHERE until_at IS NOT NULL",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    /// List recorded per-model health rows for one upstream connection.
    /// `active_unhealthy` is TRUE whenever the model is still isolated
    /// (`niu_vendor_model_health_isolated`) — including after cooldown expiry
    /// when `awaiting_verification = true`!
    pub async fn list_vendor_model_health(
        &self,
        vendor_id: Uuid,
    ) -> Result<Vec<VendorModelHealth>, StoreError> {
        let rows = sqlx::query_as::<_, VendorModelHealth>(
            "SELECT mh.vendor_id,
                    mh.model_alias,
                    mh.status,
                    mh.http_status,
                    mh.consecutive_failures,
                    to_char(mh.last_checked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS last_checked_at,
                    CASE WHEN mh.last_failure_at IS NOT NULL THEN to_char(mh.last_failure_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS last_failure_at,
                    CASE WHEN mh.unhealthy_until IS NOT NULL THEN to_char(mh.unhealthy_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS unhealthy_until,
                    mh.retry_after_seconds,
                    CASE WHEN mh.retry_after_until IS NOT NULL THEN to_char(mh.retry_after_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS retry_after_until,
                    CASE WHEN mh.retry_after_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh.retry_after_until - statement_timestamp())))::int) ELSE NULL END AS retry_after_remaining_seconds,
                    niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias) AS active_unhealthy,
                    (niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias) AND COALESCE(mh.unhealthy_until > statement_timestamp(), FALSE)) AS cooling_down,
                    (niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias) AND NOT COALESCE(mh.unhealthy_until > statement_timestamp(), FALSE)) AS awaiting_verification,
                    CASE WHEN mh.recovered_at IS NOT NULL THEN to_char(mh.recovered_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS recovered_at,
                    mh.recovery_evidence_source,
                    mh.auto_recheck_state,
                    mh.auto_recheck_blocked_reason
             FROM vendor_model_health mh
             WHERE mh.vendor_id = $1
               -- Migration 0491 bound legacy rows to a revision without
               -- inventing execution evidence. Preserve negative observations.
               AND (mh.status <> 'healthy' OR (
                   mh.recovery_evidence_source IS NOT NULL
                   AND COALESCE(mh.recovery_evidence_attempt_id, mh.recovery_evidence_job_id) IS NOT NULL
                   AND EXISTS (
                       SELECT 1 FROM vendors v JOIN vendor_models vm ON vm.alias = mh.model_alias
                       WHERE v.id = mh.vendor_id AND v.revision = mh.vendor_revision
                         AND vm.upstream_model = mh.upstream_model
                         AND mh.model_revision BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
                         AND niu_vendor_serves_model(v.id, vm.alias)
                   )
               ))
             ORDER BY active_unhealthy DESC, mh.model_alias ASC",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Atomically claim due per-model health rows whose cooldown expired and
    /// require bounded automatic recheck (excluding `uncertain_stopped`,
    /// `region_unavailable`, and active leases).
    ///
    /// Expired `in_progress` leases from a crashed worker are safely reconciled
    /// first: if any unresolved `dispatched_uncertain` paid probe exists for the
    /// target, transition immediately to `uncertain_stopped` (never blindly
    /// re-dispatch paid probes!); otherwise return to `scheduled` so the row
    /// cannot hang permanently.
    pub async fn claim_due_model_health_rechecks(
        &self,
        lease_owner: &str,
        limit: i64,
    ) -> Result<Vec<DueModelHealthRecheck>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "UPDATE vendor_model_health mh
             SET auto_recheck_state = CASE
                     WHEN EXISTS (
                         SELECT 1
                         FROM vendor_onboarding_job_probes p
                         WHERE p.vendor_id = mh.vendor_id
                           AND p.model_alias = mh.model_alias
                           AND p.probe_state = 'dispatched_uncertain'
                     ) THEN 'uncertain_stopped'
                     ELSE 'scheduled'
                 END,
                 auto_recheck_blocked_reason = CASE
                     WHEN EXISTS (
                         SELECT 1
                         FROM vendor_onboarding_job_probes p
                         WHERE p.vendor_id = mh.vendor_id
                           AND p.model_alias = mh.model_alias
                           AND p.probe_state = 'dispatched_uncertain'
                     ) THEN 'execution_uncertain'
                     ELSE NULL
                 END,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE mh.status <> 'healthy'
               AND mh.auto_recheck_state = 'in_progress'
               AND (mh.auto_recheck_lease_expires_at IS NULL OR mh.auto_recheck_lease_expires_at <= clock_timestamp())",
        )
        .execute(&mut *tx)
        .await?;

        let rows = sqlx::query_as::<_, DueModelHealthRecheck>(
            "WITH due AS (
                 SELECT mh.vendor_id, mh.model_alias
                 FROM vendor_model_health mh
                 JOIN vendors v ON v.id = mh.vendor_id
                 LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
                 JOIN vendor_models vm ON vm.alias = mh.model_alias
                 WHERE mh.status IN ('refused', 'not_found', 'rate_limited')
                   AND niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias)
                   AND (mh.unhealthy_until IS NULL OR mh.unhealthy_until <= clock_timestamp())
                   AND (mh.retry_after_until IS NULL OR mh.retry_after_until <= clock_timestamp())
                   AND NOT EXISTS (
                       SELECT 1 FROM vendor_cooldowns vc
                       WHERE vc.vendor_id = mh.vendor_id
                         AND vc.retry_after_until IS NOT NULL
                         AND vc.retry_after_until > clock_timestamp()
                   )
                   AND mh.auto_recheck_state IN ('idle', 'scheduled')
                   AND (mh.auto_recheck_lease_expires_at IS NULL OR mh.auto_recheck_lease_expires_at <= clock_timestamp())
                   AND v.enabled
                   AND octet_length(v.credential_ciphertext) > 0
                   AND meta.paused_at IS NULL
                   AND meta.retired_at IS NULL
                   AND vm.enabled
                   AND niu_vendor_serves_model(v.id, vm.alias)
                   AND NOT EXISTS (
                       SELECT 1
                       FROM vendor_onboarding_job_probes p
                       WHERE p.vendor_id = mh.vendor_id
                         AND p.model_alias = mh.model_alias
                         AND p.probe_state = 'dispatched_uncertain'
                   )
                 ORDER BY mh.unhealthy_until ASC NULLS FIRST, mh.vendor_id, mh.model_alias
                 LIMIT $2
                 FOR UPDATE OF mh SKIP LOCKED
             ), claimed AS (
                 UPDATE vendor_model_health mh
                 SET auto_recheck_state = 'in_progress',
                     auto_recheck_lease_owner = $1,
                     auto_recheck_lease_expires_at = clock_timestamp() + INTERVAL '120 seconds'
                 FROM due
                 WHERE mh.vendor_id = due.vendor_id
                   AND mh.model_alias = due.model_alias
                 RETURNING mh.vendor_id, mh.model_alias, mh.status, mh.auto_recheck_attempts, mh.retry_after_seconds
             )
             SELECT c.vendor_id,
                    v.revision AS vendor_revision,
                    COALESCE(meta.active_vendor_revision, v.revision) AS active_vendor_revision,
                    v.adapter,
                    v.api_base,
                    c.model_alias,
                    vm.revision AS model_revision,
                    vm.upstream_model,
                    c.status,
                    c.auto_recheck_attempts,
                    c.retry_after_seconds
             FROM claimed c
             JOIN vendors v ON v.id = c.vendor_id
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
             JOIN vendor_models vm ON vm.alias = c.model_alias",
        )
        .bind(lease_owner)
        .bind(limit.clamp(1, 20))
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(rows)
    }

    /// Reschedule a still-failing per-model health row using the bounded backoff
    /// ladder (`30s -> 2m -> 10m -> 60m`, always respecting upstream `Retry-After`).
    #[allow(clippy::too_many_arguments)]
    pub async fn reschedule_model_health_recheck(
        &self,
        vendor_id: Uuid,
        model_alias: &str,
        lease_owner: &str,
        status: &str,
        http_status: Option<i32>,
        next_attempt: i32,
        retry_after_seconds: Option<i32>,
    ) -> Result<(), StoreError> {
        let delay = auto_recheck_backoff_seconds(next_attempt, retry_after_seconds);
        let retry_after = retry_after_seconds.map(|s| s.clamp(1, MAX_RETRY_AFTER_SECONDS));
        let (next_state, blocked_reason): (&str, Option<&str>) =
            if retry_after.is_some_and(|s| s > MAX_AUTO_RECHECK_RETRY_AFTER_SECONDS) {
                ("budget_required", Some("retry_after_exceeds_auto_window"))
            } else {
                ("scheduled", None)
            };
        sqlx::query(
            "UPDATE vendor_model_health
             SET status = $4,
                 http_status = COALESCE($5, http_status),
                 last_checked_at = clock_timestamp(),
                 last_failure_at = clock_timestamp(),
                 unhealthy_until = GREATEST(
                     COALESCE(CASE WHEN retry_after_until > clock_timestamp() THEN retry_after_until END, '-infinity'::timestamptz),
                     clock_timestamp() + make_interval(secs => $6::double precision)
                 ),
                 retry_after_seconds = COALESCE($7, CASE WHEN retry_after_until > clock_timestamp() THEN retry_after_seconds END),
                 retry_after_until = CASE
                     WHEN $7 IS NOT NULL THEN GREATEST(COALESCE(retry_after_until, clock_timestamp()), clock_timestamp() + make_interval(secs => $7::double precision))
                     WHEN retry_after_until > clock_timestamp() THEN retry_after_until
                     ELSE NULL
                 END,
                 auto_recheck_attempts = $8,
                 auto_recheck_state = $9,
                 auto_recheck_blocked_reason = $10,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND model_alias = $2
               AND auto_recheck_lease_owner = $3",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(lease_owner)
        .bind(status)
        .bind(http_status)
        .bind(delay)
        .bind(retry_after)
        .bind(next_attempt.max(1))
        .bind(next_state)
        .bind(blocked_reason)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Stop automatic retries for a per-model health row when no authorized
    /// probe budget remains (`budget_required`) or a paid probe had an uncertain
    /// outcome (`uncertain_stopped`).
    pub async fn mark_model_health_recheck_blocked(
        &self,
        vendor_id: Uuid,
        model_alias: &str,
        lease_owner: &str,
        state: &str,
        reason: &str,
    ) -> Result<(), StoreError> {
        if !matches!(state, "budget_required" | "uncertain_stopped") {
            return Err(StoreError::InvalidObservation);
        }
        sqlx::query(
            "UPDATE vendor_model_health
             SET last_checked_at = clock_timestamp(),
                 auto_recheck_state = $4,
                 auto_recheck_blocked_reason = $5,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND model_alias = $2
               AND auto_recheck_lease_owner = $3",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(lease_owner)
        .bind(state)
        .bind(reason)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Atomically claim due connection-wide cooldowns whose timer expired and
    /// still have `recovery_required = TRUE`, reconciling expired `in_progress`
    /// leases safely without ever blindly retrying uncertain paid probes.
    pub async fn claim_due_vendor_cooldown_rechecks(
        &self,
        lease_owner: &str,
        limit: i64,
    ) -> Result<Vec<DueVendorCooldownRecheck>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "UPDATE vendor_cooldowns c
             SET auto_recheck_state = CASE
                     WHEN EXISTS (
                         SELECT 1
                         FROM vendor_onboarding_job_probes p
                         WHERE p.vendor_id = c.vendor_id
                           AND p.probe_state = 'dispatched_uncertain'
                     ) THEN 'uncertain_stopped'
                     ELSE 'scheduled'
                 END,
                 auto_recheck_blocked_reason = CASE
                     WHEN EXISTS (
                         SELECT 1
                         FROM vendor_onboarding_job_probes p
                         WHERE p.vendor_id = c.vendor_id
                           AND p.probe_state = 'dispatched_uncertain'
                     ) THEN 'execution_uncertain'
                     ELSE NULL
                 END,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE c.recovery_required
               AND c.auto_recheck_state = 'in_progress'
               AND (c.auto_recheck_lease_expires_at IS NULL OR c.auto_recheck_lease_expires_at <= clock_timestamp())",
        )
        .execute(&mut *tx)
        .await?;

        let rows = sqlx::query_as::<_, DueVendorCooldownRecheck>(
            "WITH due AS (
                 SELECT c.vendor_id
                 FROM vendor_cooldowns c
                 JOIN vendors v ON v.id = c.vendor_id
                 LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
                 WHERE c.recovery_required
                   AND niu_vendor_cooldown_isolated(c.vendor_id)
                   AND (c.cooldown_until IS NULL OR c.cooldown_until <= clock_timestamp())
                   AND (c.retry_after_until IS NULL OR c.retry_after_until <= clock_timestamp())
                   AND c.auto_recheck_state IN ('idle', 'scheduled')
                   AND (c.auto_recheck_lease_expires_at IS NULL OR c.auto_recheck_lease_expires_at <= clock_timestamp())
                   AND v.enabled
                   AND octet_length(v.credential_ciphertext) > 0
                   AND meta.paused_at IS NULL
                   AND meta.retired_at IS NULL
                   AND NOT EXISTS (
                       SELECT 1
                       FROM vendor_onboarding_job_probes p
                       WHERE p.vendor_id = c.vendor_id
                         AND p.probe_state = 'dispatched_uncertain'
                   )
                 ORDER BY c.cooldown_until ASC NULLS FIRST, c.vendor_id
                 LIMIT $2
                 FOR UPDATE OF c SKIP LOCKED
             ), claimed AS (
                 UPDATE vendor_cooldowns c
                 SET auto_recheck_state = 'in_progress',
                     auto_recheck_lease_owner = $1,
                     auto_recheck_lease_expires_at = clock_timestamp() + INTERVAL '120 seconds'
                 FROM due
                 WHERE c.vendor_id = due.vendor_id
                 RETURNING c.vendor_id, c.last_failure_http_status, c.last_failure_kind, c.auto_recheck_attempts
             )
             SELECT c.vendor_id,
                    v.revision AS vendor_revision,
                    COALESCE(meta.active_vendor_revision, v.revision) AS active_vendor_revision,
                    v.adapter,
                    v.api_base,
                    c.last_failure_http_status,
                    c.last_failure_kind,
                    c.auto_recheck_attempts
             FROM claimed c
             JOIN vendors v ON v.id = c.vendor_id
             LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id",
        )
        .bind(lease_owner)
        .bind(limit.clamp(1, 20))
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(rows)
    }

    pub async fn reschedule_vendor_cooldown_recheck(
        &self,
        vendor_id: Uuid,
        lease_owner: &str,
        http_status: Option<i32>,
        next_attempt: i32,
        retry_after_seconds: Option<i32>,
    ) -> Result<(), StoreError> {
        let delay = auto_recheck_backoff_seconds(next_attempt, retry_after_seconds);
        let retry_after = retry_after_seconds.map(|s| s.clamp(1, MAX_RETRY_AFTER_SECONDS));
        let (next_state, blocked_reason): (&str, Option<&str>) =
            if delay > i64::from(MAX_AUTO_RECHECK_RETRY_AFTER_SECONDS) {
                ("budget_required", Some("retry_after_exceeds_auto_window"))
            } else {
                ("scheduled", None)
            };
        sqlx::query(
            "UPDATE vendor_cooldowns
             SET cooldown_until = GREATEST(
                     COALESCE(CASE WHEN retry_after_until > clock_timestamp() THEN retry_after_until END, '-infinity'::timestamptz),
                     clock_timestamp() + make_interval(secs => $4::double precision)
                 ),
                 retry_after_until = CASE
                     WHEN $8 IS NOT NULL THEN GREATEST(COALESCE(retry_after_until, clock_timestamp()), clock_timestamp() + make_interval(secs => $8::double precision))
                     WHEN retry_after_until > clock_timestamp() THEN retry_after_until
                     ELSE NULL
                 END,
                 last_failure_http_status = COALESCE($3, last_failure_http_status),
                 auto_recheck_attempts = $5,
                 auto_recheck_state = $6,
                 auto_recheck_blocked_reason = $7,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND auto_recheck_lease_owner = $2",
        )
        .bind(vendor_id)
        .bind(lease_owner)
        .bind(http_status)
        .bind(delay)
        .bind(next_attempt.max(1))
        .bind(next_state)
        .bind(blocked_reason)
        .bind(retry_after)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn mark_vendor_cooldown_recheck_blocked(
        &self,
        vendor_id: Uuid,
        lease_owner: &str,
        state: &str,
        reason: &str,
    ) -> Result<(), StoreError> {
        if !matches!(state, "budget_required" | "uncertain_stopped") {
            return Err(StoreError::InvalidObservation);
        }
        sqlx::query(
            "UPDATE vendor_cooldowns
             SET auto_recheck_state = $3,
                 auto_recheck_blocked_reason = $4,
                 auto_recheck_lease_owner = NULL,
                 auto_recheck_lease_expires_at = NULL
             WHERE vendor_id = $1
               AND auto_recheck_lease_owner = $2",
        )
        .bind(vendor_id)
        .bind(lease_owner)
        .bind(state)
        .bind(reason)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_RETRY_AFTER_SECONDS, auto_recheck_backoff_seconds};

    #[test]
    fn auto_recheck_backoff_respects_ladder_and_multi_hour_retry_after() {
        assert_eq!(auto_recheck_backoff_seconds(1, None), 30);
        assert_eq!(auto_recheck_backoff_seconds(2, None), 120);
        assert_eq!(auto_recheck_backoff_seconds(3, None), 600);
        assert_eq!(auto_recheck_backoff_seconds(4, None), 3_600);
        assert_eq!(auto_recheck_backoff_seconds(10, None), 3_600);
        // Upstream Retry-After floors > 1h MUST NEVER be truncated to 3600s.
        assert_eq!(auto_recheck_backoff_seconds(1, Some(7_200)), 7_200);
        assert_eq!(auto_recheck_backoff_seconds(4, Some(86_400)), 86_400);
        assert_eq!(
            auto_recheck_backoff_seconds(1, Some(MAX_RETRY_AFTER_SECONDS + 999)),
            i64::from(MAX_RETRY_AFTER_SECONDS)
        );
    }
}
