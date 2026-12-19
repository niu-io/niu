//! Customer retail workspace limits, separate from procurement administration.
use super::{
    AdminPermission, ApiError, AppState, HeaderMap, Json, Query, State, TenantScope, Uuid, Value,
    authorize_project, json,
};
use crate::web::workspace_path::WorkspacePath as Path;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitInput {
    #[serde(default)]
    limit_nanos: Option<String>,
    #[serde(default)]
    monthly_limit_nanos: Option<String>,
    #[serde(default)]
    monthly_timezone: Option<String>,
    expected_revision: String,
}

fn build_limit_update(input: &LimitInput) -> Result<niu_storage::WorkspaceLimitUpdate, ApiError> {
    let limit_nanos = input.limit_nanos.as_deref().map(decimal).transpose()?;
    let monthly_limit_nanos = input
        .monthly_limit_nanos
        .as_deref()
        .map(decimal)
        .transpose()?;
    if limit_nanos.is_none() && monthly_limit_nanos.is_none() {
        return Err(ApiError::invalid_request(
            "Provide limit_nanos or monthly_limit_nanos as a nonnegative decimal string",
        ));
    }
    let monthly_timezone = input
        .monthly_timezone
        .as_deref()
        .map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.len() > 64 {
                return Err(ApiError::invalid_request("Invalid monthly_timezone"));
            }
            Ok(trimmed.to_owned())
        })
        .transpose()?;
    Ok(niu_storage::WorkspaceLimitUpdate {
        limit_nanos,
        monthly_limit_nanos,
        monthly_timezone,
        expected_revision: decimal(&input.expected_revision)?,
    })
}

fn member_limit_actor(
    authorization: crate::state::AdminAuthorization,
) -> niu_storage::WorkspaceLimitActor {
    match super::audit_actor(authorization) {
        niu_storage::OperatorAuditActor::Installation => {
            niu_storage::WorkspaceLimitActor::Installation
        }
        niu_storage::OperatorAuditActor::Operator(id) => {
            niu_storage::WorkspaceLimitActor::Member(id)
        }
    }
}

fn platform_admin_limit_actor(
    authorization: crate::state::AdminAuthorization,
) -> niu_storage::WorkspaceLimitActor {
    match super::audit_actor(authorization) {
        niu_storage::OperatorAuditActor::Installation => {
            niu_storage::WorkspaceLimitActor::Installation
        }
        niu_storage::OperatorAuditActor::Operator(id) => {
            niu_storage::WorkspaceLimitActor::PlatformAdmin(id)
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsQuery {
    #[serde(default)]
    timezone: Option<String>,
}

fn map_spending_limit_store_error(err: niu_storage::StoreError) -> ApiError {
    match err {
        niu_storage::StoreError::BudgetExceeded => ApiError::spending_limit_below_committed(),
        other => ApiError::from_store(other),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryQuery {
    before_revision: Option<i64>,
    limit: Option<i64>,
}

fn decimal(value: &str) -> Result<i64, ApiError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::invalid_request(
            "Amounts and revisions must be nonnegative decimal integer strings",
        ));
    }
    value
        .parse()
        .map_err(|_| ApiError::invalid_request("Amount or revision exceeds the supported range"))
}

fn scope(organization_id: Uuid, project_id: Uuid, currency: &str) -> Result<TenantScope, ApiError> {
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ApiError::invalid_request(
            "A three-letter uppercase account currency is required",
        ));
    }
    Ok(TenantScope {
        organization_id,
        project_id,
    })
}

/// Discover usable currencies without granting company-balance access.
/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/spending-limit",
///   "method": "get",
///   "operation": {
///     "operationId": "listWorkspaceSpendingLimits",
///     "summary": "List workspace spending currencies",
///     "description": "Workspace readers may discover company account currencies and this workspace commitment without company-balance access. Absent limits and revisions are null. No state is changed.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "in": "query",
///         "name": "timezone",
///         "required": false,
///         "schema": {
///           "type": "string"
///         },
///         "description": "Optional IANA timezone for previewing monthly reset boundaries when no monthly limit is saved yet."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current scoped state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/WorkspaceSpendingSummary"
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Insufficient role permissions"
///       },
///       "404": {
///         "description": "Workspace unavailable in the authorized scope"
///       },
///       "400": {
///         "description": "Invalid currency, decimal value or history query"
///       }
///     }
///   },
///   "schemas": {
///     "WorkspaceSpendingSummary": {
///       "type": "object",
///       "required": [
///         "currency",
///         "limit_nanos",
///         "monthly_limit_nanos",
///         "monthly_timezone",
///         "monthly_period_start",
///         "monthly_resets_at",
///         "revision",
///         "committed_nanos",
///         "monthly_committed_nanos"
///       ],
///       "properties": {
///         "currency": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         },
///         "limit_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Cumulative spending cap as an exact nonnegative decimal integer, or null."
///         },
///         "monthly_limit_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Calendar-month spending cap as an exact nonnegative decimal integer, or null."
///         },
///         "monthly_timezone": {
///           "type": "string",
///           "description": "IANA timezone used for monthly reset boundaries (defaults to UTC)."
///         },
///         "monthly_period_start": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "monthly_resets_at": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Exact nonnegative decimal integer, within signed 64-bit range."
///         },
///         "committed_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Cumulative committed usage as an exact nonnegative decimal integer."
///         },
///         "monthly_committed_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Current calendar month committed usage as an exact nonnegative decimal integer."
///         }
///       }
///     },
///     "WorkspaceSpendingInput": {
///       "type": "object",
///       "required": [
///         "expected_revision"
///       ],
///       "properties": {
///         "limit_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Optional cumulative cap as an exact nonnegative decimal integer."
///         },
///         "monthly_limit_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Optional monthly cap as an exact nonnegative decimal integer."
///         },
///         "monthly_timezone": {
///           "type": "string",
///           "description": "Optional IANA timezone for monthly reset boundaries."
///         },
///         "expected_revision": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Exact nonnegative decimal integer, within signed 64-bit range."
///         }
///       },
///       "additionalProperties": false
///     },
///     "WorkspaceSpendingHistory": {
///       "type": "object",
///       "required": [
///         "currency",
///         "revision",
///         "limit_nanos",
///         "monthly_limit_nanos",
///         "monthly_timezone",
///         "recorded_at",
///         "source",
///         "actor_kind",
///         "actor_name"
///       ],
///       "properties": {
///         "currency": {
///           "type": "string"
///         },
///         "revision": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Exact nonnegative decimal integer, within signed 64-bit range."
///         },
///         "limit_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Cumulative cap at this revision, or null."
///         },
///         "monthly_limit_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Monthly cap at this revision, or null."
///         },
///         "monthly_timezone": {
///           "type": "string"
///         },
///         "recorded_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "source": {
///           "type": "string"
///         },
///         "actor_kind": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "actor_name": {
///           "type": [
///             "string",
///             "null"
///           ]
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn list(
    State(state): State<AppState>,
    Path((organization, workspace)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    query: Result<Query<LimitsQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Read,
        organization,
        workspace,
    )
    .await?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid_request("Invalid spending-limit query"))?;
    let scope = TenantScope {
        organization_id: organization,
        project_id: workspace,
    };
    Ok(Json(json!({
        "data": state
            .store
            .customer_workspace_spending_limits_in_timezone(scope, query.timezone.as_deref())
            .await
            .map_err(ApiError::from_store)?
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/spending-limit/{currency}",
///   "method": "get",
///   "operation": {
///     "operationId": "getWorkspaceSpendingLimit",
///     "summary": "Read a workspace spending limit",
///     "description": "Workspace read permission required. Returns data: null when no explicit limit exists. Does not expose company funds or other workspace usage.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "in": "path",
///         "name": "currency",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current scoped state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "oneOf": [
///                     {
///                       "$ref": "#/components/schemas/WorkspaceSpendingSummary"
///                     },
///                     {
///                       "type": "null"
///                     }
///                   ]
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Insufficient role permissions"
///       },
///       "404": {
///         "description": "Workspace unavailable in the authorized scope"
///       },
///       "400": {
///         "description": "Invalid currency, decimal value or history query"
///       }
///     }
///   }
/// }
/// ```
pub async fn read(
    State(state): State<AppState>,
    Path((organization, workspace, currency)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Read,
        organization,
        workspace,
    )
    .await?;
    let scope = scope(organization, workspace, &currency)?;
    Ok(Json(
        json!({"data":state.store.customer_workspace_spending_limit(scope,&currency).await.map_err(ApiError::from_store)?}),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/spending-limit/{currency}",
///   "method": "put",
///   "operation": {
///     "operationId": "setWorkspaceSpendingLimit",
///     "summary": "Set a workspace spending limit",
///     "description": "Scoped owner or installation administrator required. Both input fields are nonnegative decimal strings, not null. expected_revision 0 creates the first limit; later writes require the saved revision. Zero denies new paid liability; there is no null reset on this endpoint. A limit below existing commitment is rejected. Writes append actor history and never change company funds.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "in": "path",
///         "name": "currency",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current scoped state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "revision"
///                   ],
///                   "properties": {
///                     "revision": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$",
///                       "description": "Exact nonnegative decimal integer, within signed 64-bit range."
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Insufficient role permissions"
///       },
///       "404": {
///         "description": "Workspace unavailable in the authorized scope"
///       },
///       "400": {
///         "description": "Invalid currency, decimal value or history query"
///       },
///       "409": {
///         "description": "Limit is below existing workspace commitment, revision conflict, or unavailable currency account"
///       },
///       "422": {
///         "description": "JSON input shape is invalid"
///       }
///     },
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/WorkspaceSpendingInput"
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn write(
    State(state): State<AppState>,
    Path((organization, workspace, currency)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
    Json(input): Json<LimitInput>,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize_project(
        &state,
        &headers,
        AdminPermission::Write,
        organization,
        workspace,
    )
    .await?;
    if matches!(authorization, crate::state::AdminAuthorization::Operator(ref operator) if operator.role != niu_storage::OperatorRole::Owner)
    {
        return Err(ApiError::forbidden());
    }
    let scope = scope(organization, workspace, &currency)?;
    let update = build_limit_update(&input)?;
    let revision = state
        .store
        .set_customer_workspace_spending_limit_v2(
            scope,
            &currency,
            update,
            member_limit_actor(authorization),
        )
        .await
        .map_err(map_spending_limit_store_error)?;
    Ok(Json(json!({"data":{"revision":revision.to_string()}})))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/spending-limit/{currency}/history",
///   "method": "get",
///   "operation": {
///     "operationId": "listWorkspaceSpendingLimitHistory",
///     "summary": "List workspace spending revisions",
///     "description": "Workspace read permission required. Descending immutable history. before_revision is exclusive. next_before_revision is a decimal string or null; an exactly full final page can yield an empty following page. Baseline timestamps and actor data may be null.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "in": "path",
///         "name": "currency",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         }
///       },
///       {
///         "in": "query",
///         "name": "before_revision",
///         "schema": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 1
///         }
///       },
///       {
///         "in": "query",
///         "name": "limit",
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 100,
///           "default": 50
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current scoped state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_before_revision"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/WorkspaceSpendingHistory"
///                   }
///                 },
///                 "next_before_revision": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "pattern": "^[0-9]+$",
///                   "description": "Exact nonnegative decimal integer, within signed 64-bit range."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Insufficient role permissions"
///       },
///       "404": {
///         "description": "Workspace unavailable in the authorized scope"
///       },
///       "400": {
///         "description": "Invalid currency, decimal value or history query"
///       }
///     }
///   }
/// }
/// ```
pub async fn history(
    State(state): State<AppState>,
    Path((organization, workspace, currency)): Path<(Uuid, Uuid, String)>,
    headers: HeaderMap,
    query: Result<Query<HistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Read,
        organization,
        workspace,
    )
    .await?;
    let scope = scope(organization, workspace, &currency)?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid_request("Invalid spending-limit history query"))?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || query.before_revision.is_some_and(|r| r <= 0) {
        return Err(ApiError::invalid_request(
            "Invalid spending-limit history cursor or page size",
        ));
    }
    let rows = state
        .store
        .customer_workspace_spending_limit_history(scope, &currency, query.before_revision, limit)
        .await
        .map_err(ApiError::from_store)?;
    // The last returned revision is a stable exclusive cursor; an empty next
    // page is valid when this page is exactly full.
    let next = if rows.len() == limit as usize {
        rows.last().and_then(|row| row.get("revision")).cloned()
    } else {
        None
    };
    Ok(Json(json!({"data":rows,"next_before_revision":next})))
}

/// Platform-admin read of a customer workspace's spending limits without
/// impersonating workspace membership.
/// ```openapi
/// {
///   "path": "/api/v1/admin/workspaces/{workspace}/limits",
///   "method": "get",
///   "operation": {
///     "operationId": "adminListWorkspaceSpendingLimits",
///     "summary": "List workspace spending limits as platform administrator",
///     "description": "Platform administration only. Returns spending limit summaries per customer account currency for the specified workspace without requiring customer workspace membership.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       },
///       {
///         "in": "query",
///         "name": "timezone",
///         "required": false,
///         "schema": { "type": "string" },
///         "description": "Optional IANA timezone for previewing monthly reset boundaries when no monthly limit is saved yet."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Workspace spending summaries",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": { "$ref": "#/components/schemas/WorkspaceSpendingSummary" }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Workspace not found" }
///     }
///   }
/// }
/// ```
pub async fn admin_list(
    State(state): State<AppState>,
    axum::extract::Path(workspace): axum::extract::Path<Uuid>,
    headers: HeaderMap,
    query: Result<Query<LimitsQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid_request("Invalid spending-limit query"))?;
    let organization_id = state
        .store
        .workspace_organization_id(None, workspace)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let scope = TenantScope {
        organization_id,
        project_id: workspace,
    };
    let data = state
        .store
        .customer_workspace_spending_limits_in_timezone(scope, query.timezone.as_deref())
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": data })))
}

/// Platform-admin write of a customer workspace's spending limit without
/// impersonating workspace membership. Audits the real platform admin actor.
/// ```openapi
/// {
///   "path": "/api/v1/admin/workspaces/{workspace}/limits/{currency}",
///   "method": "put",
///   "operation": {
///     "operationId": "adminSetWorkspaceSpendingLimit",
///     "summary": "Set a workspace spending limit as platform administrator",
///     "description": "Platform administration only. Updates the spending limit for a customer workspace in the specified currency guarded by expected_revision, recording the real platform administrator in audit history without requiring workspace membership.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "workspace",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       },
///       {
///         "in": "path",
///         "name": "currency",
///         "required": true,
///         "schema": { "type": "string", "pattern": "^[A-Z]{3}$" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": { "$ref": "#/components/schemas/WorkspaceSpendingInput" }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Updated spending limit revision",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["revision"],
///                   "properties": {
///                     "revision": { "type": "string", "pattern": "^[0-9]+$" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid currency or decimal value" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Workspace not found" },
///       "409": { "description": "Limit is below existing workspace commitment, revision conflict, or unavailable currency account" }
///     }
///   }
/// }
/// ```
pub async fn admin_write(
    State(state): State<AppState>,
    axum::extract::Path((workspace, currency)): axum::extract::Path<(Uuid, String)>,
    headers: HeaderMap,
    Json(input): Json<LimitInput>,
) -> Result<Json<Value>, ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let organization_id = state
        .store
        .workspace_organization_id(None, workspace)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let scope = scope(organization_id, workspace, &currency)?;
    let update = build_limit_update(&input)?;
    let revision = state
        .store
        .set_customer_workspace_spending_limit_v2(
            scope,
            &currency,
            update,
            platform_admin_limit_actor(authorization),
        )
        .await
        .map_err(map_spending_limit_store_error)?;
    Ok(Json(
        json!({ "data": { "revision": revision.to_string() } }),
    ))
}
