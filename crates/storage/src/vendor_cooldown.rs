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

impl Store {
    /// Selection only. Pinned in-flight work and saved video recovery continue.
    pub async fn vendor_is_cooling_down(&self, vendor: Uuid) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM vendor_cooldowns WHERE vendor_id=$1 AND cooldown_until>statement_timestamp())",
        )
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
                'active',COALESCE(c.cooldown_until>statement_timestamp(),false),\
                'cooldown_until',c.cooldown_until,\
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
        self.record_vendor_retry_after_cooldown_for_revision(vendor, None, cooldown_seconds)
            .await
    }

    /// Generation-isolated Retry-After cooldown: when `expected_revision` is
    /// provided, ignores stale rejections from an older rotated-out credential
    /// generation so they never cool down the newly active key.
    pub async fn record_vendor_retry_after_cooldown_for_revision(
        &self,
        vendor: Uuid,
        expected_revision: Option<i64>,
        cooldown_seconds: i64,
    ) -> Result<(), StoreError> {
        let clamped = cooldown_seconds.clamp(5, 300);
        if let Some(revision) = expected_revision {
            sqlx::query(
                "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until) \
                 SELECT v.id, clock_timestamp() + make_interval(secs => $3::double precision) \
                 FROM vendors v \
                 WHERE v.id = $1 AND v.revision = $2 \
                 ON CONFLICT(vendor_id) DO UPDATE SET cooldown_until = GREATEST(\
                     COALESCE(vendor_cooldowns.cooldown_until, clock_timestamp()), \
                     EXCLUDED.cooldown_until\
                 )",
            )
            .bind(vendor)
            .bind(revision)
            .bind(clamped)
            .execute(&self.pool)
            .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until) \
             VALUES($1, clock_timestamp() + make_interval(secs => $2::double precision)) \
             ON CONFLICT(vendor_id) DO UPDATE SET cooldown_until = GREATEST(\
                 COALESCE(vendor_cooldowns.cooldown_until, clock_timestamp()), \
                 EXCLUDED.cooldown_until\
             )",
        )
        .bind(vendor)
        .bind(clamped)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Platform-only manual override: clear an active cooldown and reset the
    /// rolling safe-failure window immediately so a recovered credential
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
        sqlx::query("UPDATE vendor_cooldowns SET cooldown_until=NULL WHERE vendor_id=$1")
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        self.vendor_cooldown(vendor).await
    }

    /// Record a model-scoped upstream refusal (`refused`, `region_unavailable`,
    /// or `not_found`) with bounded exponential backoff (15m -> 30m -> 60m cap)
    /// without affecting healthy sibling models on the same connection.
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

    /// Generation-isolated per-model unhealthy recording: when `expected_revision`
    /// is provided, ignores stale rejections from an older rotated-out credential
    /// generation so they never taint the newly rotated key.
    pub async fn record_vendor_model_unhealthy_for_revision(
        &self,
        vendor_id: Uuid,
        expected_revision: Option<i64>,
        model_alias: &str,
        status: &str,
        http_status: Option<i32>,
        base_ttl_seconds: i64,
    ) -> Result<(), StoreError> {
        if !matches!(status, "refused" | "not_found" | "region_unavailable")
            || model_alias.is_empty()
            || model_alias.len() > 200
        {
            return Err(StoreError::InvalidVendor);
        }
        let base_secs = base_ttl_seconds.clamp(60, 604_800);
        let max_secs = base_secs.saturating_mul(4).min(604_800);
        if let Some(revision) = expected_revision {
            sqlx::query(
                "INSERT INTO vendor_model_health(vendor_id, model_alias, status, http_status, consecutive_failures, last_checked_at, unhealthy_until) \
                 SELECT v.id, $3, $4, $5, 1, clock_timestamp(), clock_timestamp() + make_interval(secs => $6::double precision) \
                 FROM vendors v \
                 WHERE v.id = $1 AND v.revision = $2 \
                 ON CONFLICT (vendor_id, model_alias) DO UPDATE SET \
                     status = EXCLUDED.status, \
                     http_status = EXCLUDED.http_status, \
                     consecutive_failures = LEAST(vendor_model_health.consecutive_failures + 1, 10), \
                     last_checked_at = clock_timestamp(), \
                     unhealthy_until = clock_timestamp() + make_interval(secs => LEAST($7::bigint, $6::bigint * (1::bigint << LEAST(vendor_model_health.consecutive_failures, 2)))::double precision)",
            )
            .bind(vendor_id)
            .bind(revision)
            .bind(model_alias)
            .bind(status)
            .bind(http_status)
            .bind(base_secs)
            .bind(max_secs)
            .execute(&self.pool)
            .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO vendor_model_health(vendor_id, model_alias, status, http_status, consecutive_failures, last_checked_at, unhealthy_until) \
             VALUES($1, $2, $3, $4, 1, clock_timestamp(), clock_timestamp() + make_interval(secs => $5::double precision)) \
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET \
                 status = EXCLUDED.status, \
                 http_status = EXCLUDED.http_status, \
                 consecutive_failures = LEAST(vendor_model_health.consecutive_failures + 1, 10), \
                 last_checked_at = clock_timestamp(), \
                 unhealthy_until = clock_timestamp() + make_interval(secs => LEAST($6::bigint, $5::bigint * (1::bigint << LEAST(vendor_model_health.consecutive_failures, 2)))::double precision)",
        )
        .bind(vendor_id)
        .bind(model_alias)
        .bind(status)
        .bind(http_status)
        .bind(base_secs)
        .bind(max_secs)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record an explicit healthy observation (e.g., from an admin probe).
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
            "INSERT INTO vendor_model_health(vendor_id, model_alias, status, http_status, consecutive_failures, last_checked_at, unhealthy_until) \
             VALUES($1, $2, 'healthy', $3, 0, clock_timestamp(), NULL) \
             ON CONFLICT (vendor_id, model_alias) DO UPDATE SET \
                 status = 'healthy', \
                 http_status = EXCLUDED.http_status, \
                 consecutive_failures = 0, \
                 last_checked_at = clock_timestamp(), \
                 unhealthy_until = NULL",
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
        sqlx::query(
            "UPDATE vendor_model_health \
             SET status = 'healthy', http_status = 200, consecutive_failures = 0, \
                 last_checked_at = clock_timestamp(), unhealthy_until = NULL \
             WHERE vendor_id = $1 AND model_alias = $2 \
               AND (status <> 'healthy' OR unhealthy_until IS NOT NULL)",
        )
        .bind(vendor_id)
        .bind(model_alias)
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
                    COALESCE(unhealthy_until > statement_timestamp(), FALSE) AS active_unhealthy \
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
}
