//! Exact, terminal observations only. No request/response bodies, keys, prices,
//! account balances or caller-supplied patches to the original dispatch.
use crate::{
    GatewayCompletion, ModalityTokenDetail, RequestChoiceFinish, RequestTokenCategories, Store,
    StoreError, TenantScope,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayReceipt {
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub attempt_id: Uuid,
    pub completion_id: String,
    pub usage: (u64, u64),
    pub provider_model: Option<String>,
    pub token_categories: Option<RequestTokenCategories>,
    pub finish_reasons: Option<Vec<RequestChoiceFinish>>,
    pub modalities: Vec<ModalityTokenDetail>,
}

impl GatewayReceipt {
    pub(crate) fn completion(&self) -> GatewayCompletion {
        GatewayCompletion {
            scope: TenantScope {
                organization_id: self.organization_id,
                project_id: self.project_id,
            },
            attempt_id: self.attempt_id,
            usage: Some(self.usage),
            provider_model: self.provider_model.clone(),
            token_categories: self.token_categories,
            finish_reasons: self.finish_reasons.clone(),
        }
    }

    pub(crate) async fn bind_metadata(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), StoreError> {
        let id = self.completion_id.as_str();
        if id.trim() != id || id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
            return Err(StoreError::InvalidUsage);
        }
        // The row lock lasts through the scoped usage UPDATE, its exact-match
        // check on retry, and the category/finish inserts. No conflicting
        // observation may replace even part of an earlier completion.
        let terminal: bool = sqlx::query_scalar(
            "SELECT a.execution='confirmed_completed' FROM attempts a
             WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3
               AND a.dispatched_at IS NOT NULL
               AND ((a.execution='may_have_executed' AND (a.completion_id IS NULL OR a.completion_id=$4))
                    OR (a.execution='confirmed_completed' AND a.completion_id=$4))
               AND NOT EXISTS (SELECT FROM request_failures f WHERE f.attempt_id=a.id)
             FOR UPDATE OF a")
            .bind(self.attempt_id).bind(self.organization_id).bind(self.project_id).bind(id)
            .fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;

        if terminal {
            let categories = self.token_categories;
            let finish = self
                .finish_reasons
                .clone()
                .map(Store::validate_and_serialize_finish_reasons)
                .transpose()?;
            let same: bool = sqlx::query_scalar(
                "SELECT c.cached_input_tokens IS NOT DISTINCT FROM $2
                    AND c.cache_write_input_tokens IS NOT DISTINCT FROM $3
                    AND c.reasoning_output_tokens IS NOT DISTINCT FROM $4
                    AND f.choices IS NOT DISTINCT FROM $5
                 FROM attempts a LEFT JOIN request_token_categories c ON c.attempt_id=a.id
                 LEFT JOIN request_finish_reasons f ON f.attempt_id=a.id WHERE a.id=$1",
            )
            .bind(self.attempt_id)
            .bind(categories.and_then(|v| v.cached_input_tokens))
            .bind(categories.and_then(|v| v.cache_write_input_tokens))
            .bind(categories.and_then(|v| v.reasoning_output_tokens))
            .bind(finish)
            .fetch_one(&mut **tx)
            .await?;
            if !same {
                return Err(StoreError::Conflict);
            }
        } else {
            sqlx::query("UPDATE attempts SET completion_id=$2 WHERE id=$1")
                .bind(self.attempt_id)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        let mut expected = self.modalities.clone();
        expected.sort_by(|a, b| a.modality.cmp(&b.modality));
        if expected.len() > 6 || expected.windows(2).any(|w| w[0].modality == w[1].modality) {
            return Err(StoreError::InvalidUsage);
        }
        for m in &expected {
            if !matches!(
                m.modality.as_str(),
                "TEXT" | "IMAGE" | "AUDIO" | "VIDEO" | "DOCUMENT" | "OTHER"
            ) || m.input_tokens < 0
                || m.output_tokens < 0
                || !(0..=m.input_tokens).contains(&m.cached_input_tokens)
            {
                return Err(StoreError::InvalidUsage);
            }
            if !terminal {
                sqlx::query(
                    "INSERT INTO request_modality_token_details
                     (attempt_id, modality, input_tokens, cached_input_tokens, output_tokens)
                     VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING",
                )
                .bind(self.attempt_id)
                .bind(&m.modality)
                .bind(m.input_tokens)
                .bind(m.cached_input_tokens)
                .bind(m.output_tokens)
                .execute(&mut **tx)
                .await?;
            }
        }
        let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
            "SELECT modality,input_tokens,cached_input_tokens,output_tokens
             FROM request_modality_token_details WHERE attempt_id=$1 ORDER BY modality FOR UPDATE",
        )
        .bind(self.attempt_id)
        .fetch_all(&mut **tx)
        .await?;
        if !rows.into_iter().eq(expected.into_iter().map(|m| {
            (
                m.modality,
                m.input_tokens,
                m.cached_input_tokens,
                m.output_tokens,
            )
        })) {
            return Err(StoreError::Conflict);
        }
        Ok(())
    }
}

impl Store {
    /// Maintenance only. Verify the existing schema without running migrations.
    /// Two connections allow the customer and Provider ledgers to settle in parallel.
    pub async fn connect_completion_recovery(url: &str) -> Result<Self, StoreError> {
        let options = url.parse::<sqlx::postgres::PgConnectOptions>()?.options([
            ("statement_timeout", "5s"),
            ("lock_timeout", "1s"),
            ("idle_in_transaction_session_timeout", "15s"),
        ]);
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .connect_with(options)
            .await?;
        let store = Self::from_pool(pool);
        store.require_current_inspection_schema().await?;
        Ok(store)
    }

    /// A queued receipt is removable only after the scoped observation and its
    /// bound ledgers are visible. This read never derives prices or releases a
    /// hold. A missing binding is legitimate, a missing bound posting is not.
    pub async fn verify_recovered_receipt(
        &self,
        receipt: &GatewayReceipt,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let recorded = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT FROM attempts a
                WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3
                  AND a.execution='confirmed_completed' AND a.usage_confidence='provider_reported'
                  AND a.completion_id=$4 AND a.prompt_tokens=$5 AND a.completion_tokens=$6
                  AND NOT EXISTS (
                    SELECT FROM cost_reservations r
                    LEFT JOIN cost_entries c USING (attempt_id)
                    WHERE r.attempt_id=a.id AND (r.state<>'settled' OR c.attempt_id IS NULL))
                  AND NOT EXISTS (
                    SELECT FROM customer_attempt_tariffs t
                    LEFT JOIN customer_charges c USING (attempt_id)
                    WHERE t.attempt_id=a.id AND c.attempt_id IS NULL)
                  AND NOT EXISTS (
                    SELECT FROM customer_attempt_balance_accounts b
                    LEFT JOIN customer_charges c USING (attempt_id)
                    WHERE b.attempt_id=a.id AND (c.attempt_id IS NULL OR (
                        c.amount_nanos>0 AND NOT EXISTS (
                            SELECT FROM customer_balance_entries e
                            WHERE e.attempt_id=a.id AND e.account_id=b.account_id
                              AND e.kind='charge' AND e.amount_nanos=-c.amount_nanos))))
                  AND NOT EXISTS (
                    SELECT FROM customer_balance_reservations r
                    WHERE r.attempt_id=a.id AND r.released_at IS NULL)
                  AND NOT EXISTS (
                    SELECT FROM customer_unit_attempt_tariffs t
                    LEFT JOIN customer_unit_text_charges c USING (attempt_id)
                    WHERE t.attempt_id=a.id AND c.attempt_id IS NULL)
                  AND NOT EXISTS (
                    SELECT FROM customer_unit_reservations r
                    LEFT JOIN customer_unit_resolutions s USING (attempt_id)
                    WHERE r.attempt_id=a.id AND s.attempt_id IS NULL)
                  AND NOT EXISTS (
                    SELECT FROM provider_attempt_offers o
                    LEFT JOIN provider_earnings e USING (attempt_id)
                    WHERE o.attempt_id=a.id AND e.attempt_id IS NULL)
            )",
        )
        .bind(receipt.attempt_id)
        .bind(receipt.organization_id)
        .bind(receipt.project_id)
        .bind(&receipt.completion_id)
        .bind(i64::try_from(receipt.usage.0).map_err(|_| StoreError::InvalidUsage)?)
        .bind(i64::try_from(receipt.usage.1).map_err(|_| StoreError::InvalidUsage)?)
        .fetch_one(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        recorded.then_some(()).ok_or(StoreError::Unresolved)
    }
}
