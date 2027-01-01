//! Corrections to platform probe expenses. Only a terminal job with a
//! correlated provider receipt is eligible. This path cannot dispatch a
//! request, publish a route, change credentials or post a customer debit.
use crate::{OperatorAuditActor, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeReceiptUsage {
    pub prompt_tokens: i64,
    pub cached_input_tokens: i64,
    pub cache_write_tokens: i64,
    pub completion_tokens: i64,
    pub reasoning_tokens: i64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Executed,
    NotExecuted,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeExpenseReceipt {
    client_request_id: Uuid,
    job_id: Uuid,
    vendor_revision: i64,
    model_alias: String,
    upstream_model: String,
    currency: String,
    provider_request_id_sha256: String,
    receipt_sha256: String,
    provider_confirmed: bool,
    outcome: Outcome,
    actual_cost_nanos: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    usage: Option<ProbeReceiptUsage>,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}

impl ProbeExpenseReceipt {
    fn amount(&self) -> Option<i64> {
        let actual = self.actual_cost_nanos.parse::<i64>().ok()?;
        if !self.provider_confirmed
            || !digest(&self.receipt_sha256)
            || !digest(&self.provider_request_id_sha256)
            || self.receipt_sha256 == self.provider_request_id_sha256
            || actual < 0
            || actual.to_string() != self.actual_cost_nanos
        {
            return None;
        }
        match (&self.outcome, &self.usage) {
            (Outcome::NotExecuted, None) if actual == 0 => Some(0),
            (Outcome::Executed, Some(u))
                if u.prompt_tokens > 0
                    && u.completion_tokens >= 0
                    && u.cached_input_tokens >= 0
                    && u.cache_write_tokens >= 0
                    && u.cached_input_tokens.checked_add(u.cache_write_tokens)?
                        <= u.prompt_tokens
                    && (0..=u.completion_tokens).contains(&u.reasoning_tokens) =>
            {
                Some(actual)
            }
            _ => None,
        }
    }
}

impl Store {
    /// Keyset pagination includes overdue expenses even if newer probes have
    /// filled the connection summary. No request bodies or credential data.
    pub async fn probe_expense_page(
        &self,
        vendor: Uuid,
        before: Option<Uuid>,
        reconciled: bool,
    ) -> Result<Value, StoreError> {
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let mut rows: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'id',e.id,'job_id',e.job_id,'job_kind',j.job_kind,'job_status',j.status,
                'vendor_revision',e.vendor_revision,'model_alias',e.model_alias,
                'upstream_model',e.upstream_model,'currency',e.currency,
                'reserved_bound_nanos',e.reserved_bound_nanos::text,
                'actual_cost_nanos',e.actual_cost_nanos::text,'settlement_status',e.settlement_status,
                'client_request_id',e.rate_snapshot->>'client_request_id',
                'receipt_sha256',r.receipt_sha256,
                'created_at',to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                'settled_at',to_char(e.settled_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'))
             FROM platform_probe_expenses e JOIN vendor_onboarding_jobs j ON j.id=e.job_id
             LEFT JOIN platform_probe_reconciliations r ON r.expense_id=e.id
             WHERE e.vendor_id=$1 AND e.payer='platform'
               AND CASE WHEN $3 THEN r.expense_id IS NOT NULL
                        ELSE e.settlement_status='reconciliation_required' END
               AND ($2::uuid IS NULL OR (e.created_at,e.id) <
                 (SELECT created_at,id FROM platform_probe_expenses WHERE vendor_id=$1 AND id=$2 AND payer='platform'))
             ORDER BY e.created_at DESC,e.id DESC LIMIT 51"
        ).bind(vendor).bind(before).bind(reconciled).fetch_all(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        let next = if rows.len() > 50 {
            rows.truncate(50);
            rows.last().map(|v| &v["id"])
        } else {
            None
        };
        Ok(json!({"data":rows, "next_before":next}))
    }

    /// The calculator receives the locked, original purchase rates. No live
    /// offer, provider credential, inferred usage or replacement price is used.
    pub async fn reconcile_probe_expense(
        &self,
        vendor: Uuid,
        expense: Uuid,
        receipt: ProbeExpenseReceipt,
        actor: OperatorAuditActor,
        calculate: impl FnOnce(&Value, &ProbeReceiptUsage) -> Option<i64>,
    ) -> Result<Option<Value>, StoreError> {
        let actual = receipt.amount().ok_or(StoreError::InvalidObservation)?;
        if expense != receipt.client_request_id {
            return Err(StoreError::Conflict);
        }
        let mut tx = self.begin_bounded_recording().await?;
        // A provider response can never act as a platform attestation. Only
        // the immutable correction ledger may authorize an identical replay.
        let row = sqlx::query(
            "SELECT e.job_id,e.provider_id,e.vendor_revision,e.model_alias,e.upstream_model,e.currency,
                    e.reserved_bound_nanos,e.rate_snapshot,e.settlement_status,
                    j.probe_spent_nanos,
                    (j.status IN ('succeeded','failed','cancelled') AND j.probe_payer=e.payer
                      AND j.probe_budget_currency=e.currency AND e.actual_cost_nanos IS NULL
                      AND e.settled_at IS NULL AND p.probe_state='dispatched_uncertain'
                      AND p.vendor_revision=e.vendor_revision AND p.upstream_model=e.upstream_model
                      AND p.currency=e.currency AND p.actual_cost_nanos IS NULL
                      AND p.cost_nanos=e.reserved_bound_nanos AND p.reserved_cost_nanos=e.reserved_bound_nanos
                      AND p.rate_snapshot=e.rate_snapshot) IS TRUE AS eligible,
                    p.http_status, e.prompt_tokens,e.cached_input_tokens,e.completion_tokens,e.reasoning_tokens
             FROM platform_probe_expenses e
             JOIN vendor_onboarding_jobs j ON j.id=e.job_id AND j.vendor_id=e.vendor_id
             JOIN vendor_onboarding_job_probes p ON p.job_id=j.id AND p.vendor_id=e.vendor_id
                 AND p.model_alias=e.model_alias
             WHERE e.id=$1 AND e.vendor_id=$2 AND e.payer='platform'
             FOR UPDATE OF j,p,e"
        ).bind(expense).bind(vendor).fetch_optional(&mut *tx).await?;
        let Some(row) = row else { return Ok(None) };
        let job: Uuid = row.try_get("job_id")?;
        let snapshot: Value = row.try_get("rate_snapshot")?;
        if receipt.job_id != job
            || receipt.vendor_revision != row.try_get::<i64, _>("vendor_revision")?
            || receipt.model_alias != row.try_get::<String, _>("model_alias")?
            || receipt.upstream_model != row.try_get::<String, _>("upstream_model")?
            || receipt.currency != row.try_get::<String, _>("currency")?
            || snapshot["client_request_id"] != json!(expense)
        {
            return Err(StoreError::Conflict);
        }
        let (status, probe) = match receipt.outcome {
            Outcome::Executed => ("settled", "confirmed_unverified"),
            Outcome::NotExecuted => ("released_not_executed", "confirmed_not_executed"),
        };
        let proof = json!(receipt);
        let result = |replayed: bool| {
            json!({"data":{"id":expense,"job_id":job,
            "settlement_status":status,"actual_cost_nanos":actual.to_string(),
            "currency":receipt.currency,"receipt_sha256":receipt.receipt_sha256,"replayed":replayed}})
        };
        // Read after taking the expense lock. A concurrent writer can have
        // committed a receipt while the initial SELECT FOR UPDATE waited.
        let previous: Option<Value> = sqlx::query_scalar(
            "SELECT receipt FROM platform_probe_reconciliations WHERE expense_id=$1",
        )
        .bind(expense)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(previous) = previous {
            if previous != proof || row.try_get::<String, _>("settlement_status")? != status {
                return Err(StoreError::Conflict);
            }
            crate::commit_tx(tx).await?;
            return Ok(Some(result(true)));
        }
        let reserved: i64 = row.try_get("reserved_bound_nanos")?;
        let spent: i64 = row.try_get("probe_spent_nanos")?;
        if !row.try_get::<bool, _>("eligible")?
            || row.try_get::<String, _>("settlement_status")? != "reconciliation_required"
            || spent < reserved
            || (spent - reserved).checked_add(actual).is_none()
        {
            return Err(StoreError::Conflict);
        }
        let usage = receipt.usage.as_ref();
        if let Some(u) = usage {
            if snapshot["currency"] != receipt.currency || calculate(&snapshot, u) != Some(actual) {
                return Err(StoreError::InvalidPrice);
            }
        } else if row
            .try_get::<Option<i32>, _>("http_status")?
            .is_some_and(|s| (200..300).contains(&s))
        {
            return Err(StoreError::Conflict);
        }
        for (field, reported) in [
            ("prompt_tokens", usage.map(|u| u.prompt_tokens)),
            ("cached_input_tokens", usage.map(|u| u.cached_input_tokens)),
            ("completion_tokens", usage.map(|u| u.completion_tokens)),
            ("reasoning_tokens", usage.map(|u| u.reasoning_tokens)),
        ] {
            if let Some(original) = row.try_get::<Option<i64>, _>(field)?
                && Some(original) != reported
            {
                return Err(StoreError::Conflict);
            }
        }

        let (kind, operator) = actor.kind_and_id();
        let saved = sqlx::query(
            "INSERT INTO platform_probe_reconciliations
                (expense_id,actor_kind,actor_operator_id,receipt,provider_request_id_sha256,receipt_sha256)
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING"
        ).bind(expense).bind(kind).bind(operator).bind(proof)
            .bind(&receipt.provider_request_id_sha256).bind(&receipt.receipt_sha256)
            .execute(&mut *tx).await?;
        if saved.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        sqlx::query(
            "UPDATE platform_probe_expenses SET settlement_status=$2,actual_cost_nanos=$3,
             prompt_tokens=$4,cached_input_tokens=$5,completion_tokens=$6,reasoning_tokens=$7,
             settled_at=clock_timestamp() WHERE id=$1",
        )
        .bind(expense)
        .bind(status)
        .bind(actual)
        .bind(usage.map(|u| u.prompt_tokens))
        .bind(usage.map(|u| u.cached_input_tokens))
        .bind(usage.map(|u| u.completion_tokens))
        .bind(usage.map(|u| u.reasoning_tokens))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vendor_onboarding_job_probes SET probe_state=$3,actual_cost_nanos=$4,
               cost_nanos=$4,updated_at=clock_timestamp() WHERE job_id=$1 AND model_alias=$2",
        )
        .bind(job)
        .bind(&receipt.model_alias)
        .bind(probe)
        .bind(actual)
        .execute(&mut *tx)
        .await?;
        crate::vendor_credentials::adjust_probe_budget(&mut tx, job, reserved, actual).await?;
        if let Some(provider) = row.try_get::<Option<Uuid>, _>("provider_id")? {
            sqlx::query(
                "INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id)
                 VALUES($1,$2,$3,'probe_expense_reconciled',$4)"
            ).bind(provider).bind(kind).bind(operator).bind(expense).execute(&mut *tx).await?;
        }
        crate::commit_tx(tx).await?;
        Ok(Some(result(false)))
    }
}
