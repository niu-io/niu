//! Workspace-ID compatibility aliases; legacy organization/workspace routes remain supported.
use super::{
    AdminPermission, ApiError, AppState, HeaderMap, Json, Name, Path, State, StatusCode, Uuid,
    Value,
};
use crate::state::AdminAuthorization;

/// Authenticate before resolving a workspace and restrict the lookup to member scope.
pub(crate) async fn authorize_workspace(
    state: &AppState,
    headers: &HeaderMap,
    workspace: Uuid,
    permission: AdminPermission,
) -> Result<(AdminAuthorization, niu_storage::TenantScope), ApiError> {
    let authorization = super::authorize(state, headers, permission).await?;
    let organization = match authorization {
        AdminAuthorization::Installation => None,
        AdminAuthorization::Operator(member) => {
            if member.scope.project_id.is_some_and(|id| id != workspace) {
                return Err(ApiError::not_found());
            }
            if permission == AdminPermission::ManageOperators && member.scope.project_id.is_some() {
                return Err(ApiError::forbidden());
            }
            Some(member.scope.organization_id)
        }
    };
    let organization_id = state
        .store
        .workspace_organization_id(organization, workspace)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok((
        authorization,
        niu_storage::TenantScope {
            organization_id,
            project_id: workspace,
        },
    ))
}

async fn organization_for_workspace(
    state: &AppState,
    headers: &HeaderMap,
    workspace: Uuid,
    permission: AdminPermission,
) -> Result<Uuid, ApiError> {
    let (_, scope) = authorize_workspace(state, headers, workspace, permission).await?;
    Ok(scope.organization_id)
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}",
///   "method": "patch",
///   "operation": {
///     "operationId": "renameWorkspaceById",
///     "summary": "Rename a workspace by identity",
///     "description": "Compatibility alias for the existing organization/workspace endpoint, which remains supported. Authorization is checked before resolving the stored workspace organization; member scope filters the lookup and foreign or missing workspaces return 404. The existing handler rechecks authorization before mutation. Requires scoped workspace write access. Trims the saved name; no optimistic revision is accepted. Response matches the legacy rename endpoint. Unknown body properties retain legacy parser behavior.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "400": {
///         "description": "Invalid identifier or name."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "403": {
///         "description": "Required management permission is missing."
///       },
///       "404": {
///         "description": "Workspace missing or outside authorized scope."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       },
///       "200": {
///         "description": "Saved workspace identity and trimmed name.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "name"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "name": {
///                   "type": "string"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "422": {
///         "description": "Invalid JSON body shape."
///       },
///       "415": {
///         "description": "JSON content type required."
///       }
///     },
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": [
///               "name"
///             ],
///             "properties": {
///               "name": {
///                 "type": "string",
///                 "description": "Must contain non-whitespace text and be at most 200 UTF-8 bytes before trimming."
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn rename(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(workspace): Path<Uuid>,
    input: Json<Name>,
) -> Result<Json<Value>, ApiError> {
    let organization =
        organization_for_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    super::rename_workspace(
        State(state),
        headers,
        Path((organization, workspace)),
        input,
    )
    .await
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}",
///   "method": "delete",
///   "operation": {
///     "operationId": "deleteWorkspaceById",
///     "summary": "Delete an empty workspace by identity",
///     "description": "Compatibility alias for the existing organization/workspace endpoint, which remains supported. Authorization is checked before resolving the stored workspace organization; member scope filters the lookup and foreign or missing workspaces return 404. The existing handler rechecks authorization before mutation. Requires installation authority or company-level owner/member-management permission. Workspace-scoped owners are refused with 403 before lookup for their own scope; another workspace remains concealed with 404. Dependent business records prevent deletion with 409; no business history cascade is requested. Response is the same empty 204 as the legacy endpoint.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "400": {
///         "description": "Invalid identifier."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "403": {
///         "description": "Required management permission is missing."
///       },
///       "404": {
///         "description": "Workspace missing or outside authorized scope."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       },
///       "204": {
///         "description": "Workspace deleted; empty response body."
///       },
///       "409": {
///         "description": "Workspace retains dependent business records."
///       }
///     }
///   }
/// }
/// ```
pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(workspace): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let organization = organization_for_workspace(
        &state,
        &headers,
        workspace,
        AdminPermission::ManageOperators,
    )
    .await?;
    super::delete_workspace(State(state), headers, Path((organization, workspace))).await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InitialSpendingLimitInput {
    pub currency: String,
    pub limit_nanos: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnifiedKeyCreateInput {
    pub name: String,
    #[serde(default = "super::all_model_aliases")]
    pub allowed_models: Vec<String>,
    #[serde(deserialize_with = "super::required_key_lifetime")]
    pub ttl_seconds: Option<i64>,
    #[serde(default)]
    pub spending_limit: Option<InitialSpendingLimitInput>,
    #[serde(default)]
    pub requests_per_minute: Option<i64>,
    #[serde(default)]
    pub tokens_per_minute: Option<i64>,
    #[serde(default)]
    pub max_concurrent_requests: Option<i64>,
    #[serde(default)]
    pub allowed_cidrs: Option<Vec<String>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSpendingLimitInput {
    pub currency: String,
    pub limit_nanos: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRateLimitInput {
    pub requests_per_minute: Option<i64>,
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateTokenRateLimitInput {
    pub tokens_per_minute: Option<i64>,
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateConcurrencyLimitInput {
    pub max_concurrent_requests: Option<i64>,
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateIpPolicyInput {
    pub allowed_cidrs: Option<Vec<String>>,
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnifiedKeyUpdateInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub allowed_models: Option<Vec<String>>,
    #[serde(default)]
    pub expected_revision: Option<i64>,
    #[serde(default)]
    pub spending_limit: Option<UpdateSpendingLimitInput>,
    #[serde(default)]
    pub request_rate_limit: Option<UpdateRateLimitInput>,
    #[serde(default)]
    pub token_rate_limit: Option<UpdateTokenRateLimitInput>,
    #[serde(default)]
    pub concurrency_limit: Option<UpdateConcurrencyLimitInput>,
    #[serde(default)]
    pub ip_policy: Option<UpdateIpPolicyInput>,
}

fn parse_nonnegative_decimal(value: &str) -> Result<i64, ApiError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::invalid_request(
            "Use nonnegative decimal integer strings",
        ));
    }
    value
        .parse()
        .map_err(|_| ApiError::invalid_request("Amount or revision exceeds the supported range"))
}

fn validate_currency(value: &str) -> Result<(), ApiError> {
    if value.len() != 3 || !value.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ApiError::invalid_request(
            "A three-letter uppercase account currency is required",
        ));
    }
    Ok(())
}

fn require_owner_for_policy(auth: AdminAuthorization) -> Result<(), ApiError> {
    if matches!(
        auth,
        AdminAuthorization::Operator(ref operator)
            if operator.role != niu_storage::OperatorRole::Owner
    ) {
        return Err(ApiError::forbidden());
    }
    Ok(())
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys",
///   "method": "get",
///   "operation": {
///     "operationId": "listWorkspaceKeys",
///     "summary": "List workspace API keys with aggregated limits and policies",
///     "description": "Returns workspace API keys along with their current spending limits, request/token rate limits, concurrency limits, IP allowlist policy, and 60-second usage window in a single response. Requires an installation credential or member session with workspace read access. Workspace inference API keys do not authorize key management. Without limit or after, returns the complete compatibility directory without next_cursor. Supplying either selects a bounded page (default 50, maximum 100). Follow next_cursor until null.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {"name":"status","in":"query","description":"Filter by active or inactive (revoked or expired) before pagination. Supplying status enables pagination.","schema":{"type":"string","enum":["active","inactive"]}},
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "after",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "limit",
///         "in": "query",
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 100
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Workspace keys with aggregated limits and policies",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/WorkspaceKeyDetailPage"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       }
///     }
///   },
///   "schemas": {
///     "WorkspaceKeySpendingAccount": {
///       "type": "object",
///       "required": [
///         "currency",
///         "limit_nanos",
///         "committed_nanos",
///         "remaining_nanos",
///         "revision"
///       ],
///       "properties": {
///         "currency": {
///           "type": "string"
///         },
///         "limit_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Customer allowance in currency nanounits; null means unlimited."
///         },
///         "committed_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$",
///           "description": "Customer committed amount in currency nanounits."
///         },
///         "remaining_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Remaining customer allowance in currency nanounits; null when unlimited."
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Decimal policy revision; null means no saved policy."
///         }
///       }
///     },
///     "WorkspaceKeyRequestRate": {
///       "type": "object",
///       "required": [
///         "requests_per_minute",
///         "revision"
///       ],
///       "properties": {
///         "requests_per_minute": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 0
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Decimal policy revision; null means no saved policy."
///         }
///       }
///     },
///     "WorkspaceKeyConcurrency": {
///       "type": "object",
///       "required": [
///         "max_concurrent_requests",
///         "active_requests",
///         "revision"
///       ],
///       "properties": {
///         "max_concurrent_requests": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 0
///         },
///         "active_requests": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Decimal policy revision; null means no saved policy."
///         }
///       }
///     },
///     "WorkspaceKeyTokenRate": {
///       "type": "object",
///       "required": [
///         "tokens_per_minute",
///         "revision"
///       ],
///       "properties": {
///         "tokens_per_minute": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 0
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Decimal policy revision; null means no saved policy."
///         },
///         "snapshot_at": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "known_tokens": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "reserved_tokens": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "unbounded_requests": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "committed_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         }
///       }
///     },
///     "WorkspaceKeyUsageWindow": {
///       "type": "object",
///       "required": [
///         "window_seconds",
///         "window_end",
///         "requests",
///         "known_usage_requests",
///         "unknown_usage_requests",
///         "known_prompt_tokens",
///         "known_completion_tokens"
///       ],
///       "properties": {
///         "window_seconds": {
///           "type": "integer",
///           "const": 60
///         },
///         "window_end": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "requests": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "known_usage_requests": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "unknown_usage_requests": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "known_prompt_tokens": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "known_completion_tokens": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         }
///       }
///     },
///     "WorkspaceKeyIpPolicy": {
///       "type": "object",
///       "required": [
///         "allowed_cidrs",
///         "revision"
///       ],
///       "properties": {
///         "allowed_cidrs": {
///           "type": [
///             "array",
///             "null"
///           ],
///           "items": {
///             "type": "string"
///           },
///           "description": "Null permits any source; an empty array denies every source."
///         },
///         "revision": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Decimal policy revision; null means no saved policy."
///         }
///       }
///     },
///     "WorkspaceKey": {
///       "type": "object",
///       "required": [
///         "id",
///         "revision",
///         "name",
///         "allowed_models",
///         "invocation_allowed",
///         "invocation_protocols",
///         "expires_at_ms",
///         "last_used_at_ms",
///         "revoked",
///         "expired",
///         "slug"
///       ],
///       "properties": {
///         "id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "revision": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 1
///         },
///         "name": {
///           "type": "string"
///         },
///         "allowed_models": {
///           "type": "array",
///           "items": {
///             "type": "string"
///           }
///         },
///         "invocation_allowed": {
///           "type": "boolean",
///           "description": "Whether this key may invoke models; false identifies a management-only key. Model grants do not override this flag."
///         },
///         "invocation_protocols": {
///           "type": "array",
///           "items": {
///             "type": "string",
///             "enum": [
///               "chat",
///               "responses",
///               "messages",
///               "content",
///               "decisions",
///               "embeddings",
///               "video"
///             ]
///           },
///           "description": "Exact approved model interfaces; an interface outside this list remains denied regardless of the model grant."
///         },
///         "expires_at_ms": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "format": "int64",
///           "description": "Unix milliseconds for finite expiration. Null means no automatic expiration, not an invalid or unknown timestamp. Rotation preserves this state."
///         },
///         "last_used_at_ms": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "format": "int64",
///           "description": "Latest durable dispatch intent in Unix milliseconds. Null means no attributed dispatch is recorded, not that the credential was never authenticated. Rotation preserves the old key's history; its replacement starts without a dispatch record."
///         },
///         "revoked": {
///           "type": "boolean"
///         },
///         "expired": {
///           "type": "boolean"
///         },
///         "slug": {
///           "type": "string",
///           "maxLength": 48,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///           "description": "Stable readable slug for product URLs. Renaming preserves it."
///         }
///       }
///     },
///     "ApiErrorResponse": {
///       "type": "object",
///       "required": [
///         "error"
///       ],
///       "description": "Gateway application error envelope. This does not describe framework body/path parsing failures or a proxy-generated response. Branch on error.type and HTTP status rather than matching message text.",
///       "properties": {
///         "error": {
///           "type": "object",
///           "required": [
///             "message",
///             "type",
///             "param",
///             "code"
///           ],
///           "properties": {
///             "message": {
///               "type": "string",
///               "description": "Safe human-readable explanation; not a stable programmatic identifier."
///             },
///             "type": {
///               "type": "string",
///               "description": "Machine-readable failure category; new categories may be added."
///             },
///             "param": {
///               "type": "null"
///             },
///             "code": {
///               "type": "integer",
///               "minimum": 400,
///               "maximum": 599,
///               "description": "HTTP status code, not a separate application error number."
///             }
///           }
///         }
///       }
///     },
///     "WorkspaceKeyDetail": {
///       "description": "Workspace management key metadata and customer policies. Never contains the API secret or Provider procurement information.",
///       "allOf": [
///         {
///           "$ref": "#/components/schemas/WorkspaceKey"
///         },
///         {
///           "type": "object",
///           "required": [
///             "spending_limits",
///             "request_rate_limit",
///             "token_rate_limit",
///             "concurrency_limit",
///             "token_usage_window",
///             "ip_policy"
///           ],
///           "properties": {
///             "spending_limits": {
///               "type": "array",
///               "items": {
///                 "$ref": "#/components/schemas/WorkspaceKeySpendingAccount"
///               }
///             },
///             "request_rate_limit": {
///               "$ref": "#/components/schemas/WorkspaceKeyRequestRate"
///             },
///             "token_rate_limit": {
///               "$ref": "#/components/schemas/WorkspaceKeyTokenRate"
///             },
///             "concurrency_limit": {
///               "$ref": "#/components/schemas/WorkspaceKeyConcurrency"
///             },
///             "token_usage_window": {
///               "anyOf": [
///                 {
///                   "$ref": "#/components/schemas/WorkspaceKeyUsageWindow"
///                 },
///                 {
///                   "type": "null"
///                 }
///               ],
///               "description": "Null when no snapshot is available; never infer zero usage."
///             },
///             "ip_policy": {
///               "$ref": "#/components/schemas/WorkspaceKeyIpPolicy"
///             }
///           }
///         }
///       ]
///     },
///     "IssuedWorkspaceKeyDetail": {
///       "type": "object",
///       "required": [
///         "id",
///         "token",
///         "key"
///       ],
///       "properties": {
///         "id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "token": {
///           "type": "string",
///           "description": "One-time secret returned only on creation or rotation. Store securely; never included in key directories or detail reads."
///         },
///         "key": {
///           "anyOf": [
///             {
///               "$ref": "#/components/schemas/WorkspaceKeyDetail"
///             },
///             {
///               "type": "null"
///             }
///           ],
///           "description": "Post-write detail snapshot; can be null if the key is removed before this read. The issued secret is still returned only once."
///         }
///       }
///     },
///     "WorkspaceKeyDetailPage": {
///       "type": "object",
///       "required": [
///         "data"
///       ],
///       "properties": {
///         "data": {
///           "type": "array",
///           "items": {
///             "$ref": "#/components/schemas/WorkspaceKeyDetail"
///           }
///         },
///         "next_cursor": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "uuid",
///           "description": "Present when limit or after selects paging. Null ends the directory."
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn list_keys(
    State(state): State<AppState>,
    Path(workspace): Path<Uuid>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<super::KeyListQuery>,
) -> Result<Json<Value>, ApiError> {
    if query.reveal == Some(true) {
        return Err(ApiError::invalid_request(
            "API key secrets can only be revealed when retrieving a single key",
        ));
    }
    let (_, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Read).await?;
    if query.limit.is_some() || query.after.is_some() || query.status.is_some() {
        let limit = query.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) {
            return Err(ApiError::invalid_request(
                "Key page limit must be between 1 and 100",
            ));
        }
        let (data, next_cursor) = state
            .store
            .key_detail_directory_page(
                scope,
                query.after,
                limit,
                query
                    .status
                    .map(|status| matches!(status, super::KeyListStatus::Active)),
            )
            .await
            .map_err(ApiError::from_store)?;
        return Ok(Json(
            serde_json::json!({"data": data, "next_cursor": next_cursor}),
        ));
    }
    let data = state
        .store
        .list_key_details(scope)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(serde_json::json!({"data": data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys",
///   "method": "post",
///   "operation": {
///     "operationId": "createWorkspaceKey",
///     "summary": "Create a workspace API key with optional initial limits and policies",
///     "description": "Issues a new workspace API key and optionally configures initial spending limits, RPM/TPM/concurrency limits, and IP allowlist CIDRs in a single call. Explicit allowed_cidrs: [] denies every source; null or omission leaves sources unrestricted. Matches the independent IP policy endpoint. Requires an installation credential or member session with workspace write access. Workspace inference API keys do not authorize key management. With Idempotency-Key, retries cannot create a second credential. HTTP 201 returns a new secret once; HTTP 200 means the mutation already committed and the secret is unavailable. Inspect or revoke the resulting key before explicitly replacing lost access. Without this header, legacy non-idempotent behavior remains.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "Idempotency-Key",
///         "in": "header",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "Keep this nonzero UUID and identical input for every retry. A committed replay returns metadata only and never repeats the secret."
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": [
///               "name",
///               "ttl_seconds"
///             ],
///             "properties": {
///               "name": {
///                 "type": "string"
///               },
///               "allowed_models": {
///                 "type": "array",
///                 "items": {
///                   "type": "string"
///                 }
///               },
///               "ttl_seconds": {
///                 "type": [
///                   "integer",
///                   "null"
///                 ]
///               },
///               "spending_limit": {
///                 "type": [
///                   "object",
///                   "null"
///                 ],
///                 "required": [
///                   "currency",
///                   "limit_nanos"
///                 ],
///                 "properties": {
///                   "currency": {
///                     "type": "string"
///                   },
///                   "limit_nanos": {
///                     "type": [
///                       "string",
///                       "null"
///                     ]
///                   }
///                 }
///               },
///               "requests_per_minute": {
///                 "type": [
///                   "integer",
///                   "null"
///                 ]
///               },
///               "tokens_per_minute": {
///                 "type": [
///                   "integer",
///                   "null"
///                 ]
///               },
///               "max_concurrent_requests": {
///                 "type": [
///                   "integer",
///                   "null"
///                 ]
///               },
///               "allowed_cidrs": {
///                 "type": [
///                   "array",
///                   "null"
///                 ],
///                 "description": "Empty array denies every source; null or omission leaves sources unrestricted.",
///                 "items": {
///                   "type": "string"
///                 }
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Issued key identity, one-time secret, and full key detail",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/IssuedWorkspaceKeyDetail"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "409": {
///         "description": "Revision or write conflict; reload current state before retrying.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "413": {
///         "description": "Request body exceeds the route limit.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "415": {
///         "description": "Unsupported request Content-Type.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "422": {
///         "description": "JSON body does not match the input type.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "200": {
///         "description": "Previously committed mutation; secret cannot be retrieved",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "key",
///                 "secret_available"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "secret_available": {
///                   "type": "boolean",
///                   "const": false
///                 },
///                 "key": {
///                   "type": [
///                     "object",
///                     "null"
///                   ],
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn create_key(
    State(state): State<AppState>,
    Path(workspace): Path<Uuid>,
    headers: HeaderMap,
    input: Result<Json<UnifiedKeyCreateInput>, axum::extract::rejection::JsonRejection>,
) -> Result<(StatusCode, [(String, String); 1], Json<Value>), ApiError> {
    let (auth, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    let Json(input) = input
        .map_err(|_| ApiError::invalid_request("Invalid workspace API key creation payload"))?;
    let has_policies = input.spending_limit.is_some()
        || input.requests_per_minute.is_some()
        || input.tokens_per_minute.is_some()
        || input.max_concurrent_requests.is_some()
        || input.allowed_cidrs.is_some();
    if has_policies {
        require_owner_for_policy(auth)?;
    }
    let spending_limit = if let Some(spending) = input.spending_limit {
        validate_currency(&spending.currency)?;
        let amount = spending
            .limit_nanos
            .as_deref()
            .map(parse_nonnegative_decimal)
            .transpose()?;
        Some(niu_storage::KeySpendingLimitUpdate {
            currency: spending.currency,
            amount,
            expected_revision: 0,
        })
    } else {
        None
    };
    let mut models = crate::vendors::scoped_models(&state, scope.organization_id).await?;
    models.extend(crate::codex::private_models(&state, scope).await?);
    let all_models = input.allowed_models.len() == 1 && input.allowed_models[0] == "*";
    if (!all_models && input.allowed_models.iter().any(|m| !models.contains_key(m)))
        || (input.allowed_models.iter().any(|model| model == "*") && !all_models)
    {
        return Err(ApiError::invalid_request("Every granted model must exist"));
    }
    let actor = super::audit_actor(auth);
    let policies = niu_storage::UnifiedKeyPoliciesInput {
        spending_limit,
        request_rate_limit: input.requests_per_minute.map(|rpm| (Some(rpm), 0)),
        token_rate_limit: input.tokens_per_minute.map(|tpm| (Some(tpm), 0)),
        concurrency_limit: input.max_concurrent_requests.map(|conc| (Some(conc), 0)),
        ip_policy: input.allowed_cidrs.map(|cidrs| (Some(cidrs), 0)),
    };
    let request = key_mutation_request(&headers)?;
    let sealer = super::key_secret_sealer(&state, scope);
    let issued = if let Some(request) = request {
        state
            .store
            .issue_key_request_with_sealer(
                scope,
                request,
                &input.name,
                &input.allowed_models,
                input.ttl_seconds,
                policies,
                actor,
                sealer.as_deref(),
            )
            .await
            .map_err(ApiError::from_store)?
    } else {
        let issued = state
            .store
            .issue_key_with_policies_and_sealer(
                scope,
                &input.name,
                &input.allowed_models,
                input.ttl_seconds,
                policies,
                actor,
                sealer.as_deref(),
            )
            .await
            .map_err(ApiError::from_store)?;
        niu_storage::KeyMutationResult {
            id: issued.id,
            token: Some(issued.token),
        }
    };
    let detail = state
        .store
        .key_detail(scope, issued.id)
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or(Value::Null);
    let fresh = issued.token.is_some();
    let mut result = serde_json::json!({"id":issued.id,"key":detail,"secret_available":fresh});
    if let Some(secret) = issued.token {
        result["token"] = serde_json::json!(secret);
    }
    Ok((
        if fresh {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        [("cache-control".into(), "no-store".into())],
        Json(result),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/lookup/{reference}",
///   "method": "get",
///   "operation": {
///     "operationId": "lookupWorkspaceKey",
///     "summary": "Look up a masked workspace API key by its readable link",
///     "description": "Requires workspace read access. Resolves the exact workspace key slug, including a revoked or expired key. Accepts a canonical lowercase UUID from legacy links only if no slug matches. Returns null for a missing key in an authorized workspace. Does not accept query parameters or return secrets. Use the key ID endpoint for actions.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "reference",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///           "maxLength": 48
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "One masked key or null",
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
///                       "$ref": "#/components/schemas/WorkspaceKeyDetail"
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
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn lookup_key(
    State(state): State<AppState>,
    Path((workspace, reference)): Path<(Uuid, String)>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<
    (
        [(axum::http::header::HeaderName, &'static str); 1],
        Json<Value>,
    ),
    ApiError,
> {
    let (_, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Read).await?;
    if query.is_some()
        || reference.len() > 48
        || !reference.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
    {
        return Err(ApiError::invalid_request("Invalid workspace key reference"));
    }
    let data = state
        .store
        .key_detail_by_reference(scope, &reference)
        .await
        .map_err(ApiError::from_store)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({"data": data})),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/{key}",
///   "method": "get",
///   "operation": {
///     "operationId": "getWorkspaceKey",
///     "summary": "Retrieve a workspace API key with its policies and usage window",
///     "description": "Returns metadata, spending limits, RPM/TPM/concurrency limits, IP allowlist policy, and 60-second usage window for a single workspace API key. Requires an installation credential or member session with workspace read access. Workspace inference API keys do not authorize key management.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "key",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Workspace API key detail",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/WorkspaceKeyDetail"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn get_key(
    State(state): State<AppState>,
    Path((workspace, key)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<super::KeyListQuery>,
) -> Result<
    (
        [(axum::http::header::HeaderName, &'static str); 1],
        Json<Value>,
    ),
    ApiError,
> {
    let reveal = query.reveal == Some(true);
    let (auth, scope) = authorize_workspace(
        &state,
        &headers,
        workspace,
        if reveal {
            AdminPermission::Write
        } else {
            AdminPermission::Read
        },
    )
    .await?;
    let mut detail = state
        .store
        .key_detail(scope, key)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if reveal && let Some(cipher) = state.vendor_cipher.as_deref() {
        let actor = super::key_audit_actor(auth);
        let secrets = state
            .store
            .reveal_key_secrets(scope, &[key], &actor)
            .await
            .map_err(ApiError::from_store)?;
        if let Some(ciphertext) = secrets.get(&key) {
            let secret = cipher
                .open_api_key_secret(scope, key, ciphertext)
                .map_err(|_| ApiError::unavailable())?;
            let preview = if secret.len() >= 12 {
                format!("{}••••••••{}", &secret[..8], &secret[secret.len() - 4..])
            } else {
                "niu_••••••••".to_string()
            };
            if let Some(obj) = detail.as_object_mut() {
                obj.insert("token".to_string(), Value::String(secret));
                obj.insert("token_preview".to_string(), Value::String(preview));
            }
        }
    }
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(detail),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/{key}",
///   "method": "patch",
///   "operation": {
///     "operationId": "updateWorkspaceKey",
///     "summary": "Update workspace API key metadata and policies",
///     "description": "Updates key name, model grants, spending limit, RPM/TPM/concurrency limits, and IP allowlist policy in a single request and returns the updated key detail. Omitting ip_policy leaves it unchanged. Within ip_policy, explicit allowed_cidrs: [] denies every source and null permits any source, matching the independent IP policy endpoint. Existing saved policies are not reinterpreted. Requires an installation credential or member session with workspace write access. Workspace inference API keys do not authorize key management.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "key",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object"
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Updated workspace API key detail",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/WorkspaceKeyDetail"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "409": {
///         "description": "Revision or write conflict; reload current state before retrying.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "413": {
///         "description": "Request body exceeds the route limit.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "415": {
///         "description": "Unsupported request Content-Type.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "422": {
///         "description": "JSON body does not match the input type.",
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn update_key(
    State(state): State<AppState>,
    Path((workspace, key)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<UnifiedKeyUpdateInput>,
) -> Result<Json<Value>, ApiError> {
    let (auth, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    let current = state
        .store
        .key_detail(scope, key)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;

    let has_policies = input.spending_limit.is_some()
        || input.request_rate_limit.is_some()
        || input.token_rate_limit.is_some()
        || input.concurrency_limit.is_some()
        || input.ip_policy.is_some();
    if has_policies {
        require_owner_for_policy(auth)?;
    }
    let actor = super::audit_actor(auth);

    let metadata_inputs = if input.name.is_some() || input.allowed_models.is_some() {
        let name = input
            .name
            .as_deref()
            .or_else(|| current.get("name").and_then(Value::as_str))
            .ok_or_else(|| ApiError::invalid_request("Key name is required"))?
            .to_owned();
        let allowed_models: Vec<String> = match input.allowed_models {
            Some(models) => models,
            None => current
                .get("allowed_models")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_else(super::all_model_aliases),
        };
        let expected_revision = input
            .expected_revision
            .or_else(|| current.get("revision").and_then(Value::as_i64))
            .unwrap_or(1);
        let mut models = crate::vendors::scoped_models(&state, scope.organization_id).await?;
        models.extend(crate::codex::private_models(&state, scope).await?);
        let all_models = allowed_models.len() == 1 && allowed_models[0] == "*";
        if (!all_models && allowed_models.iter().any(|m| !models.contains_key(m)))
            || (allowed_models.iter().any(|m| m == "*") && !all_models)
        {
            return Err(ApiError::invalid_request("Every granted model must exist"));
        }
        let actor_label = match auth {
            AdminAuthorization::Installation => "installation".to_owned(),
            AdminAuthorization::Operator(operator) => format!("operator:{}", operator.id),
        };
        Some((name, allowed_models, expected_revision, actor_label))
    } else {
        None
    };

    let spending_limit = if let Some(spending) = input.spending_limit {
        validate_currency(&spending.currency)?;
        let amount = spending
            .limit_nanos
            .as_deref()
            .map(parse_nonnegative_decimal)
            .transpose()?;
        let expected = match spending.expected_revision {
            Some(ref rev) => parse_nonnegative_decimal(rev)?,
            None => current
                .get("spending_limits")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter().find(|item| {
                        item.get("currency").and_then(Value::as_str)
                            == Some(spending.currency.as_str())
                    })
                })
                .and_then(|item| item.get("revision").and_then(Value::as_str))
                .and_then(|rev| rev.parse::<i64>().ok())
                .unwrap_or(0),
        };
        Some(niu_storage::KeySpendingLimitUpdate {
            currency: spending.currency,
            amount,
            expected_revision: expected,
        })
    } else {
        None
    };
    let request_rate_limit = if let Some(rate) = input.request_rate_limit {
        let expected = match rate.expected_revision {
            Some(ref rev) => parse_nonnegative_decimal(rev)?,
            None => current
                .pointer("/request_rate_limit/revision")
                .and_then(Value::as_str)
                .and_then(|rev| rev.parse::<i64>().ok())
                .unwrap_or(0),
        };
        Some((rate.requests_per_minute, expected))
    } else {
        None
    };
    let token_rate_limit = if let Some(token_rate) = input.token_rate_limit {
        let expected = match token_rate.expected_revision {
            Some(ref rev) => parse_nonnegative_decimal(rev)?,
            None => current
                .pointer("/token_rate_limit/revision")
                .and_then(Value::as_str)
                .and_then(|rev| rev.parse::<i64>().ok())
                .unwrap_or(0),
        };
        Some((token_rate.tokens_per_minute, expected))
    } else {
        None
    };
    let concurrency_limit = if let Some(conc) = input.concurrency_limit {
        let expected = match conc.expected_revision {
            Some(ref rev) => parse_nonnegative_decimal(rev)?,
            None => current
                .pointer("/concurrency_limit/revision")
                .and_then(Value::as_str)
                .and_then(|rev| rev.parse::<i64>().ok())
                .unwrap_or(0),
        };
        Some((conc.max_concurrent_requests, expected))
    } else {
        None
    };
    let ip_policy = if let Some(ip) = input.ip_policy {
        let expected = match ip.expected_revision {
            Some(ref rev) => parse_nonnegative_decimal(rev)?,
            None => current
                .pointer("/ip_policy/revision")
                .and_then(Value::as_str)
                .and_then(|rev| rev.parse::<i64>().ok())
                .unwrap_or(0),
        };
        Some((ip.allowed_cidrs, expected))
    } else {
        None
    };

    let metadata =
        metadata_inputs
            .as_ref()
            .map(|(name, allowed_models, expected_revision, actor_label)| {
                niu_storage::KeyMetadataUpdate {
                    name,
                    models: allowed_models,
                    expected_revision: *expected_revision,
                    actor: actor_label,
                }
            });
    let policies = niu_storage::UnifiedKeyPoliciesInput {
        spending_limit,
        request_rate_limit,
        token_rate_limit,
        concurrency_limit,
        ip_policy,
    };
    state
        .store
        .update_key_with_policies(scope, key, metadata, policies, actor)
        .await
        .map_err(ApiError::from_store)?;

    let updated = state
        .store
        .key_detail(scope, key)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(updated))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/{key}",
///   "method": "delete",
///   "operation": {
///     "operationId": "revokeWorkspaceKey",
///     "summary": "Revoke a workspace API key",
///     "description": "Idempotently revokes a workspace API key within the authorized workspace scope. Requires an installation credential or member session with workspace write access. Workspace inference API keys do not authorize key management.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "key",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "204": {
///         "description": "Key revoked"
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn revoke_key(
    State(state): State<AppState>,
    Path((workspace, key)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (_, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    state
        .store
        .revoke_key(scope, key)
        .await
        .map_err(ApiError::from_store)?;
    Ok(StatusCode::NO_CONTENT)
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/{key}/rotate",
///   "method": "post",
///   "operation": {
///     "operationId": "rotateWorkspaceKey",
///     "summary": "Rotate a workspace API key while preserving its policies and expiry",
///     "description": "Atomically revokes the existing key and issues a replacement key sharing the same model grants, expiration, and policy lineage. Requires an installation credential or member session with workspace write access. Workspace inference API keys do not authorize key management. With Idempotency-Key, retries cannot create a second credential. HTTP 201 returns a new secret once; HTTP 200 means the mutation already committed and the secret is unavailable. Inspect or revoke the resulting key before explicitly replacing lost access. Without this header, legacy non-idempotent behavior remains.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "key",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "Idempotency-Key",
///         "in": "header",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "Keep this nonzero UUID and identical input for every retry. A committed replay returns metadata only and never repeats the secret."
///       }
///     ],
///     "responses": {
///       "201": {
///         "description": "Replacement key identity, one-time secret, and full key detail",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/IssuedWorkspaceKeyDetail"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid path, query or input. Framework parsing failures may be plain text.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           },
///           "text/plain": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, expired or revoked management credential.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Insufficient management permission.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Workspace or key not found in the authorized scope.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage or required configuration is unavailable.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "409": {
///         "description": "Revision or write conflict; reload current state before retrying.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ApiErrorResponse"
///             }
///           }
///         }
///       },
///       "200": {
///         "description": "Previously committed mutation; secret cannot be retrieved",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "key",
///                 "secret_available"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "secret_available": {
///                   "type": "boolean",
///                   "const": false
///                 },
///                 "key": {
///                   "type": [
///                     "object",
///                     "null"
///                   ],
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn rotate_key(
    State(state): State<AppState>,
    Path((workspace, key)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<(StatusCode, [(String, String); 1], Json<Value>), ApiError> {
    let (_, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    let sealer = super::key_secret_sealer(&state, scope);
    let issued = if let Some(request) = key_mutation_request(&headers)? {
        state
            .store
            .rotate_key_request_with_sealer(scope, request, key, sealer.as_deref())
            .await
            .map_err(ApiError::from_store)?
    } else {
        let issued = state
            .store
            .rotate_key_with_sealer(scope, key, sealer.as_deref())
            .await
            .map_err(ApiError::from_store)?;
        niu_storage::KeyMutationResult {
            id: issued.id,
            token: Some(issued.token),
        }
    };
    let detail = state
        .store
        .key_detail(scope, issued.id)
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or(Value::Null);
    let fresh = issued.token.is_some();
    let mut result = serde_json::json!({"id":issued.id,"key":detail,"secret_available":fresh});
    if let Some(secret) = issued.token {
        result["token"] = serde_json::json!(secret);
    }
    Ok((
        if fresh {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        [("cache-control".into(), "no-store".into())],
        Json(result),
    ))
}

fn key_mutation_request(headers: &HeaderMap) -> Result<Option<Uuid>, ApiError> {
    let mut values = headers.get_all("idempotency-key").iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(ApiError::invalid_request("Use one Idempotency-Key header"));
    }
    let value = value
        .to_str()
        .ok()
        .and_then(|value| Uuid::parse_str(value).ok())
        .filter(|value| !value.is_nil())
        .ok_or_else(|| ApiError::invalid_request("Idempotency-Key must be a nonzero UUID"))?;
    Ok(Some(value))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/keys/requests/{request}",
///   "method": "get",
///   "operation": {
///     "operationId": "getWorkspaceKeyRequest",
///     "x-niu-implementation": "implemented",
///     "security": [{"bearerAuth":[]}],
///     "summary": "Reconcile an API key creation or rotation request",
///     "description": "Requires current workspace write access. Returns only a committed outcome and key metadata, never a key secret. Null data means no committed outcome was observed; an in-flight request may still commit, so retry only the same Idempotency-Key and unchanged input. This response is not cacheable.",
///     "parameters": [
///       {"name":"workspace","in":"path","required":true,"schema":{"type":"string","format":"uuid"}},
///       {"name":"request","in":"path","required":true,"schema":{"type":"string","format":"uuid"}}
///     ],
///     "responses": {
///       "200":{"description":"Observed durable outcome, without secrets","content":{"application/json":{"schema":{"type":"object","required":["data"],"properties":{"data":{"oneOf":[{"type":"null"},{"type":"object","required":["action","key"],"properties":{"action":{"type":"string","enum":["create","rotate"]},"key":{"type":"object","additionalProperties":true}}}]}}}}}},
///       "401":{"description":"Authentication required"},
///       "403":{"description":"Workspace write access required"},
///       "404":{"description":"Workspace is unavailable to this caller"}
///     }
///   }
/// }
/// ```
pub async fn key_request_status(
    State(state): State<AppState>,
    Path((workspace, request)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<([(String, String); 1], Json<Value>), ApiError> {
    let (_, scope) =
        authorize_workspace(&state, &headers, workspace, AdminPermission::Write).await?;
    let status = state
        .store
        .key_request_status(scope, request)
        .await
        .map_err(ApiError::from_store)?;
    let data = if let Some(status) = status {
        let key = state
            .store
            .key_detail(scope, status.key_id)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(ApiError::not_found)?;
        serde_json::json!({"action":status.action,"key":key})
    } else {
        Value::Null
    };
    Ok((
        [("cache-control".into(), "no-store".into())],
        Json(serde_json::json!({"data":data})),
    ))
}
