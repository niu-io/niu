//! Receipt-only reconciliation. A platform administrator attests the origin
//! of a provider statement. Its hashes support audit and replay detection,
//! they do not authenticate the issuer or prove model readiness.
use super::onboarding::VerifiedProbeRates;
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, header},
};
use niu_storage::{ProbeExpenseReceipt, ProbeReceiptUsage, StoreError};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

type PrivateResponse = ([(header::HeaderName, &'static str); 1], Json<Value>);

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Selection {
    #[default]
    Pending,
    Reconciled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Page {
    before: Option<Uuid>,
    #[serde(default)]
    status: Selection,
}

// Health, onboarding and protocol verification share the pricing calculator.
// Deserialize the two saved rate formats explicitly. Missing base prices or
// malformed optional rates must never become silently free.
#[derive(Deserialize)]
struct Snapshot {
    currency: String,
    #[serde(alias = "prompt_rate_per_1m_nanos")]
    prompt_rate: i64,
    #[serde(alias = "completion_rate_per_1m_nanos")]
    completion_rate: i64,
    #[serde(alias = "cached_prompt_rate_per_1m_nanos")]
    cached_prompt_rate: Option<i64>,
    #[serde(alias = "cache_write_prompt_rate_per_1m_nanos")]
    cache_write_prompt_rate: Option<i64>,
    #[serde(alias = "reasoning_completion_rate_per_1m_nanos")]
    reasoning_completion_rate: Option<i64>,
    #[serde(default)]
    purchase_request_fee_nanos: i64,
    #[serde(default)]
    context_tiers: Vec<niu_storage::ContextPriceTier>,
}

fn cost(snapshot: &Value, usage: &ProbeReceiptUsage) -> Option<i64> {
    let saved: Snapshot = serde_json::from_value(snapshot.clone()).ok()?;
    if saved.purchase_request_fee_nanos < 0 {
        return None;
    }
    let rates = VerifiedProbeRates {
        currency: saved.currency,
        unit: "token".to_owned(),
        model_kind: "generate_text".to_owned(),
        prompt_rate_per_1m_nanos: saved.prompt_rate,
        completion_rate_per_1m_nanos: saved.completion_rate,
        cached_prompt_rate_per_1m_nanos: saved.cached_prompt_rate,
        context_tiers: saved.context_tiers,
        effective_from_epoch: None,
        effective_until_epoch: None,
        rate_snapshot: json!({
            "purchase_request_fee_nanos": saved.purchase_request_fee_nanos,
            "cache_write_prompt_rate_per_1m_nanos": saved.cache_write_prompt_rate,
            "reasoning_completion_rate_per_1m_nanos": saved.reasoning_completion_rate
        }),
    };
    rates.protocol_cost(
        usage.prompt_tokens,
        usage.completion_tokens,
        usage.cached_input_tokens,
        usage.reasoning_tokens,
        &json!({"cache_creation_input_tokens":usage.cache_write_tokens}),
    )
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/expenses",
///   "method": "get",
///   "operation": {
///     "x-niu-implementation": "implemented",
///     "operationId": "listProviderProbeExpenses",
///     "summary": "Inspect pending or reconciled platform probe expenses",
///     "description": "Platform administrators only. Pages contain up to 50 platform-paid records, newest first. Follow next_before as before. A missing client_request_id means no correlated receipt can be submitted. This endpoint never calls a Provider.",
///     "security": [{"bearerAuth":[]}],
///     "parameters": [{"name":"id","in":"path","required":true,"schema":{"type":"string","format":"uuid"}},{"name":"before","in":"query","schema":{"type":"string","format":"uuid"}},{"name":"status","in":"query","schema":{"type":"string","enum":["pending","reconciled"],"default":"pending"}}],
///     "responses": {"200":{"description":"A private page without request bodies or credentials","content":{"application/json":{"schema":{"type":"object","additionalProperties":false,"required":["data","next_before"],"properties":{"data":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["id","job_id","vendor_revision","model_alias","upstream_model","currency","job_kind","job_status","reserved_bound_nanos","actual_cost_nanos","settlement_status","client_request_id","receipt_sha256","created_at","settled_at"],"properties":{"id":{"type":"string","format":"uuid"},
///       "job_id":{"type":"string","format":"uuid"},
///       "vendor_revision":{"type":"integer","minimum":1,"format":"int64"},
///       "model_alias":{"type":"string"},
///       "upstream_model":{"type":"string"},
///       "currency":{"type":"string","pattern":"^[A-Z]{3}$"},
///       "job_kind":{"type":"string"},
///       "job_status":{"type":"string"},
///       "reserved_bound_nanos":{"type":"string","pattern":"^(0|[1-9][0-9]*)$"},
///       "actual_cost_nanos":{"type":["string","null"]},
///       "settlement_status":{"type":"string","enum":["reconciliation_required","settled","released_not_executed"]},
///       "client_request_id":{"type":["string","null"],"format":"uuid"},
///       "receipt_sha256":{"type":["string","null"]},
///       "created_at":{"type":"string","format":"date-time"},
///       "settled_at":{"type":["string","null"],"format":"date-time"}}}},
///       "next_before":{"type":["string","null"],"format":"uuid"}}}}}},
///       "400":{"description":"Invalid input"},
///       "401":{"description":"An administrator credential is required"},
///       "403":{"description":"Platform administrator access is required"},
///       "503":{"description":"The database is unavailable or busy"}}
///   }
/// }
/// ```
pub(crate) async fn list(
    State(state): State<AppState>,
    Path(vendor): Path<Uuid>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> Result<PrivateResponse, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let result = state
        .store
        .probe_expense_page(
            vendor,
            page.before,
            matches!(page.status, Selection::Reconciled),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile",
///   "method": "post",
///   "operation": {
///     "x-niu-implementation": "implemented",
///     "operationId": "reconcileProviderProbeExpense",
///     "summary": "Record a Provider statement for one uncertain platform expense",
///     "description": "Platform administrators only. Use the X-Client-Request-Id observed by the Provider, the SHA-256 of its request identifier in UTF-8 and the digest of the original receipt for this one request. The caller attests the source. Hashes detect reuse and do not authenticate the issuer. For executed requests include all five token counts, including cache reads and writes in prompt tokens and reasoning in completion tokens. For not_executed require explicit confirmation of non-execution, zero cost and null usage. Supply the exact purchase amount as a decimal string in nanounits. Only terminal jobs qualify. Exact repeats return the saved outcome. No inference, customer charge or route activation occurs.",
///     "security": [{"bearerAuth":[]}],
///     "parameters": [{"name":"id","in":"path","required":true,"schema":{"type":"string","format":"uuid"}},{"name":"expense","in":"path","required":true,"schema":{"type":"string","format":"uuid"}}],
///     "requestBody": {"required":true,"content":{"application/json":{"schema":{"type":"object","additionalProperties":false,"required":["job_id","vendor_revision","model_alias","upstream_model","currency","client_request_id","provider_request_id_sha256","receipt_sha256","provider_confirmed","outcome","actual_cost_nanos","usage"],"properties":{"job_id":{"type":"string","format":"uuid"},
///       "vendor_revision":{"type":"integer","minimum":1,"format":"int64"},
///       "model_alias":{"type":"string"},
///       "upstream_model":{"type":"string"},
///       "currency":{"type":"string","pattern":"^[A-Z]{3}$"},
///       "client_request_id":{"type":"string","format":"uuid"},
///       "provider_request_id_sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},
///       "receipt_sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},
///       "provider_confirmed":{"type":"boolean","enum":[true]},
///       "outcome":{"type":"string","enum":["executed","not_executed"]},
///       "actual_cost_nanos":{"type":"string","pattern":"^(0|[1-9][0-9]*)$"},
///       "usage":{"oneOf":[{"type":"object","additionalProperties":false,"required":["prompt_tokens","cached_input_tokens","cache_write_tokens","completion_tokens","reasoning_tokens"],"properties":{"prompt_tokens":{"type":"integer","minimum":1,"format":"int64"},
///       "cached_input_tokens":{"type":"integer","minimum":0,"format":"int64"},
///       "cache_write_tokens":{"type":"integer","minimum":0,"format":"int64"},
///       "completion_tokens":{"type":"integer","minimum":0,"format":"int64"},
///       "reasoning_tokens":{"type":"integer","minimum":0,"format":"int64"}}},{"type":"null"}]}}}}}},
///     "responses": {"200":{"description":"Recorded or replayed expense","content":{"application/json":{"schema":{"type":"object","additionalProperties":false,"required":["data"],"properties":{"data":{"type":"object","additionalProperties":false,"required":["id","job_id","settlement_status","actual_cost_nanos","currency","receipt_sha256","replayed"],"properties":{"id":{"type":"string","format":"uuid"},
///       "job_id":{"type":"string","format":"uuid"},
///       "settlement_status":{"type":"string","enum":["settled","released_not_executed"]},
///       "actual_cost_nanos":{"type":"string","pattern":"^(0|[1-9][0-9]*)$"},
///       "currency":{"type":"string","pattern":"^[A-Z]{3}$"},
///       "receipt_sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},
///       "replayed":{"type":"boolean"}}}}}}}},
///       "400":{"description":"Invalid input"},
///       "401":{"description":"An administrator credential is required"},
///       "403":{"description":"Platform administrator access is required"},
///       "404":{"description":"No platform expense for this connection"},
///       "409":{"description":"Ineligible job, conflicting evidence or reused receipt"},
///       "413":{"description":"The statement exceeds 8192 bytes"},
///       "503":{"description":"The database is unavailable or busy"}}
///   }
/// }
/// ```
pub(crate) async fn reconcile(
    State(state): State<AppState>,
    Path((vendor, expense)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<PrivateResponse, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let actor = super::agreements::resolve_actor(&auth);
    let receipt: ProbeExpenseReceipt = serde_json::from_slice(&body).map_err(|_| {
        ApiError::invalid_request(
            "Use the provider statement fields only. Omit all request and response content.",
        )
    })?;
    let result=state.store.reconcile_probe_expense(vendor,expense,receipt,actor,cost).await
        .map_err(|err|match err {
            StoreError::InvalidObservation=>ApiError::invalid_request("Complete the provider confirmation, statement hashes, exact amount and usage for this outcome."),
            StoreError::InvalidPrice=>ApiError::invalid_request("The statement amount and token usage must match the original purchase price."),
            StoreError::Conflict=>ApiError::conflict_message("The probe is ineligible, has different recorded evidence, or the receipt was already used."),
            other=>ApiError::from_store(other)
        })?.ok_or_else(ApiError::not_found)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_cost_uses_recorded_meter_subsets_and_flat_fee() {
        let usage = ProbeReceiptUsage {
            prompt_tokens: 14,
            cached_input_tokens: 4,
            cache_write_tokens: 3,
            completion_tokens: 10,
            reasoning_tokens: 6,
        };
        for prefix in ["", "_per_1m_nanos"] {
            let snapshot = json!({
                "currency":"USD",
                format!("prompt_rate{prefix}"): 1_000_000,
                format!("completion_rate{prefix}"): 2_000_000,
                format!("cached_prompt_rate{prefix}"): 500_000,
                format!("cache_write_prompt_rate{prefix}"): 3_000_000,
                format!("reasoning_completion_rate{prefix}"): 4_000_000,
                "purchase_request_fee_nanos": 1,
            });
            assert_eq!(cost(&snapshot, &usage), Some(7 + 2 + 9 + 8 + 24 + 1));
            let mut invalid = snapshot;
            invalid["purchase_request_fee_nanos"] = json!("invalid");
            assert_eq!(cost(&invalid, &usage), None);
        }
        assert_eq!(cost(&json!({"currency":"USD"}), &usage), None);
    }
}
