//! Deterministic procurement contract & agreement endpoints plus read-only
//! OpenRouter per-endpoint pricing inspection.
//!
//! Strictly platform-administrator only: customer callers NEVER see procurement
//! agreements, purchase costs, or upstream provider endpoints.

use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParseAgreementInput {
    pub expression: String,
    pub effective_from: String,
    #[serde(default)]
    pub effective_until: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListAgreementsQuery {
    #[serde(default)]
    pub vendor_id: Option<Uuid>,
    #[serde(default)]
    pub include_inactive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpsertAgreementInput {
    #[serde(default)]
    pub verify_model: bool,
    #[serde(default)]
    settlement_quote: Option<super::settlement_quote::SettlementQuote>,
    #[serde(default)]
    pub publish_at_cost_consent: bool,
    #[serde(default)]
    pub vendor_id: Option<Uuid>,
    #[serde(default)]
    pub vendor_revision: Option<i64>,
    #[serde(default)]
    pub account_scope_key: Option<String>,
    pub scope_kind: String,
    #[serde(default)]
    pub model_aliases: Vec<String>,
    pub basis_kind: String,
    pub currency: String,
    #[serde(default = "default_utc")]
    pub timezone: String,
    pub effective_from: String,
    #[serde(default)]
    pub effective_until: Option<String>,
    #[serde(default = "default_active")]
    pub status: String,
    #[serde(default = "default_resolved")]
    pub pricing_wait_status: String,
    #[serde(default)]
    pub expected_revision: Option<i64>,
    #[serde(default)]
    pub raw_expression: Option<String>,
    #[serde(default)]
    pub terms: Vec<niu_storage::StructuredProcurementTerm>,
    #[serde(default)]
    pub idempotency_key: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelAgreementInput {
    pub expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRouterEndpointsQuery {
    pub model: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettlementBreakdownsQuery {
    pub after: Option<Uuid>,
    #[serde(default)]
    pub only_pending: bool,
    #[serde(default = "default_breakdown_limit")]
    pub limit: i64,
}

fn deserialize_exact_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct ExactI64Visitor;
    impl serde::de::Visitor<'_> for ExactI64Visitor {
        type Value = i64;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a non-negative 64-bit integer or exact decimal integer string")
        }
        fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
            Ok(value)
        }
        fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
            i64::try_from(value).map_err(|_| E::custom("reconciled_amount_nanos exceeds i64::MAX"))
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(E::custom(
                    "reconciled_amount_nanos must be a non-negative decimal integer string",
                ));
            }
            value
                .parse::<i64>()
                .map_err(|_| E::custom("reconciled_amount_nanos exceeds i64::MAX"))
        }
    }
    deserializer.deserialize_any(ExactI64Visitor)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileAttemptInput {
    #[serde(deserialize_with = "deserialize_exact_i64")]
    pub reconciled_amount_nanos: i64,
    pub variance_reason: String,
}

fn default_breakdown_limit() -> i64 {
    50
}

fn default_utc() -> String {
    "UTC".to_owned()
}
fn default_active() -> String {
    "active".to_owned()
}
fn default_resolved() -> String {
    "resolved".to_owned()
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's exact Gregorian civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Strictly parse an RFC 3339 timestamp with explicit UTC offset (`Z` or `±HH:MM`)
/// into UTC microseconds since Unix epoch. Rejects invalid calendar dates (e.g.
/// `2026-02-30`, `2026-02-29`), invalid clock fields, or missing timezone offsets
/// without ever silently normalizing or rolling dates over.
fn parse_strict_rfc3339_micros(raw: &str) -> Result<i128, ApiError> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(ApiError::invalid_request(
            "Timestamps must be valid RFC 3339 values with explicit timezone offset (e.g. 2026-12-31T16:00:00Z)",
        ));
    }
    let parse_u32 = |slice: &str| -> Result<u32, ApiError> {
        if !slice.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ApiError::invalid_request(
                "Invalid numeric component in timestamp",
            ));
        }
        slice
            .parse::<u32>()
            .map_err(|_| ApiError::invalid_request("Invalid numeric component in timestamp"))
    };
    let year = i32::try_from(parse_u32(&s[0..4])?)
        .map_err(|_| ApiError::invalid_request("Invalid year in timestamp"))?;
    let month = parse_u32(&s[5..7])?;
    let day = parse_u32(&s[8..10])?;
    let hour = parse_u32(&s[11..13])?;
    let minute = parse_u32(&s[14..16])?;
    let second = parse_u32(&s[17..19])?;

    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return Err(ApiError::invalid_request(
            "Invalid calendar date in effective timestamp",
        ));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(ApiError::invalid_request(
            "Invalid time of day in effective timestamp",
        ));
    }

    let mut rest = &s[19..];
    let mut micros: i128 = 0;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let frac_len = after_dot.bytes().take_while(|b| b.is_ascii_digit()).count();
        if frac_len == 0 || frac_len > 9 {
            return Err(ApiError::invalid_request(
                "Invalid fractional seconds in effective timestamp",
            ));
        }
        let frac_str = &after_dot[..frac_len];
        let padded = if frac_len >= 6 {
            frac_str[..6].to_owned()
        } else {
            format!("{frac_str:0<6}")
        };
        micros = i128::from(parse_u32(&padded)?);
        rest = &after_dot[frac_len..];
    }

    let offset_secs: i64 = if rest == "Z" || rest == "z" {
        0
    } else {
        let rb = rest.as_bytes();
        if rb.len() != 6 || (rb[0] != b'+' && rb[0] != b'-') || rb[3] != b':' {
            return Err(ApiError::invalid_request(
                "Effective timestamps require an explicit UTC offset (Z or ±HH:MM)",
            ));
        }
        let off_h = i64::from(parse_u32(&rest[1..3])?);
        let off_m = i64::from(parse_u32(&rest[4..6])?);
        if off_h > 23 || off_m > 59 {
            return Err(ApiError::invalid_request(
                "Invalid UTC offset in effective timestamp",
            ));
        }
        let mag = off_h * 3600 + off_m * 60;
        if rb[0] == b'-' { -mag } else { mag }
    };

    let days = days_from_civil(year, month, day);
    let wall_secs =
        days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let utc_secs = wall_secs - offset_secs;
    Ok(i128::from(utc_secs) * 1_000_000 + micros)
}

fn validate_effective_window(from: &str, until: Option<&str>) -> Result<(), ApiError> {
    let from_us = parse_strict_rfc3339_micros(from)?;
    if let Some(u) = until {
        let until_us = parse_strict_rfc3339_micros(u)?;
        if until_us <= from_us {
            return Err(ApiError::invalid_request(
                "Effective end timestamp must be strictly later than effective start (half-open interval [from, until))",
            ));
        }
    }
    Ok(())
}

pub(super) fn resolve_actor(
    auth: &crate::state::AdminAuthorization,
) -> niu_storage::OperatorAuditActor {
    match auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    }
}

/// Deterministic preview/parse of a human procurement expression into structured
/// rational terms, computation tree, and explicit draft gaps (zero DB writes).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/agreements/parse",
///   "method": "post",
///   "operation": {
///     "operationId": "parseProviderProcurementAgreement",
///     "summary": "Parse and preview a procurement agreement expression without persisting",
///     "description": "Platform administration only. Deterministically parses human-entered procurement terms (multipliers, per-modality discounts, caps, monthly minimums, quarterly rebates, threshold surcharges, and cancellation intents) into exact rational terms, an evaluation order tree, and explicit draft gaps. Performs zero database writes.",
///     "security": [{ "bearerAuth": [] }],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expression", "effective_from"],
///             "properties": {
///               "expression": { "type": "string", "minLength": 1 },
///               "effective_from": { "type": "string", "format": "date-time" },
///               "effective_until": { "type": ["string", "null"], "format": "date-time" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Deterministic parse preview and any ambiguity gaps",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["intent", "parse_status", "parse_gaps", "terms", "computation_tree"],
///                   "properties": {
///                     "intent": { "type": "string" },
///                     "parse_status": { "type": "string", "enum": ["deterministic", "needs_clarification"] },
///                     "parse_gaps": { "type": "array", "items": { "type": "string" } },
///                     "terms": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                     "computation_tree": { "type": "object", "additionalProperties": true }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid parse input" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn parse_expression(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ParseAgreementInput>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let effective_from = input.effective_from.trim();
    let effective_until = input
        .effective_until
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    validate_effective_window(effective_from, effective_until)?;
    let parsed = niu_storage::parse_procurement_expression(
        &input.expression,
        effective_from,
        effective_until,
    );
    Ok(Json(json!({ "data": parsed })))
}

/// Full procurement agreement schedule readback for a Provider (optionally filtered
/// to a credential or its proven account scope), including active, scheduled/future,
/// monthly minimums, caps, quarterly rebates, and restoration boundaries.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{id}/agreements",
///   "method": "get",
///   "operation": {
///     "operationId": "listProviderProcurementAgreements",
///     "summary": "List procurement agreements for a Provider",
///     "description": "Platform administration only. Returns active, scheduled, draft, and optionally cancelled/historical procurement agreements scoped to the Provider, a specific credential, or its proven procurement account. Strictly excluded from customer surfaces.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "vendor_id", "in": "query", "required": false, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "include_inactive", "in": "query", "required": false, "schema": { "type": "boolean" } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Provider procurement agreements",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": ["id", "provider_id", "scope_kind", "basis_kind", "currency", "timezone", "effective_from", "status", "revision"],
///                     "properties": {
///                       "id": { "type": "string", "format": "uuid" },
///                       "provider_id": { "type": "string", "format": "uuid" },
///                       "vendor_id": { "type": ["string", "null"], "format": "uuid" },
///                       "vendor_revision": { "type": ["integer", "null"] },
///                       "account_scope_key": { "type": ["string", "null"] },
///                       "scope_kind": { "type": "string", "enum": ["account", "credential", "model"] },
///                       "model_aliases": { "type": "array", "items": { "type": "string" } },
///                       "basis_kind": { "type": "string", "enum": ["official_list", "channel_advertised", "custom_net"] },
///                       "currency": { "type": "string" },
///                       "timezone": { "type": "string" },
///                       "effective_from": { "type": "string", "format": "date-time" },
///                       "effective_until": { "type": ["string", "null"], "format": "date-time" },
///                       "status": { "type": "string", "enum": ["draft", "active", "scheduled", "expired", "cancelled", "superseded"] },
///                       "pricing_wait_status": { "type": "string" },
///                       "revision": { "type": "integer" },
///                       "raw_expression": { "type": ["string", "null"] },
///                       "parse_status": { "type": "string" },
///                       "parse_gaps": { "type": "array", "items": { "type": "string" } },
///                       "terms": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                       "computation_tree": { "type": "object", "additionalProperties": true }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn list(
    State(state): State<AppState>,
    Path(provider_id): Path<Uuid>,
    Query(query): Query<ListAgreementsQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let rows = state
        .store
        .list_procurement_agreements(provider_id, query.vendor_id, query.include_inactive)
        .await
        .map_err(ApiError::from_store)?;
    let discovered_candidates = state
        .store
        .list_provider_discovered_readiness(provider_id)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({
        "data": rows,
        "discovered_candidates": discovered_candidates,
    })))
}

/// Save or update an account- or credential-revision-scoped procurement agreement.
/// Never modifies customer selling prices; returns `409 Conflict` with the current
/// `active_agreement` snapshot whenever `expected_revision` is stale.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{id}/agreements",
///   "method": "post",
///   "operation": {
///     "operationId": "upsertProviderProcurementAgreement",
///     "summary": "Create or revise a Provider procurement agreement",
///     "description": "Platform administration only. Persists a versioned procurement agreement scoped to a Provider account or credential revision without altering customer selling prices. Ambiguous expressions are saved strictly as draft (`parse_status = needs_clarification`). Returns 409 Conflict with `active_agreement` when `expected_revision` is stale.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["scope_kind", "basis_kind", "currency", "effective_from"],
///             "properties": {
///               "vendor_id": { "type": ["string", "null"], "format": "uuid" },
///               "vendor_revision": { "type": ["integer", "null"] },
///               "account_scope_key": { "type": ["string", "null"] },
///               "scope_kind": { "type": "string", "enum": ["account", "credential", "model"] },
///               "model_aliases": { "type": "array", "items": { "type": "string" } },
///               "basis_kind": { "type": "string", "enum": ["official_list", "channel_advertised", "custom_net"] },
///               "currency": { "type": "string", "pattern": "^[A-Z]{3}$" },
///               "timezone": { "type": "string" },
///               "effective_from": { "type": "string", "format": "date-time" },
///               "effective_until": { "type": ["string", "null"], "format": "date-time" },
///               "status": { "type": "string", "enum": ["draft", "active", "scheduled"] },
///               "pricing_wait_status": { "type": "string" },
///               "expected_revision": { "type": ["integer", "null"] },
///               "publish_at_cost_consent": {"type":"boolean","default":false,"description":"With verify_model, publish a missing standard price at verified cost for this model only. Preserves existing prices and customer access."},
///               "settlement_quote": {"type":"object","additionalProperties":false,"required":["currency","rate","confirmed","bands"],"description":"Instead of terms, an explicitly confirmed single-model fixed settlement schedule. With verify_model and custom_net, multiply each source rate by target units per source unit and round up to a nano. The agreement currency must match the platform.","properties":{"purchase_request_fee_nanos":{"type":"string","pattern":"^[0-9]+$","description":"Source nanounits per completed provider attempt, converted independently from token rates."},"currency":{"type":"string","enum":["USD","CNY"]},"rate":{"type":"string","description":"Positive decimal, at most nine fractional digits."},"confirmed":{"const":true},"bands":{"type":"array","minItems":1,"maxItems":33,"items":{"type":"object","description":"ContextPriceTier in source nanos per million tokens. The first threshold is 0.","required":["minimum_input_tokens","prompt_rate","completion_rate"],"properties":{"minimum_input_tokens":{"type":"string"},"prompt_rate":{"type":"string"},"completion_rate":{"type":"string"},"cached_prompt_rate":{"type":["string","null"]},"cache_write_prompt_rate":{"type":["string","null"]},"reasoning_completion_rate":{"type":["string","null"]}}}}}},
///               "verify_model": {"type":"boolean","default":false,"description":"Authorize one model verification on this credential, capped at 0.002 in the agreement currency (USD or CNY)."},
///               "raw_expression": { "type": ["string", "null"] },
///               "terms": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///               "idempotency_key": { "type": ["string", "null"], "format": "uuid" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Procurement agreement saved",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "provider_id", "status", "revision"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "provider_id": { "type": "string", "format": "uuid" },
///                     "status": { "type": "string" },
///                     "revision": { "type": "integer" },
///                     "parse_status": { "type": "string" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid agreement scope, currency, or cancellation expression" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "409": { "description": "Revision conflict with latest active_agreement snapshot" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn upsert(
    State(state): State<AppState>,
    Path(provider_id): Path<Uuid>,
    headers: HeaderMap,
    Json(mut input): Json<UpsertAgreementInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);

    let currency = input.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ApiError::invalid_request(
            "Currency must be a 3-letter uppercase ISO code",
        ));
    }
    if !matches!(
        input.scope_kind.as_str(),
        "account" | "credential" | "model"
    ) {
        return Err(ApiError::invalid_request(
            "Scope kind must be account, credential, or model",
        ));
    }
    if !matches!(
        input.basis_kind.as_str(),
        "official_list" | "channel_advertised" | "custom_net"
    ) {
        return Err(ApiError::invalid_request(
            "Basis kind must be official_list, channel_advertised, or custom_net",
        ));
    }
    if !matches!(input.status.as_str(), "draft" | "active" | "scheduled") {
        return Err(ApiError::invalid_request(
            "Status must be draft, active, or scheduled",
        ));
    }
    let timezone = input.timezone.trim();
    if timezone.is_empty()
        || timezone.len() > 64
        || !timezone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
    {
        return Err(ApiError::invalid_request(
            "Provide a valid IANA timezone (for example UTC or Asia/Shanghai)",
        ));
    }
    let effective_from = input.effective_from.trim();
    let effective_until = input
        .effective_until
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    validate_effective_window(effective_from, effective_until)?;
    if input.scope_kind == "model" && input.model_aliases.is_empty() {
        return Err(ApiError::invalid_request(
            "Model-scoped procurement agreements require at least one model alias",
        ));
    }
    if input.publish_at_cost_consent && !input.verify_model {
        return Err(ApiError::invalid_request(
            "Publication at cost requires explicit single-model verification.",
        ));
    }
    if input.verify_model
        && (input.vendor_id.is_none()
            || input.vendor_revision.is_none()
            || input.scope_kind != "model"
            || input.model_aliases.len() != 1
            || !matches!(currency.as_str(), "USD" | "CNY"))
    {
        return Err(ApiError::invalid_request(
            "Verification requires one model and one credential revision priced in USD or CNY.",
        ));
    }
    if input.terms.iter().any(|t| {
        t.metadata.get("purchase_request_fee_nanos").is_some()
            || t.metadata.get("settlement_tiers").is_some()
            || t.metadata.get("settlement_quote").is_some()
    }) {
        return Err(ApiError::invalid_request(
            "Use settlement_quote for a fixed settlement schedule.",
        ));
    }
    if let Some(quote) = &input.settlement_quote {
        if !input.verify_model
            || input.basis_kind != "custom_net"
            || !input.terms.is_empty()
            || input.raw_expression.is_some()
            || effective_until.is_some()
            || input.status != "active"
            || state
                .store
                .platform_currency()
                .await
                .map_err(ApiError::from_store)?
                .as_deref()
                != Some(currency.as_str())
        {
            return Err(ApiError::invalid_request(
                "Use the platform currency and one active model agreement for settlement.",
            ));
        }
        input.terms = quote.terms(&currency, effective_from)?;
    }
    for term in &input.terms {
        validate_effective_window(
            term.effective_from.trim(),
            term.effective_until
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        )?;
    }

    let (terms, parse_status, parse_gaps, computation_tree) = if !input.terms.is_empty() {
        (
            input.terms.clone(),
            "deterministic".to_owned(),
            json!([]),
            json!({
                "order": [
                    "1_select_verified_base_rate",
                    "2_apply_exact_rational_dimension_or_global_multiplier",
                    "3_enforce_caps_and_fixed_fees",
                    "4_track_account_monthly_minimum_and_separate_rebates"
                ],
                "term_count": input.terms.len(),
                "arithmetic": "exact_rational_i128",
            }),
        )
    } else if let Some(expr) = input.raw_expression.as_deref() {
        let parsed =
            niu_storage::parse_procurement_expression(expr, effective_from, effective_until);
        if parsed.intent == "cancel_target" {
            return Err(ApiError::invalid_request(
                "Cancellation expressions only terminate an existing agreement via the cancel action and never create a new discount.",
            ));
        }
        (
            parsed.terms,
            parsed.parse_status,
            json!(parsed.parse_gaps),
            parsed.computation_tree,
        )
    } else {
        return Err(ApiError::invalid_request(
            "Provide structured terms or a procurement expression",
        ));
    };

    let effective_status = if parse_status == "deterministic" {
        input.status.as_str()
    } else {
        "draft"
    };

    let outcome = state
        .store
        .upsert_procurement_agreement(niu_storage::UpsertProcurementAgreementInput {
            provider_id,
            vendor_id: input.vendor_id,
            vendor_revision: input.vendor_revision,
            account_scope_key: input.account_scope_key.as_deref(),
            scope_kind: &input.scope_kind,
            model_aliases: &input.model_aliases,
            basis_kind: &input.basis_kind,
            currency: &currency,
            timezone,
            effective_from,
            effective_until,
            status: effective_status,
            pricing_wait_status: &input.pricing_wait_status,
            expected_revision: input.expected_revision,
            raw_expression: input.raw_expression.as_deref(),
            parse_status: &parse_status,
            parse_gaps: &parse_gaps,
            terms: &terms,
            computation_tree: &computation_tree,
            idempotency_key: input.idempotency_key.unwrap_or_else(Uuid::new_v4),
            actor,
        })
        .await
        .map_err(ApiError::from_store)?;

    match outcome {
        niu_storage::UpsertProcurementAgreementOutcome::Saved(record) => {
            // An idempotency replay must not re-use a previous settlement
            // schedule for different amounts or for another credential.
            if record.provider_id != provider_id
                || (input.verify_model
                    && (record.vendor_id != input.vendor_id
                        || record.vendor_revision != input.vendor_revision
                        || record.currency != currency
                        || record.model_aliases != input.model_aliases
                        || record.terms_json != json!(terms)))
            {
                return Err(ApiError::conflict_message(
                    "The saved agreement differs. Reload the model and review its costs.",
                ));
            }
            let resumed_verification_jobs = if input.verify_model
                && record.status == "active"
                && record.parse_status == "deterministic"
            {
                super::onboarding::trigger_reverify_for_agreement(
                    &state,
                    &record,
                    actor,
                    input.publish_at_cost_consent,
                )
                .await
            } else {
                vec![]
            };
            Ok((
                StatusCode::CREATED,
                Json(json!({
                    "data": record,
                    "resumed_verification_jobs": resumed_verification_jobs,
                })),
            ))
        }
        niu_storage::UpsertProcurementAgreementOutcome::Conflict(conflict) => Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": {
                    "code": "agreement_revision_conflict",
                    "message": conflict.message,
                },
                "active_agreement": conflict.active_agreement,
            })),
        )),
    }
}

/// Explicitly cancel an existing procurement agreement by revision without creating
/// any replacement discount.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{id}/agreements/{agreement_id}/cancel",
///   "method": "post",
///   "operation": {
///     "operationId": "cancelProviderProcurementAgreement",
///     "summary": "Cancel a Provider procurement agreement",
///     "description": "Platform administration only. Explicitly cancels an active, scheduled, or draft procurement agreement guarded by `expected_revision` without creating any replacement discount.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "agreement_id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expected_revision"],
///             "properties": {
///               "expected_revision": { "type": "integer", "minimum": 1 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Cancelled procurement agreement record",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "status", "revision"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "status": { "type": "string" },
///                     "revision": { "type": "integer" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid expected_revision" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Agreement not found" },
///       "409": { "description": "Revision conflict" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn cancel(
    State(state): State<AppState>,
    Path((provider_id, agreement_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<CancelAgreementInput>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive expected_revision is required",
        ));
    }
    let cancelled = state
        .store
        .cancel_procurement_agreement(provider_id, agreement_id, input.expected_revision)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": cancelled })))
}

/// Read-only inspection of OpenRouter per-endpoint pricing and conditional overrides.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/openrouter/endpoints",
///   "method": "get",
///   "operation": {
///     "operationId": "listOpenRouterModelEndpoints",
///     "summary": "Inspect OpenRouter per-endpoint pricing and conditional overrides",
///     "description": "Platform administration only. Read-only inspection of OpenRouter endpoint-level channel pricing, context tiers, and conditional overrides for a model.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "model", "in": "query", "required": true, "schema": { "type": "string", "minLength": 1 } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Per-endpoint OpenRouter pricing snapshot",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "properties": {
///                     "model": { "type": "string" },
///                     "endpoints": { "type": "array", "items": { "type": "object", "additionalProperties": true } }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Missing model query parameter" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "502": { "description": "Upstream catalog endpoint unavailable" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn openrouter_endpoints(
    State(state): State<AppState>,
    Query(query): Query<OpenRouterEndpointsQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let data = crate::providers::adapters::openrouter_endpoints(&state, &query.model).await?;
    Ok(Json(json!({ "data": data })))
}

/// Read itemized provider payable breakdowns (supported vs unsupported dimensions,
/// pinned procurement agreement/revision, reserved upper bound, and reconciliation status).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{id}/breakdowns",
///   "method": "get",
///   "operation": {
///     "operationId": "listProviderPayableBreakdowns",
///     "summary": "List itemized Provider payable breakdowns",
///     "description": "Platform administration only. Returns per-attempt procurement payable breakdowns including pinned agreement revision, supported vs. unsupported modality/pricing dimensions, exact decimal integer nanounit amounts, and reconciliation status. Uncertain payables remain pending reconciliation and are never silently coerced to zero.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "after", "in": "query", "required": false, "schema": {"type":"string","format":"uuid"} },
///       { "name": "only_pending", "in": "query", "required": false, "schema": { "type": "boolean" } },
///       { "name": "limit", "in": "query", "required": false, "schema": { "type": "integer", "minimum": 1, "maximum": 200 } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Itemized Provider payable breakdowns",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "next_after":{"type":["string","null"],"format":"uuid"},
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": ["attempt_id", "currency", "reconciliation_status"],
///                     "properties": {
///                       "attempt_id": { "type": "string", "format": "uuid" },
///                       "currency": { "type": "string" },
///                       "reconciliation_status": { "type": "string" },
///                       "computed_amount_nanos": { "type": ["string", "null"] },
///                       "reconciled_amount_nanos": { "type": ["string", "null"] },
///                       "reserved_upper_bound_nanos": { "type": ["string", "null"] },
///                       "supported_dimensions": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                       "unsupported_dimensions": { "type": "array", "items": { "type": "object", "additionalProperties": true } }
///                     },
///                     "additionalProperties": true
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn settlement_breakdowns(
    State(state): State<AppState>,
    Path(provider_id): Path<Uuid>,
    Query(query): Query<SettlementBreakdownsQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let limit = query.limit.clamp(1, 200);
    let mut rows = state
        .store
        .provider_breakdown_page(provider_id, query.only_pending, limit + 1, query.after)
        .await
        .map_err(ApiError::from_store)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let next = rows.last().filter(|_| more).map(|r| r.attempt_id);
    Ok(Json(json!({ "data": rows,"next_after":next })))
}

/// Audited reconciliation of a pending or uncertain provider payable breakdown
/// against actual supplier invoice/statement evidence.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/attempts/{attempt_id}/reconcile",
///   "method": "post",
///   "operation": {
///     "operationId": "reconcileProviderAttemptPayable",
///     "summary": "Reconcile a pending Provider payable breakdown against invoice evidence",
///     "description": "Platform administration only. Records an exact non-negative 64-bit integer nanounit payable (accepted as a decimal integer string or integer up to i64::MAX) and variance reason for a pending or uncertain attempt, updating unified payables and financial summaries with an audit trail.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "attempt_id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["reconciled_amount_nanos", "variance_reason"],
///             "properties": {
///               "reconciled_amount_nanos": {
///                 "description": "Exact non-negative nanounit payable as a decimal integer string (preferred to prevent floating-point loss) or integer up to i64::MAX.",
///                 "oneOf": [
///                   { "type": "string", "pattern": "^[0-9]{1,19}$" },
///                   { "type": "integer", "minimum": 0 }
///                 ]
///               },
///               "variance_reason": { "type": "string", "minLength": 1, "maxLength": 500 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Reconciled Provider payable breakdown",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["attempt_id", "reconciliation_status"],
///                   "properties": {
///                     "attempt_id": { "type": "string", "format": "uuid" },
///                     "reconciliation_status": { "type": "string" },
///                     "reconciled_amount_nanos": { "type": ["string", "null"] },
///                     "variance_reason": { "type": ["string", "null"] }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid nanounit amount or empty variance_reason" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Attempt breakdown not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn reconcile_attempt(
    State(state): State<AppState>,
    Path(attempt_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<ReconcileAttemptInput>,
) -> Result<Json<Value>, ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);
    if input.reconciled_amount_nanos < 0 || input.variance_reason.trim().is_empty() {
        return Err(ApiError::invalid_request(
            "Provide a non-negative reconciled_amount_nanos and non-empty variance_reason",
        ));
    }
    let updated = state
        .store
        .reconcile_provider_attempt_breakdown(
            attempt_id,
            input.reconciled_amount_nanos,
            &input.variance_reason,
            actor,
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": updated })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_input_accepts_exact_decimal_string_up_to_i64_max_and_rejects_overflow() {
        let max_payload = r#"{"reconciled_amount_nanos":"9223372036854775807","variance_reason":"Invoice total"}"#;
        let parsed: ReconcileAttemptInput =
            serde_json::from_str(max_payload).expect("i64::MAX string must parse cleanly");
        assert_eq!(parsed.reconciled_amount_nanos, i64::MAX);

        let integer_payload =
            r#"{"reconciled_amount_nanos":123456,"variance_reason":"Legacy integer"}"#;
        let parsed_int: ReconcileAttemptInput =
            serde_json::from_str(integer_payload).expect("integer input must parse cleanly");
        assert_eq!(parsed_int.reconciled_amount_nanos, 123_456);

        let overflow_payload =
            r#"{"reconciled_amount_nanos":"9223372036854775808","variance_reason":"Overflow"}"#;
        assert!(serde_json::from_str::<ReconcileAttemptInput>(overflow_payload).is_err());

        let negative_payload = r#"{"reconciled_amount_nanos":"-1","variance_reason":"Negative"}"#;
        assert!(serde_json::from_str::<ReconcileAttemptInput>(negative_payload).is_err());

        let float_payload = r#"{"reconciled_amount_nanos":12.34,"variance_reason":"Float"}"#;
        assert!(serde_json::from_str::<ReconcileAttemptInput>(float_payload).is_err());
    }

    #[test]
    fn strict_rfc3339_rejects_impossible_dates_and_verifies_offset_and_half_open_bounds() {
        let shanghai = parse_strict_rfc3339_micros("2027-01-01T00:00:00+08:00").unwrap();
        let utc = parse_strict_rfc3339_micros("2026-12-31T16:00:00Z").unwrap();
        assert_eq!(shanghai, utc);

        // Leap year 2028 Feb 29 allowed; non-leap 2026 Feb 29 and Feb 30 rejected without rollover.
        assert!(parse_strict_rfc3339_micros("2028-02-29T00:00:00Z").is_ok());
        assert!(parse_strict_rfc3339_micros("2026-02-29T00:00:00Z").is_err());
        assert!(parse_strict_rfc3339_micros("2026-02-30T00:00:00Z").is_err());
        assert!(parse_strict_rfc3339_micros("2026-04-31T00:00:00Z").is_err());
        assert!(parse_strict_rfc3339_micros("2026-12-15T00:00:00").is_err());

        // Half-open [from, until) requires strictly increasing until > from.
        assert!(
            validate_effective_window("2026-12-31T16:00:00Z", Some("2026-12-31T16:00:00Z"))
                .is_err()
        );
        assert!(
            validate_effective_window("2026-12-31T16:00:00Z", Some("2027-03-31T16:00:00Z")).is_ok()
        );
    }
}
