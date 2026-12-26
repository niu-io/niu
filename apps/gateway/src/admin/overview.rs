//! Read-only Platform Admin Overview endpoint (`GET /api/v1/admin/overview`).
//! Aggregates real today's deduplicated requests, recent requests with evidence,
//! human decisions needed, and platform-automatic operations.

use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct OverviewQuery {
    pub timezone: Option<String>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/overview",
///   "method": "get",
///   "operation": {
///     "operationId": "getPlatformOverview",
///     "summary": "Read platform admin overview summary and deduplicated today's requests",
///     "description": "Platform administration only. Returns real today's requests deduplicated by logical operation_id, top recent requests with billing/provider evidence, pending reconciliation count, credentials needing procurement decisions, and platform-automatic jobs.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "timezone",
///         "in": "query",
///         "required": false,
///         "schema": { "type": "string" },
///         "description": "IANA timezone name for today's day boundary (defaults to UTC)."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Platform overview snapshot",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["timezone", "window_start", "window_end", "today_requests", "recent_requests", "pending_reconciliation_count", "missing_agreement_credentials", "awaiting_official_pricing_credentials", "active_onboarding_jobs"],
///                   "properties": {
///                     "timezone": { "type": "string" },
///                     "window_start": { "type": "string", "format": "date-time" },
///                     "window_end": { "type": "string", "format": "date-time" },
///                     "today_requests": { "type": "object", "additionalProperties": true },
///                     "recent_requests": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                     "pending_reconciliation_count": { "type": "integer", "minimum": 0 },
///                     "missing_agreement_credentials": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                     "awaiting_official_pricing_credentials": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                     "active_onboarding_jobs": { "type": "array", "items": { "type": "object", "additionalProperties": true } }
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
pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<OverviewQuery>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let tz = query.timezone.as_deref().unwrap_or("UTC");
    let snapshot = state
        .store
        .platform_admin_overview(tz)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": snapshot })))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct AdminRequestsQuery {
    pub workspace: Option<String>,
    pub customer: Option<String>,
    pub outcome: Option<String>,
    pub model: Option<String>,
    pub before: Option<String>,
    pub limit: Option<i64>,
}

/// Platform-admin all-workspace request ledger & filterable evidence list.
/// ```openapi
/// {
///   "path": "/api/v1/admin/requests",
///   "method": "get",
///   "operation": {
///     "operationId": "listAdminRequests",
///     "summary": "List deduplicated customer requests across all workspaces for platform administration",
///     "description": "Platform administration only. Returns deduplicated requests across all customer workspaces with filterable workspace slugs, token usage (including cached prompt tokens), customer billing, and provider payable summaries without exposing prompt/response content or internal UUIDs.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "workspace", "in": "query", "required": false, "schema": { "type": "string" } },
///       { "name": "customer", "in": "query", "required": false, "schema": { "type": "string" } },
///       { "name": "outcome", "in": "query", "required": false, "schema": { "type": "string", "enum": ["direct_completed", "auto_failover", "not_executed", "pending_verification"] } },
///       { "name": "model", "in": "query", "required": false, "schema": { "type": "string" } },
///       { "name": "before", "in": "query", "required": false, "schema": { "type": "string", "format": "date-time" } },
///       { "name": "limit", "in": "query", "required": false, "schema": { "type": "integer", "minimum": 1, "maximum": 100 } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Platform request list with summary and workspace filter list",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["summary", "workspaces", "data", "next_before"],
///               "properties": {
///                 "summary": { "type": "object", "additionalProperties": true },
///                 "workspaces": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                 "data": { "type": "array", "items": { "type": "object", "additionalProperties": true } },
///                 "next_before": { "type": ["string", "null"] }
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
pub async fn list_requests(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminRequestsQuery>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let page = state
        .store
        .platform_admin_requests(
            query.workspace.as_deref(),
            query.customer.as_deref(),
            query.outcome.as_deref(),
            query.model.as_deref(),
            query.before.as_deref(),
            query.limit.unwrap_or(50),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(page))
}

/// Platform-admin direct billing and routing evidence lookup by public run reference.
/// ```openapi
/// {
///   "path": "/api/v1/admin/requests/{reference}",
///   "method": "get",
///   "operation": {
///     "operationId": "getAdminRequestEvidence",
///     "summary": "Read routing, token, customer charge, and provider payable evidence for a request",
///     "description": "Platform administration only. Resolves a request by its public reference (e.g. run-1) and returns multi-attempt routing, token counts (including cached prompt tokens), customer charges, and provider payables without exposing message content or internal UUIDs.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "reference", "in": "path", "required": true, "schema": { "type": "string" } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Request routing and billing evidence",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": { "type": "object", "additionalProperties": true }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Request reference not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn request_evidence(
    State(state): State<AppState>,
    axum::extract::Path(reference): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let Some(evidence) = state
        .store
        .platform_admin_request_evidence(&reference)
        .await
        .map_err(ApiError::from_store)?
    else {
        return Err(ApiError::not_found());
    };
    Ok(Json(json!({ "data": evidence })))
}
