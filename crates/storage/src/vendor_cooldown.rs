//! Credential-local safe-failure cooldown, independent of dispatch rate limits.
use crate::{Store, StoreError};
use serde_json::Value;
use uuid::Uuid;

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
        let clamped = cooldown_seconds.clamp(5, 300);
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
}
