//! Credential-local safe-failure cooldown and per-model upstream health tracking,
//! independent of dispatch rate limits.
use crate::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelHealthExclusion {
    pub status: String,
    pub http_status: Option<i32>,
    pub unhealthy_until: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, sqlx::FromRow)]
pub struct VendorModelHealth {
    pub vendor_id: Uuid,
    pub model_alias: String,
    pub status: String,
    pub http_status: Option<i32>,
    pub consecutive_failures: i32,
    pub last_checked_at: String,
    pub unhealthy_until: Option<String>,
    pub active_unhealthy: bool,
}

/// Durably claimed isolated credential awaiting bounded automatic revalidation (AO1 .107).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct IsolatedCredentialRevalidationClaim {
    pub vendor_id: Uuid,
    pub provider_id: Option<Uuid>,
    pub adapter: String,
    pub api_base: String,
    pub preset_id: Option<String>,
    pub credential_version: i64,
    pub credential_ciphertext: Vec<u8>,
    pub isolation_cause: Option<String>,
    pub revalidation_attempts: i32,
}

/// Server-side recovery recheck before executing an incident-triggered replacement (AV1 .128).
#[derive(Clone, Debug)]
pub enum VendorIncidentRecoveryState {
    StillRequiresAction,
    StaleRevision,
    AlreadyRecovered {
        recovered_at: Option<String>,
        vendor: Value,
    },
}

impl Store {
    /// Selection only. Pinned in-flight work and saved video recovery continue.
    pub async fn vendor_is_cooling_down(&self, vendor: Uuid) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT niu_vendor_cooldown_active($1)")
            .bind(vendor)
            .fetch_one(&self.pool)
            .await?)
    }

    /// Platform-only callers expose this state; it contains no credential material.
    pub async fn vendor_cooldown(&self, vendor: Uuid) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(\
                'policy_revision','gateway-safe-cooldown-v2',\
                'failure_threshold',3,\
                'window_seconds',60,\
                'cooldown_seconds',60,\
                'active',niu_vendor_cooldown_active(v.id),\
                'cooldown_until',CASE WHEN niu_vendor_cooldown_active(v.id) THEN c.cooldown_until ELSE NULL END,\
                'requires_recovery_evidence',COALESCE(c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision,false),\
                'isolation_cause',CASE WHEN niu_vendor_cooldown_active(v.id) THEN c.isolation_cause ELSE NULL END,\
                'isolated_at',CASE WHEN niu_vendor_cooldown_active(v.id) THEN c.isolated_at ELSE NULL END,\
                'revalidation_next_check_at',CASE WHEN c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision THEN c.revalidation_next_check_at ELSE NULL END,\
                'revalidation_checking',COALESCE(c.requires_recovery_evidence AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision AND c.revalidation_lease_until > statement_timestamp(), false),\
                'last_revalidation_at',c.last_revalidation_at,\
                'last_revalidation_outcome',c.last_revalidation_outcome,\
                'revalidation_attempts',COALESCE(c.revalidation_attempts, 0),\
                'qualifying_failures',(SELECT count(*) FROM vendor_cooldown_failures f WHERE f.vendor_id=v.id AND f.recorded_at>statement_timestamp()-interval '60 seconds')\
             ) FROM vendors v LEFT JOIN vendor_cooldowns c ON c.vendor_id=v.id WHERE v.id=$1",
        )
        .bind(vendor)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Apply a bounded temporary cooldown derived from an explicit upstream
    /// HTTP 429 Retry-After header (clamped to 5..=300 seconds).
    pub async fn record_vendor_retry_after_cooldown(
        &self,
        vendor: Uuid,
        cooldown_seconds: i64,
    ) -> Result<(), StoreError> {
        let clamped = cooldown_seconds.clamp(5, 300);
        sqlx::query(
            "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until, isolation_cause) \
             VALUES($1, clock_timestamp() + make_interval(secs => $2::double precision), 'retry_after') \
             ON CONFLICT(vendor_id) DO UPDATE SET cooldown_until = GREATEST(\
                 COALESCE(vendor_cooldowns.cooldown_until, clock_timestamp()), \
                 EXCLUDED.cooldown_until\
             ), isolation_cause = COALESCE(vendor_cooldowns.isolation_cause, 'retry_after')",
        )
        .bind(vendor)
        .bind(clamped)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Platform-only manual override: clear an active cooldown/isolation and reset
    /// the rolling safe-failure window immediately so a recovered credential
    /// returns to selection without waiting for timer expiry.
    pub async fn clear_vendor_cooldown(&self, vendor: Uuid) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vendors WHERE id=$1 FOR SHARE)")
                .bind(vendor)
                .fetch_one(&mut *tx)
                .await?;
        if !exists {
            return Ok(None);
        }
        sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id=$1")
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE vendor_cooldowns \
             SET cooldown_until=NULL, requires_recovery_evidence=FALSE, \
                 isolated_credential_revision=NULL, isolation_cause=NULL, isolated_at=NULL, \
                 revalidation_next_check_at=NULL, revalidation_lease_owner=NULL, \
                 revalidation_lease_until=NULL, revalidation_attempts=0 \
             WHERE vendor_id=$1",
        )
        .bind(vendor)
        .execute(&mut *tx)
        .await?;
        let has_model_health: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('vendor_model_health')::text")
                .fetch_one(&mut *tx)
                .await?;
        if has_model_health.is_some() {
            sqlx::query(
                "DELETE FROM vendor_model_health \
                 WHERE vendor_id = $1 AND status IN ('auth_rejected', 'connection_failed')",
            )
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        }
        crate::commit_tx(tx).await?;
        self.vendor_cooldown(vendor).await
    }

    /// Clear active cooldown/isolation ONLY if the vendor is still on
    /// `expected_credential_version` (used after a verified readiness probe so
    /// a slow older probe can never clear a newer credential revision's isolation).
    pub async fn clear_vendor_cooldown_for_revision(
        &self,
        vendor: Uuid,
        expected_credential_version: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let matches: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM vendors WHERE id=$1 AND credential_effective_revision=$2 FOR SHARE)",
        )
        .bind(vendor)
        .bind(expected_credential_version)
        .fetch_one(&mut *tx)
        .await?;
        if !matches {
            crate::commit_tx(tx).await?;
            return Ok(());
        }
        sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id=$1")
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE vendor_cooldowns \
             SET cooldown_until=NULL, requires_recovery_evidence=FALSE, \
                 isolated_credential_revision=NULL, isolation_cause=NULL, isolated_at=NULL, \
                 revalidation_next_check_at=NULL, revalidation_lease_owner=NULL, \
                 revalidation_lease_until=NULL, revalidation_attempts=0 \
             WHERE vendor_id=$1 \
               AND (isolated_credential_revision IS NULL OR isolated_credential_revision = $2)",
        )
        .bind(vendor)
        .bind(expected_credential_version)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Record a model-scoped upstream refusal (`refused`, `region_unavailable`,
    /// `not_found`, `auth_rejected`, or `connection_failed`) linked to the
    /// current `credential_effective_revision`. Auth/connection failures set
    /// `requires_recovery_evidence = TRUE` so timer expiry never auto-restores
    /// a broken source without newer positive verification.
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
        )
        .await
    }

    /// Revision-guarded variant used on live inference responses: resolves
    /// `dispatched_vendor_revision` through `niu_attempt_credential_version` so
    /// a late response from a superseded credential revision NEVER marks a
    /// newly rotated credential unhealthy.
    pub async fn record_vendor_model_unhealthy_for_revision(
        &self,
        vendor_id: Uuid,
        dispatched_vendor_revision: Option<i64>,
        model_alias: &str,
        status: &str,
        http_status: Option<i32>,
        base_ttl_seconds: i64,
    ) -> Result<(), StoreError> {
        if !matches!(
            status,
            "refused" | "not_found" | "region_unavailable" | "auth_rejected" | "connection_failed"
        ) || model_alias.is_empty()
            || model_alias.len() > 200
        {
            return Err(StoreError::InvalidVendor);
        }
        let base_secs = base_ttl_seconds.clamp(60, 604_800);
        let max_secs = base_secs.saturating_mul(4).min(604_800);
        let requires_recovery = matches!(status, "auth_rejected" | "connection_failed");
        sqlx::query(
            "INSERT INTO vendor_model_health(\
                 vendor_id, model_alias, status, http_status, consecutive_failures, \
                 last_checked_at, unhealthy_until, credential_version, requires_recovery_evidence\
             ) \
             SELECT v.id, $2, $3, $4, 1, clock_timestamp(), \
                    clock_timestamp() + make_interval(secs => $5::double precision), \
                    v.credential_effective_revision, $7 \
             FROM vendors v \
             WHERE v.id = $1 \
               AND ( \
                   $8::bigint IS NULL \
                   OR COALESCE(niu_attempt_credential_version(v.id, $8), CASE WHEN $8 >= v.credential_effective_revision THEN v.credential_effective_revision END) = v.credential_effective_revision \
               ) \
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET \
                 status = EXCLUDED.status, \
                 http_status = EXCLUDED.http_status, \
                 consecutive_failures = CASE \
                     WHEN vendor_model_health.credential_version IS DISTINCT FROM EXCLUDED.credential_version THEN 1 \
                     ELSE LEAST(vendor_model_health.consecutive_failures + 1, 10) \
                 END, \
                 last_checked_at = clock_timestamp(), \
                 unhealthy_until = clock_timestamp() + make_interval(secs => LEAST($6::bigint, $5::bigint * (1::bigint << LEAST(vendor_model_health.consecutive_failures, 2)))::double precision), \
                 credential_version = EXCLUDED.credential_version, \
                 requires_recovery_evidence = EXCLUDED.requires_recovery_evidence",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(status)
        .bind(http_status)
        .bind(base_secs)
        .bind(max_secs)
        .bind(requires_recovery)
        .bind(dispatched_vendor_revision)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record an explicit healthy observation (e.g., from an admin or readiness probe).
    pub async fn record_vendor_model_healthy(
        &self,
        vendor_id: Uuid,
        model_alias: &str,
        http_status: Option<i32>,
    ) -> Result<(), StoreError> {
        if model_alias.is_empty() || model_alias.len() > 200 {
            return Err(StoreError::InvalidVendor);
        }
        sqlx::query(
            "INSERT INTO vendor_model_health(\
                 vendor_id, model_alias, status, http_status, consecutive_failures, \
                 last_checked_at, unhealthy_until, credential_version, requires_recovery_evidence\
             ) \
             SELECT v.id, $2, 'healthy', $3, 0, clock_timestamp(), NULL, v.credential_effective_revision, FALSE \
             FROM vendors v WHERE v.id = $1 \
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET \
                 status = 'healthy', \
                 http_status = EXCLUDED.http_status, \
                 consecutive_failures = 0, \
                 last_checked_at = clock_timestamp(), \
                 unhealthy_until = NULL, \
                 credential_version = EXCLUDED.credential_version, \
                 requires_recovery_evidence = FALSE",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(http_status)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Fast hot-path self-healing: clear an unhealthy record when a live
    /// request succeeds, performing zero updates when the model is already clean.
    pub async fn clear_vendor_model_health_if_unhealthy(
        &self,
        vendor_id: Uuid,
        model_alias: &str,
    ) -> Result<(), StoreError> {
        self.clear_vendor_model_health_if_unhealthy_for_revision(vendor_id, None, model_alias)
            .await
    }

    /// Revision-guarded self-healing: a late success from a retired credential
    /// revision MUST NEVER clear a newer credential revision's unhealthy record.
    pub async fn clear_vendor_model_health_if_unhealthy_for_revision(
        &self,
        vendor_id: Uuid,
        dispatched_vendor_revision: Option<i64>,
        model_alias: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE vendor_model_health mh \
             SET status = 'healthy', http_status = 200, consecutive_failures = 0, \
                 last_checked_at = clock_timestamp(), unhealthy_until = NULL, \
                 requires_recovery_evidence = FALSE, \
                 credential_version = v.credential_effective_revision \
             FROM vendors v \
             WHERE v.id = mh.vendor_id \
               AND mh.vendor_id = $1 AND mh.model_alias = $2 \
               AND ( \
                   $3::bigint IS NULL \
                   OR COALESCE(niu_attempt_credential_version(v.id, $3), CASE WHEN $3 >= v.credential_effective_revision THEN v.credential_effective_revision END) = v.credential_effective_revision \
               ) \
               AND (mh.status <> 'healthy' OR mh.unhealthy_until IS NOT NULL OR mh.requires_recovery_evidence)",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(dispatched_vendor_revision)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// List recorded per-model health rows for one upstream connection.
    pub async fn list_vendor_model_health(
        &self,
        vendor_id: Uuid,
    ) -> Result<Vec<VendorModelHealth>, StoreError> {
        let rows = sqlx::query_as::<_, VendorModelHealth>(
            "SELECT vendor_id, model_alias, status, http_status, consecutive_failures, \
                    to_char(last_checked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS last_checked_at, \
                    CASE WHEN unhealthy_until IS NOT NULL THEN to_char(unhealthy_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS unhealthy_until, \
                    niu_vendor_model_health_unhealthy(vendor_id, model_alias) AS active_unhealthy \
             FROM vendor_model_health \
             WHERE vendor_id = $1 \
             ORDER BY active_unhealthy DESC, model_alias ASC",
        )
        .bind(vendor_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Clear per-model unhealthy backoff entries for a connection (all or one alias).
    pub async fn clear_vendor_model_health(
        &self,
        vendor_id: Uuid,
        alias: Option<&str>,
    ) -> Result<u64, StoreError> {
        let affected = if let Some(alias) = alias {
            sqlx::query("DELETE FROM vendor_model_health WHERE vendor_id = $1 AND model_alias = $2")
                .bind(vendor_id)
                .bind(alias)
                .execute(&self.pool)
                .await?
                .rows_affected()
        } else {
            sqlx::query("DELETE FROM vendor_model_health WHERE vendor_id = $1")
                .bind(vendor_id)
                .execute(&self.pool)
                .await?
                .rows_affected()
        };
        Ok(affected)
    }

    /// AO1 (.107): Atomically claim due isolated credentials under a single active lease
    /// per `(vendor_id, credential_effective_revision)`. Skips paused, deleted, or rotated
    /// keys so probes stop automatically once authorization changes.
    pub async fn claim_due_isolated_credential_revalidations(
        &self,
        lease_owner: &str,
        lease_seconds: i64,
        limit: i64,
    ) -> Result<Vec<IsolatedCredentialRevalidationClaim>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let rows: Vec<IsolatedCredentialRevalidationClaim> = sqlx::query_as(
            "WITH due AS ( \
                 SELECT c.vendor_id \
                 FROM vendor_cooldowns c \
                 JOIN vendors v ON v.id = c.vendor_id \
                 LEFT JOIN vendor_supplier_ownership own ON own.vendor_id = v.id \
                 LEFT JOIN provider_businesses p ON p.id = own.provider_id \
                 WHERE v.enabled \
                   AND octet_length(v.credential_ciphertext) > 0 \
                   AND (p.id IS NULL OR p.deleted_at IS NULL) \
                   AND c.requires_recovery_evidence = TRUE \
                   AND c.isolated_credential_revision IS NOT NULL \
                   AND c.isolated_credential_revision = v.credential_effective_revision \
                   AND c.revalidation_next_check_at IS NOT NULL \
                   AND c.revalidation_next_check_at <= clock_timestamp() \
                   AND (c.revalidation_lease_until IS NULL OR c.revalidation_lease_until <= clock_timestamp()) \
                 ORDER BY c.revalidation_next_check_at ASC, c.vendor_id ASC \
                 LIMIT $3 \
                 FOR UPDATE OF c SKIP LOCKED \
             ), \
             claimed AS ( \
                 UPDATE vendor_cooldowns c \
                 SET revalidation_lease_owner = $1, \
                     revalidation_lease_until = clock_timestamp() + make_interval(secs => $2::double precision) \
                 FROM due \
                 WHERE c.vendor_id = due.vendor_id \
                 RETURNING c.vendor_id, c.isolated_credential_revision, c.isolation_cause, c.revalidation_attempts \
             ) \
             SELECT cl.vendor_id, \
                    own.provider_id, \
                    v.adapter, \
                    v.api_base, \
                    COALESCE(vis.integration_type, pis.integration_type, 'custom') AS preset_id, \
                    cl.isolated_credential_revision AS credential_version, \
                    v.credential_ciphertext, \
                    cl.isolation_cause, \
                    cl.revalidation_attempts \
             FROM claimed cl \
             JOIN vendors v ON v.id = cl.vendor_id \
             LEFT JOIN vendor_supplier_ownership own ON own.vendor_id = v.id \
             LEFT JOIN vendor_integration_settings vis ON vis.vendor_id = v.id \
             LEFT JOIN provider_integration_settings pis ON pis.provider_id = own.provider_id",
        )
        .bind(lease_owner)
        .bind(lease_seconds.clamp(15, 300))
        .bind(limit.clamp(1, 32))
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(rows)
    }

    /// Return enabled model routes currently attached to a vendor for platform-funded
    /// readiness verification during AO1 automatic recovery (at most `limit` routes).
    pub async fn vendor_active_revalidation_routes(
        &self,
        vendor_id: Uuid,
        limit: i64,
    ) -> Result<Vec<(String, String, Option<String>)>, StoreError> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT vm.alias, vm.upstream_model, vmr.observed_model_version \
             FROM vendor_models vm \
             LEFT JOIN vendor_model_readiness vmr \
               ON vmr.vendor_id = vm.vendor_id AND vmr.upstream_model = vm.upstream_model \
             WHERE vm.vendor_id = $1 \
               AND vm.enabled \
               AND NOT (vm.capabilities ? 'video_schema') \
             ORDER BY (vmr.stage = 'ready') DESC NULLS LAST, vm.alias ASC \
             LIMIT $2",
        )
        .bind(vendor_id)
        .bind(limit.clamp(1, 16))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Reschedule a still-isolated credential with bounded backoff, guarded by the
    /// exact credential version and active lease owner.
    pub async fn reschedule_isolated_credential_revalidation(
        &self,
        vendor_id: Uuid,
        expected_credential_version: i64,
        lease_owner: &str,
        outcome: &str,
        next_delay_secs: i64,
    ) -> Result<bool, StoreError> {
        let delay = next_delay_secs.clamp(15, 1800);
        let updated = sqlx::query(
            "UPDATE vendor_cooldowns c \
             SET revalidation_attempts = c.revalidation_attempts + 1, \
                 last_revalidation_at = clock_timestamp(), \
                 last_revalidation_outcome = $4, \
                 revalidation_next_check_at = clock_timestamp() + make_interval(secs => $5::double precision), \
                 revalidation_lease_owner = NULL, \
                 revalidation_lease_until = NULL \
             FROM vendors v \
             WHERE v.id = c.vendor_id \
               AND c.vendor_id = $1 \
               AND v.enabled \
               AND v.credential_effective_revision = $2 \
               AND c.requires_recovery_evidence = TRUE \
               AND c.isolated_credential_revision = $2 \
               AND c.revalidation_lease_owner = $3",
        )
        .bind(vendor_id)
        .bind(expected_credential_version)
        .bind(lease_owner)
        .bind(outcome)
        .bind(delay)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// AO1 (.107): Atomically restore an isolated credential on fresh positive verification
    /// for its exact current `expected_credential_version`. Serializes under `vendors FOR UPDATE`
    /// against key rotation, pause, or removal so an obsolete check can never clear a newer key's state.
    pub async fn complete_isolated_credential_revalidation_recovered(
        &self,
        vendor_id: Uuid,
        expected_credential_version: i64,
        lease_owner: &str,
        verified_model_aliases: &[String],
    ) -> Result<bool, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let current_valid: bool = sqlx::query_scalar(
            "SELECT EXISTS ( \
                 SELECT 1 FROM vendors v \
                 LEFT JOIN vendor_supplier_ownership own ON own.vendor_id = v.id \
                 LEFT JOIN provider_businesses p ON p.id = own.provider_id \
                 WHERE v.id = $1 \
                   AND v.enabled \
                   AND octet_length(v.credential_ciphertext) > 0 \
                   AND v.credential_effective_revision = $2 \
                   AND (p.id IS NULL OR p.deleted_at IS NULL) \
                 FOR UPDATE OF v \
             )",
        )
        .bind(vendor_id)
        .bind(expected_credential_version)
        .fetch_one(&mut *tx)
        .await?;
        if !current_valid {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }

        let cleared = sqlx::query(
            "UPDATE vendor_cooldowns \
             SET cooldown_until = NULL, \
                 requires_recovery_evidence = FALSE, \
                 isolated_credential_revision = NULL, \
                 isolation_cause = NULL, \
                 isolated_at = NULL, \
                 revalidation_next_check_at = NULL, \
                 revalidation_lease_owner = NULL, \
                 revalidation_lease_until = NULL, \
                 revalidation_attempts = 0, \
                 last_revalidation_at = clock_timestamp(), \
                 last_revalidation_outcome = 'recovered' \
             WHERE vendor_id = $1 \
               AND (isolated_credential_revision IS NULL OR isolated_credential_revision = $2) \
               AND (revalidation_lease_owner IS NULL OR revalidation_lease_owner = $3)",
        )
        .bind(vendor_id)
        .bind(expected_credential_version)
        .bind(lease_owner)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if cleared == 0 {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }

        sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1")
            .bind(vendor_id)
            .execute(&mut *tx)
            .await?;

        if verified_model_aliases.is_empty() {
            sqlx::query(
                "UPDATE vendor_model_health \
                 SET status = 'healthy', http_status = 200, consecutive_failures = 0, \
                     last_checked_at = clock_timestamp(), unhealthy_until = NULL, \
                     requires_recovery_evidence = FALSE, credential_version = $2 \
                 WHERE vendor_id = $1 \
                   AND status IN ('auth_rejected', 'connection_failed') \
                   AND (credential_version IS NULL OR credential_version = $2)",
            )
            .bind(vendor_id)
            .bind(expected_credential_version)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE vendor_model_health \
                 SET status = 'healthy', http_status = 200, consecutive_failures = 0, \
                     last_checked_at = clock_timestamp(), unhealthy_until = NULL, \
                     requires_recovery_evidence = FALSE, credential_version = $2 \
                 WHERE vendor_id = $1 \
                   AND (model_alias = ANY($3) OR status IN ('auth_rejected', 'connection_failed')) \
                   AND (credential_version IS NULL OR credential_version = $2)",
            )
            .bind(vendor_id)
            .bind(expected_credential_version)
            .bind(verified_model_aliases)
            .execute(&mut *tx)
            .await?;
        }

        // Resolve active incidents for THIS exact credential version via verified readiness_probe,
        // preserving full historical observations and charges untouched.
        sqlx::query(
            "UPDATE connection_incidents \
             SET resolved_at = clock_timestamp(), \
                 resolved_by_credential_revision = $2, \
                 resolution_kind = 'readiness_probe' \
             WHERE vendor_id = $1 \
               AND resolved_at IS NULL \
               AND (credential_version IS NULL OR credential_version = $2)",
        )
        .bind(vendor_id)
        .bind(expected_credential_version)
        .execute(&mut *tx)
        .await?;

        crate::commit_tx(tx).await?;
        Ok(true)
    }

    /// Re-verify live vendor isolation and incident state against the exact expected
    /// revision before running an incident-scoped key replacement (AV1 .128 / 343).
    /// Intentional rotation under Provider Settings does NOT invoke this gate.
    pub async fn check_vendor_incident_recovery_status(
        &self,
        vendor_id: Uuid,
        expected_revision: i64,
        incident_reference: Option<&str>,
    ) -> Result<VendorIncidentRecoveryState, StoreError> {
        let row: Option<(i64, bool, bool, Option<String>)> = sqlx::query_as(
            "SELECT \
                 v.revision, \
                 ( \
                     niu_vendor_cooldown_active(v.id) \
                     AND COALESCE(( \
                         SELECT c.requires_recovery_evidence \
                            AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision \
                         FROM vendor_cooldowns c \
                         WHERE c.vendor_id = v.id \
                     ), FALSE) \
                 ) AS isolated_now, \
                 CASE \
                     WHEN $2::text IS NOT NULL THEN EXISTS ( \
                         SELECT 1 FROM connection_incidents ci \
                         WHERE ci.vendor_id = v.id \
                           AND ci.reference = $2 \
                           AND ci.resolved_at IS NULL \
                     ) \
                     ELSE EXISTS ( \
                         SELECT 1 FROM connection_incidents ci \
                         WHERE ci.vendor_id = v.id \
                           AND ci.resolved_at IS NULL \
                           AND (ci.credential_version IS NULL OR ci.credential_version = v.credential_effective_revision) \
                     ) \
                 END AS incident_still_active, \
                 COALESCE( \
                     ( \
                         SELECT to_char(ci.resolved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
                         FROM connection_incidents ci \
                         WHERE ci.vendor_id = v.id \
                           AND ($2::text IS NULL OR ci.reference = $2) \
                           AND ci.resolved_at IS NOT NULL \
                         ORDER BY ci.resolved_at DESC, ci.id DESC \
                         LIMIT 1 \
                     ), \
                     ( \
                         SELECT to_char(c.last_revalidation_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
                         FROM vendor_cooldowns c \
                         WHERE c.vendor_id = v.id \
                           AND c.last_revalidation_outcome = 'recovered' \
                     ) \
                 ) AS recovered_at \
             FROM vendors v \
             WHERE v.id = $1",
        )
        .bind(vendor_id)
        .bind(incident_reference)
        .fetch_optional(&self.pool)
        .await?;

        let Some((current_revision, isolated_now, incident_still_active, recovered_at)) = row
        else {
            return Ok(VendorIncidentRecoveryState::StaleRevision);
        };
        if current_revision != expected_revision {
            return Ok(VendorIncidentRecoveryState::StaleRevision);
        }
        if isolated_now || incident_still_active {
            return Ok(VendorIncidentRecoveryState::StillRequiresAction);
        }
        let Some(vendor) = self.vendor_detail_json(vendor_id).await? else {
            return Ok(VendorIncidentRecoveryState::StaleRevision);
        };
        Ok(VendorIncidentRecoveryState::AlreadyRecovered {
            recovered_at,
            vendor,
        })
    }
}
