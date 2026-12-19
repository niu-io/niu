//! Explicit, expiring platform authorization for HTTP 429 recovery.
//! Count full dispatch bounds, never estimates of unused funds or prior run budgets.
use crate::{OperatorAuditActor, Store, StoreError};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

impl Store {
    pub async fn rate_recovery(&self, vendor: Uuid) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'version',COALESCE(r.version,0),
                'active',COALESCE(r.cap_nanos>0 AND r.vendor_revision=v.revision AND v.enabled
                    AND r.expires_at>clock_timestamp(),false),
                'expires_at',r.expires_at,'currency',r.currency,
                'cap_nanos',COALESCE(r.cap_nanos,0),'allocated_nanos',COALESCE(r.allocated_nanos,0))
             FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id
             LEFT JOIN LATERAL (SELECT * FROM provider_rate_recovery
               WHERE vendor_id=v.id ORDER BY version DESC LIMIT 1) r ON true
             WHERE v.id=$1 AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id)"
        ).bind(vendor).fetch_optional(&self.pool).await?)
    }

    pub async fn set_rate_recovery(
        &self,
        vendor: Uuid,
        revision: i64,
        version: i64,
        currency: &str,
        cap: i64,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        if !(0..=50_000_000).contains(&cap) || !matches!(currency, "USD" | "CNY") || version < 0 {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        // Serialize decisions and dispatch reservations, including the first grant.
        sqlx::query_scalar::<_, Uuid>(
            "SELECT v.id FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id=v.id
             WHERE v.id=$1 AND v.revision=$2 AND NOT EXISTS
                (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id)
               AND ($3 OR (v.enabled AND octet_length(v.credential_ciphertext)>0
                AND m.paused_at IS NULL AND m.retired_at IS NULL))
             FOR UPDATE OF v",
        )
        .bind(vendor)
        .bind(revision)
        .bind(cap == 0)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let (kind, op) = actor.kind_and_id();
        let written=sqlx::query(
            "INSERT INTO provider_rate_recovery
                (vendor_id,version,vendor_revision,currency,cap_nanos,expires_at,actor_kind,actor_operator_id)
             SELECT $1,$2::bigint+1,$3,$4,$5,clock_timestamp()+interval '24 hours',$6,$7
             WHERE $2=COALESCE((SELECT max(version) FROM provider_rate_recovery WHERE vendor_id=$1),0)"
        ).bind(vendor).bind(version).bind(revision).bind(currency).bind(cap).bind(kind).bind(op)
         .execute(&mut *tx).await?;
        if written.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        if cap > 0 {
            sqlx::query("UPDATE vendor_model_health SET auto_recheck_state='scheduled',auto_recheck_blocked_reason=NULL
                WHERE vendor_id=$1 AND status='rate_limited' AND auto_recheck_state='budget_required'
                AND auto_recheck_blocked_reason='explicit_paid_probe_authorization_required'")
                .bind(vendor).execute(&mut *tx).await?;
        }
        crate::commit_tx(tx).await
    }
}

pub(crate) async fn reserve_rate_recovery(
    tx: &mut Transaction<'_, Postgres>,
    input: &crate::ReserveJobProbeInput<'_>,
) -> Result<(), StoreError> {
    // Re-read after acquiring the same lock as revocation. No stale worker, late
    // failure, changed mapping, uncertain dispatch or fresh wait may consume a grant.
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM vendors WHERE id=$1 AND enabled AND revision=$2 FOR UPDATE",
    )
    .bind(input.vendor_id)
    .bind(input.vendor_revision)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(StoreError::Conflict)?;
    // A disabled or replaced offer must never fund an unattended check.
    let offer_revision = input
        .rate_snapshot
        .get("offer_revision")
        .and_then(Value::as_str)
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or(StoreError::Conflict)?;
    sqlx::query_scalar::<_, Uuid>(
        "SELECT o.id FROM provider_offers o
         JOIN vendor_model_health h ON h.model_alias=o.model_alias AND h.vendor_id=$1
         WHERE o.model_alias=$2 AND o.active AND o.current_revision=$3 FOR SHARE OF o,h",
    )
    .bind(input.vendor_id)
    .bind(input.model_alias)
    .bind(offer_revision)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(StoreError::Conflict)?;
    let reserved = sqlx::query(
        "UPDATE provider_rate_recovery r SET allocated_nanos=r.allocated_nanos+$1
         FROM vendor_onboarding_jobs j JOIN vendor_model_health h ON h.vendor_id=j.vendor_id
         JOIN vendor_models m ON m.alias=h.model_alias
         WHERE j.id=$2 AND j.vendor_id=$3 AND j.expected_vendor_revision=$4
           AND r.vendor_id=j.vendor_id AND r.vendor_revision=$4 AND r.currency=$5
           AND r.version=(j.retail_publication_policy->>'recovery_version')::bigint
           AND r.version=(SELECT max(version) FROM provider_rate_recovery WHERE vendor_id=$3)
           AND r.expires_at>clock_timestamp() AND r.cap_nanos-r.allocated_nanos >= $1
           AND h.model_alias=$6 AND h.status='rate_limited' AND h.auto_recheck_state='in_progress'
           AND h.auto_recheck_lease_owner=j.retail_publication_policy->>'recovery_lease'
           AND h.auto_recheck_lease_expires_at>clock_timestamp()
           AND COALESCE(h.retry_after_until<=clock_timestamp(),true)
           AND COALESCE(h.unhealthy_until<=clock_timestamp(),true)
           AND m.enabled AND m.upstream_model=$7 AND niu_vendor_serves_model($3,$6)
           AND niu_vendor_model_health_isolated($3,$6) AND NOT niu_vendor_cooldown_isolated($3)
           AND NOT EXISTS (SELECT 1 FROM vendor_onboarding_job_probes p
                WHERE p.vendor_id=$3 AND p.probe_state='dispatched_uncertain')",
    )
    .bind(input.reserved_bound_nanos)
    .bind(input.job_id)
    .bind(input.vendor_id)
    .bind(input.vendor_revision)
    .bind(input.currency)
    .bind(input.model_alias)
    .bind(input.upstream_model)
    .execute(&mut **tx)
    .await?;
    if reserved.rows_affected() != 1 {
        return Err(StoreError::Conflict);
    }
    Ok(())
}
