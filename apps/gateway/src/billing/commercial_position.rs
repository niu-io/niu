//! Platform-only commercial comparison; no customer or Provider-member entry.
use super::{ApiError, AppState, HeaderMap, Json, Query, State, Value};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionQuery {
    currency: String,
    days: Option<i32>,
    from: Option<String>,
    until: Option<String>,
    supplier: Option<uuid::Uuid>,
    model: Option<String>,
    pending_before: Option<uuid::Uuid>,
    pending_limit: Option<i32>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/finance/position",
///   "method": "get",
///   "operation": {
///     "operationId": "getCommercialPosition",
///     "summary": "Compare installation commercial Provider positions",
///     "description": "Explicit late-grant applications against a cohort charge reduce net revenue and increase sales allowance without repricing nominal charges or Provider payable. Their refund restoration is included in recorded refund gift allocation once. Explicit platform administrator only. One current database snapshot for a UTC rolling dispatch interval [from, until), 7/30/90 days or explicit calendar bounds, and a configured currency. Personal owner-funded supply is excluded. Each row is a Provider, customer-facing model alias and currency; route-pool candidates appear as distinct offers. Customer charges are confirmed retail charges, not external cash receipts. Provider settlement links record confirmed external payments, not automatic transfers. Null monetary values mean unavailable, never zero. Margin is customer charge minus Provider earning over matched attempts only, withheld when any potentially executed attempt is unresolved. Cost is separately reported over matched attempts and withheld if any matching cost entry is missing; cost coverage counts are explicit. Empty offers means no quote in the selected currency. No customer identity, request identity, body or credential is returned. Read-only; never changes routing or model. Identifiers are API references and must not become product labels. Cache-Control: no-store. Net customer revenue excludes consumed gifts and recorded customer refunds for this dispatch cohort; it is not cash receipts or posting-period income. Missing charge/source coverage leaves the full net revenue unavailable. Gift allowance is a sales allowance, not an operating expense. net_contribution_nanos subtracts matched Provider earnings from net customer revenue, never known upstream expense again. Legacy margin_nanos remains nominal charge minus Provider earnings and must not be labeled income or net profit. Personal funding is excluded independently of current vendor ownership. customer_refunds_nanos records associated balance-credit restorations for the dispatch cohort, not external cash refund transfers. When fully covered, nominal charge minus recorded refunds minus net consumed-gift allowance equals net customer revenue. Each known customer/Provider/cost ledger currency is represented independently, without conversion. known_upstream_cost_subtotal_nanos sums only actual recorded costs in the selected currency, independently of same-currency customer/Provider matching. It is a known partial subtotal, not proof of complete expense coverage; absent records remain null. upstream_cost_recorded_attempts counts these recorded cost entries. Legacy cost_nanos and cost_known_attempts retain their matched-attempt coverage semantics.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {"name":"pending_limit","in":"query","description":"Maximum request references per category per report row.","schema":{"type":"integer","minimum":1,"maximum":50,"default":50}},
///       {"name": "supplier", "in": "query", "description": "Provide supplier, model and pending_before together to page request references for one report row.", "schema": {"type": "string", "format": "uuid"}},
///       {"name": "model", "in": "query", "description": "Provide supplier, model and pending_before together to page request references for one report row.", "schema": {"type": "string"}},
///       {"name": "pending_before", "in": "query", "description": "Provide supplier, model and pending_before together to page request references for one report row.", "schema": {"type": "string", "format": "uuid"}},
///       {
///         "name": "currency",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         }
///       },
///       {
///         "name": "days",
///         "in": "query",
///         "schema": {
///           "type": "integer",
///           "enum": [
///             7,
///             30,
///             90
///           ],
///           "default": 30
///         }
///       },
///       {
///         "name": "from",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "date-time"
///         }
///       },
///       {
///         "name": "until",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "date-time"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Commercial positions",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "currency",
///                 "days",
///                 "from",
///                 "until",
///                 "data"
///               ],
///               "properties": {
///                 "currency": {
///                   "type": "string"
///                 },
///                 "days": {
///                   "type": "integer"
///                 },
///                 "from": {
///                   "type": "string",
///                   "format": "date-time"
///                 },
///                 "until": {
///                   "type": "string",
///                   "format": "date-time"
///                 },
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "properties": {
///                       "supplier_id": {
///                         "type": "string",
///                         "format": "uuid"
///                       },
///                       "supplier_name": {
///                         "type": "string"
///                       },
///                       "model_alias": {
///                         "type": "string"
///                       },
///                       "currency": {
///                         "type": "string"
///                       },
///                       "offers": {
///                         "type": "array",
///                         "items": {
///                           "type": "object",
///                           "properties": {
///                             "offer_id": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "route_alias": {
///                               "type": "string"
///                             },
///                             "revision": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "rate_kind": {
///                               "type": "string",
///                               "enum": [
///                                 "text",
///                                 "media"
///                               ]
///                             },
///                             "prompt_rate": {
///                               "type": [
///                                 "string",
///                                 "null"
///                               ]
///                             },
///                             "completion_rate": {
///                               "type": [
///                                 "string",
///                                 "null"
///                               ]
///                             },
///                             "state": {
///                               "type": "string",
///                               "enum": [
///                                 "paused",
///                                 "unqualified",
///                                 "qualified"
///                               ]
///                             },
///                             "media_rates": {
///                               "type": "array",
///                               "items": {
///                                 "type": "object"
///                               }
///                             }
///                           }
///                         }
///                       },
///                       "customer_cash_applied_nanos": {
///                         "type": ["string", "null"],
///                         "description": "Verified wallet cash attributed to cohort charges plus repayments minus cash balance restorations. Not posting-period receipts or proof of an external refund transfer. Gifts are excluded."
///                       },
///                       "customer_outstanding_credit_nanos": {
///                         "type": ["string", "null"],
///                         "description": "Remaining wallet credit attributed to cohort charges after repayment, gift applications and credit refunds. Not external invoice receivables."
///                       },
///                       "cash_source_uncovered_attempts": {
///                         "type": "string",
///                         "description": "Charged attempts lacking complete current wallet provenance. Full cash and outstanding credit are withheld for uncovered or unresolved traffic."
///                       },
///                       "customer_charge_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "earning_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "settled_earning_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "unsettled_earning_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "cost_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "margin_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "matched_request_examples": {
///                         "type": "array",
///                         "maxItems": 50,
///                         "items": {
///                           "type": "object",
///                           "properties": {
///                             "attempt": {"type":"string","format":"uuid"},
///                             "workspace_id": {"type":"string","format":"uuid"},
///                             "reference": {"type":["string","null"]}
///                           },
///                           "required": ["attempt","workspace_id","reference"]
///                         }
///                       },
///                       "pending_attempts": {
///                         "type": "array",
///                         "maxItems": 50,
///                         "description": "Up to 50 unresolved attempt references in descending attempt ID order with the available execution, usage and ledger evidence for this Provider, model and period.",
///                         "items": {
///                           "type": "object",
///                           "properties": {
///                             "attempt": {
///                               "type": "string"
///                             },
///                             "workspace_id": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "reference": {
///                               "type": ["string", "null"],
///                               "description": "Customer-visible request reference."
///                             },
///                             "execution": {
///                               "type": "string"
///                             },
///                             "usage_confidence": {
///                               "type": "string"
///                             },
///                             "charge_missing": {
///                               "type": "boolean"
///                             },
///                             "revenue_source_missing": {
///                               "type": "boolean",
///                               "description": "The recorded charge or its refund lacks verified revenue allocation."
///                             },
///                             "payable_missing": {
///                               "type": "boolean"
///                             }
///                           },
///                           "required": [
///                             "attempt",
///                             "execution",
///                             "usage_confidence",
///                             "charge_missing",
///                             "payable_missing"
///                           ]
///                         }
///                       },
///                       "unresolved_attempts": {
///                         "type": "string",
///                         "pattern": "^[0-9]+$"
///                       },
///                       "matched_attempts": {
///                         "type": "string",
///                         "pattern": "^[0-9]+$"
///                       },
///                       "cost_known_attempts": {
///                         "type": "string",
///                         "pattern": "^[0-9]+$"
///                       },
///                       "net_customer_revenue_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "consumed_gift_allowance_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "net_contribution_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "revenue_uncovered_attempts": {
///                         "type": "string"
///                       },
///                       "customer_refunds_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "known_upstream_cost_subtotal_nanos": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "upstream_cost_recorded_attempts": {
///                         "type": "string"
///                       }
///                     },
///                     "required": [
///                       "supplier_id",
///                       "supplier_name",
///                       "model_alias",
///                       "currency",
///                       "offers",
///                       "customer_charge_nanos",
///                       "earning_nanos",
///                       "settled_earning_nanos",
///                       "unsettled_earning_nanos",
///                       "cost_nanos",
///                       "margin_nanos",
///                       "unresolved_attempts",
///                       "matched_attempts",
///                       "cost_known_attempts",
///                       "net_customer_revenue_nanos",
///                       "consumed_gift_allowance_nanos",
///                       "net_contribution_nanos",
///                       "revenue_uncovered_attempts",
///                       "customer_refunds_nanos",
///                       "known_upstream_cost_subtotal_nanos",
///                       "upstream_cost_recorded_attempts"
///                     ]
///                   }
///                 },
///                 "cost_reconciliations": {
///                   "type": "array",
///                   "description": "Read-only historical cross-key supplier cost attribution items currently pending reconciliation within the selected currency and interval. Excludes unexecuted attempts with zero cost.",
///                   "items": {
///                     "type": "object",
///                     "properties": {
///                       "provider_id": { "type": "string", "format": "uuid" },
///                       "provider_name": { "type": "string" },
///                       "provider_slug": { "type": "string" },
///                       "canonical_model_id": { "type": "string" },
///                       "display_name": { "type": "string" },
///                       "actual_vendor_id": { "type": "string", "format": "uuid" },
///                       "actual_key_ordinal": { "type": ["integer", "null"] },
///                       "actual_credential_hint": { "type": ["string", "null"] },
///                       "actual_created_at": { "type": ["string", "null"] },
///                       "attributed_vendor_id": { "type": "string", "format": "uuid" },
///                       "attributed_key_ordinal": { "type": ["integer", "null"] },
///                       "attributed_credential_hint": { "type": ["string", "null"] },
///                       "attributed_created_at": { "type": ["string", "null"] },
///                       "status": { "type": "string" },
///                       "reason": { "type": "string" },
///                       "affected_requests": { "type": "integer" },
///                       "total_customer_charge_nanos": { "type": "string" },
///                       "customer_charge_currency": { "type": ["string", "null"] },
///                       "customer_charge_unchanged": { "type": "boolean" },
///                       "latest_detected_at": { "type": ["string", "null"] },
///                       "provider_completed_requests": { "type": "integer" }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid period or unknown currency"
///       },
///       "403": {
///         "description": "Platform administration required"
///       },
///       "401": {
///         "description": "Invalid credentials"
///       }
///     }
///   }
/// }
/// ```
pub async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PositionQuery>,
) -> Result<([(&'static str, &'static str); 1], Json<Value>), ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let pending = match (query.supplier, query.model.as_deref(), query.pending_before) {
        (None, None, None) => None,
        (Some(supplier), Some(model), Some(before)) if !model.is_empty() && model.len() <= 200 => {
            Some((supplier, model, before))
        }
        _ => return Err(ApiError::from_store(niu_storage::StoreError::InvalidPrice)),
    };
    let position = state
        .store
        .commercial_position_page(
            &query.currency,
            query.days,
            query.from.as_deref(),
            query.until.as_deref(),
            pending,
            query.pending_limit.unwrap_or(50),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(([("cache-control", "no-store")], Json(position)))
}
