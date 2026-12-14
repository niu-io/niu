//! Administrator endpoints. The configured token bootstraps installation ownership;
//! durable operator sessions carry role-based access after setup.
pub mod administrators;
pub mod agent_authorizations;
pub mod asset_requests;
pub mod browser_tokens;
pub mod chat_sessions;
pub(crate) mod connection_incidents;
pub mod guardrails;
pub(crate) mod key_concurrency;
pub mod key_ip;
pub(crate) mod key_request_rate;
pub mod key_spending;
pub(crate) mod key_token_rate;
pub mod media_detectors;
pub mod oauth;
mod operator_audit;
pub mod passwords;
pub mod platform_audit;
pub mod preferences;
pub mod profile;
pub mod registrations;
pub mod request_exports;
pub mod request_payloads;
pub(crate) mod session;
pub(crate) mod vendor_cooldown;
pub(crate) mod vendor_request_rate;
pub mod video_composer_drafts;
pub mod workspace_aliases;
pub mod workspace_spending;
pub use operator_audit::operator_events;
pub use session::{
    claim_session_membership, current_session, member_administration, patch_session,
    set_member_administration, switch_session_organization, update_session_role,
};

use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use niu_storage::{AdminPermission, OperatorAuditActor, OperatorScope, TenantScope};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Name {
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrganizationInput {
    name: String,
    slug: Option<String>,
    #[serde(default, deserialize_with = "non_null_optional_string")]
    currency: Option<String>,
    #[serde(default, deserialize_with = "non_null_optional_string")]
    account_kind: Option<String>,
    attach_creator: Option<bool>,
}

fn non_null_optional_string<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceInput {
    name: String,
    slug: Option<String>,
    spending_limit: Option<WorkspaceCreationLimitInput>,
    organization_id: Option<Uuid>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceCreationLimitInput {
    currency: String,
    limit_nanos: String,
}
// Keep the field required: omission must not silently create a permanent key.
fn required_key_lifetime<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    Option::<i64>::deserialize(deserializer)
}

fn all_model_aliases() -> Vec<String> {
    vec!["*".to_owned()]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorInput {
    organization_id: Uuid,
    project_id: Option<Uuid>,
    name: String,
    role: niu_storage::OperatorRole,
    expires_in_seconds: Option<i64>,
    #[serde(default = "issue_initial_session")]
    issue_session: bool,
    email: Option<String>,
    password: Option<String>,
}

fn issue_initial_session() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorSessionInput {
    expires_in_seconds: i64,
}

async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    permission: AdminPermission,
) -> Result<crate::state::AdminAuthorization, ApiError> {
    state.authorize_admin_headers(headers, permission).await
}

fn audit_actor(authorization: crate::state::AdminAuthorization) -> OperatorAuditActor {
    match authorization {
        crate::state::AdminAuthorization::Installation => OperatorAuditActor::Installation,
        crate::state::AdminAuthorization::Operator(operator) => {
            OperatorAuditActor::Operator(operator.id)
        }
    }
}

pub(super) fn key_audit_actor(authorization: crate::state::AdminAuthorization) -> String {
    match authorization {
        crate::state::AdminAuthorization::Installation => "bootstrap_administrator".to_owned(),
        crate::state::AdminAuthorization::Operator(operator) => format!("operator:{}", operator.id),
    }
}

pub(super) fn key_secret_sealer(
    state: &AppState,
    scope: TenantScope,
) -> Option<Box<niu_storage::KeySecretSealer<'static>>> {
    let cipher = state.vendor_cipher.clone()?;
    Some(Box::new(move |key_id: Uuid, token: &str| {
        cipher
            .seal_api_key_secret(scope, key_id, token)
            .map_err(|_| niu_storage::StoreError::InvalidKey)
    }))
}

pub(crate) async fn validate_saved_api_key_secrets(
    store: &niu_storage::Store,
    cipher: Option<&crate::vendors::crypto::CredentialCipher>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut after = None;
    loop {
        let page = store
            .api_key_secret_page(after)
            .await
            .map_err(|_| "Cannot read revealable API key secrets")?;
        if page.is_empty() {
            return Ok(());
        }
        let cipher =
            cipher.ok_or("NIU_VENDOR_ENCRYPTION_KEY is required for persisted API key secrets")?;
        for (id, scope, ciphertext) in page {
            cipher.open_api_key_secret(scope, id, &ciphertext).map_err(
                |_| "Cannot authenticate persisted API key secrets with configured encryption key",
            )?;
            after = Some(id);
        }
    }
}

pub(crate) async fn authorize_project(
    state: &AppState,
    headers: &HeaderMap,
    permission: AdminPermission,
    organization_id: Uuid,
    project_id: Uuid,
) -> Result<crate::state::AdminAuthorization, ApiError> {
    let authorization = authorize(state, headers, permission).await?;
    if authorization.permits_project(TenantScope {
        organization_id,
        project_id,
    }) {
        Ok(authorization)
    } else {
        Err(ApiError::not_found())
    }
}

async fn authorize_operator_management(
    state: &AppState,
    headers: &HeaderMap,
    operator_id: Uuid,
) -> Result<crate::state::AdminAuthorization, ApiError> {
    let authorization = authorize(state, headers, AdminPermission::ManageOperators).await?;
    if authorization.is_installation() {
        return Ok(authorization);
    }
    let operator = state
        .store
        .operator_for_management(operator_id, audit_actor(authorization))
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let Some(organization_id) = operator.organization_id else {
        return Err(ApiError::not_found());
    };
    let scope = OperatorScope {
        organization_id,
        project_id: operator.project_id,
    };
    if authorization.can_manage_platform() || authorization.permits_operator_scope(scope) {
        Ok(authorization)
    } else {
        Err(ApiError::not_found())
    }
}
/// Shared creation header policy; never persist the caller's raw key.
pub(crate) fn creation_idempotency_key(headers: &HeaderMap) -> Result<Option<Vec<u8>>, ApiError> {
    use sha2::{Digest, Sha256};
    let mut keys = headers.get_all("idempotency-key").iter();
    let Some(key) = keys.next() else {
        return Ok(None);
    };
    if keys.next().is_some()
        || key.as_bytes().is_empty()
        || key.as_bytes().len() > 128
        || !key.as_bytes().iter().all(u8::is_ascii_graphic)
    {
        return Err(ApiError::invalid_request(
            "Use one Idempotency-Key containing 1 to 128 visible ASCII characters",
        ));
    }
    Ok(Some(Sha256::digest(key.as_bytes()).to_vec()))
}

fn validate_name(name: &str) -> Result<(), ApiError> {
    if name.trim().is_empty() || name.len() > 200 {
        return Err(ApiError::invalid_request(
            "Name must contain 1 to 200 bytes",
        ));
    }
    Ok(())
}

/// ```openapi
/// {
///   "path": "/api/v1/setup/default-workspace",
///   "method": "post",
///   "operation": {
///     "operationId": "getOrCreateDefaultWorkspace",
///     "x-niu-implementation": "implemented",
///     "summary": "Get or create the installation default workspace",
///     "description": "Installation credential only. First use atomically creates company/workspace ownership and a zero-funded USD balance account with zero approved credit. Repeated and concurrent calls reuse the designated default. Existing defaults retain their billing configuration. Development login uses the same first-use initializer. No API key, payment receipt or spending capacity is created. No request body is required. The legacy project_id field identifies the workspace; these identifiers are routing references, not display labels.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Stable default ownership references, without a data wrapper.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "organization_id",
///                 "project_id"
///               ],
///               "additionalProperties": false,
///               "properties": {
///                 "organization_id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "project_id": {
///                   "type": "string",
///                   "format": "uuid",
///                   "description": "Workspace routing identifier."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, invalid, expired or inference-only credential."
///       },
///       "403": {
///         "description": "Authenticated member lacks installation authority, including a platform administrator."
///       }
///     }
///   }
/// }
/// ```
pub async fn default_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    if !authorize(&state, &headers, AdminPermission::Write)
        .await?
        .is_installation()
    {
        return Err(ApiError::forbidden());
    }
    let scope = state
        .store
        .default_prepaid_workspace()
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({ "organization_id": scope.organization_id, "project_id": scope.project_id }),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}",
///   "method": "get",
///   "operation": {
///     "operationId": "resolveWorkspaceRoute",
///     "summary": "Get an authorized workspace by UUID or canonical slug",
///     "description": "Exact persisted workspace UUID, slug, or alias lookup independent of workspace list limits. Renames preserve the slug. Foreign, missing and malformed references return the same 404.",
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
///           "maxLength": 81
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Authorized workspace identity.",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "organization_id",
///                 "name",
///                 "route_slug",
///                 "slug",
///                 "slug_aliases"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "organization_id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "name": {
///                   "type": "string"
///                 },
///                 "route_slug": {
///                   "type": "string",
///                   "maxLength": 81,
///                   "description": "Deprecated compatibility alias for slug.",
///                   "deprecated": true
///                 },
///                 "slug": {
///                   "type": "string",
///                   "maxLength": 81,
///                   "description": "Stable, readable workspace slug. Use in dashboard URLs; renaming preserves it."
///                 },
///                 "slug_aliases": {
///                   "type": "array",
///                   "items": {
///                     "type": "string"
///                   },
///                   "description": "Previously issued slugs accepted for existing bookmarks."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid or inference-only credential."
///       },
///       "403": {
///         "description": "Credential lacks read permission."
///       },
///       "404": {
///         "description": "No authorized workspace matches the reference."
///       }
///     }
///   }
/// }
/// ```
pub async fn workspace_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(route_slug): Path<String>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Json<Value>), ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Read).await?;
    let trimmed = route_slug.trim();
    if trimmed.is_empty()
        || (Uuid::parse_str(trimmed).is_err()
            && (trimmed.chars().count() > 81
                || !trimmed
                    .chars()
                    .all(|c| (c.is_alphanumeric() && !c.is_uppercase()) || c == '-')))
    {
        return Err(ApiError::not_found());
    }
    let workspace = match authorization {
        crate::state::AdminAuthorization::Installation => state
            .store
            .workspace_route(trimmed, None, None)
            .await
            .map_err(ApiError::from_store)?,
        crate::state::AdminAuthorization::Operator(operator) => state
            .store
            .workspace_route_for_member(operator, trimmed)
            .await
            .map_err(ApiError::from_store)?,
    }
    .ok_or_else(ApiError::not_found)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!(workspace)),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}",
///   "method": "get",
///   "operation": {
///     "operationId": "resolveOrganizationRoute",
///     "summary": "Get an authorized organization by UUID or canonical slug",
///     "description": "Exact persisted organization UUID, slug, or alias lookup independent of directory page limits. Renames preserve the slug. Foreign, missing and malformed references return the same 404.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "organization",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "maxLength": 81
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Authorized organization identity.",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/CompanyMetadata"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid or inference-only credential."
///       },
///       "403": {
///         "description": "Credential lacks read permission."
///       },
///       "404": {
///         "description": "No authorized organization matches the reference."
///       }
///     }
///   }
/// }
/// ```
pub async fn organization_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(route_slug): Path<String>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Json<Value>), ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Read).await?;
    let trimmed = route_slug.trim();
    if trimmed.is_empty()
        || (Uuid::parse_str(trimmed).is_err()
            && (trimmed.chars().count() > 81
                || !trimmed
                    .chars()
                    .all(|c| (c.is_alphanumeric() && !c.is_uppercase()) || c == '-')))
    {
        return Err(ApiError::not_found());
    }
    let organization = match authorization {
        crate::state::AdminAuthorization::Installation => state
            .store
            .organization_route(trimmed, None)
            .await
            .map_err(ApiError::from_store)?,
        crate::state::AdminAuthorization::Operator(operator) => state
            .store
            .organization_route_for_member(operator, trimmed)
            .await
            .map_err(ApiError::from_store)?,
    }
    .ok_or_else(ApiError::not_found)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!(organization)),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}",
///   "method": "patch",
///   "operation": {
///     "operationId": "renameOrganization",
///     "summary": "Rename an organization",
///     "description": "Requires installation write access or an organization-wide owner membership. Trims the saved name and preserves the immutable organization slug and aliases.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "organization",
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
///     },
///     "responses": {
///       "200": {
///         "description": "Updated organization metadata.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/CompanyMetadata"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid name or identifier."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "403": {
///         "description": "Organization-wide owner or installation write permission required."
///       },
///       "404": {
///         "description": "Organization missing or outside authorized scope."
///       }
///     }
///   }
/// }
/// ```
pub async fn rename_organization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    Json(input): Json<Name>,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Write).await?;
    validate_name(&input.name)?;
    let member = match authorization {
        crate::state::AdminAuthorization::Installation => None,
        crate::state::AdminAuthorization::Operator(operator) => {
            if operator.scope.organization_id != organization {
                return Err(ApiError::not_found());
            }
            if operator.scope.project_id.is_some() {
                return Err(ApiError::forbidden());
            }
            Some(operator)
        }
    };
    let updated = state
        .store
        .rename_organization(organization, &input.name, member)
        .await
        .map_err(|error| match error {
            niu_storage::StoreError::Unauthorized => ApiError::forbidden(),
            other => ApiError::from_store(other),
        })?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!(updated)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyPageQuery {
    after: Option<Uuid>,
    limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePageQuery {
    organization_id: Option<Uuid>,
    after: Option<Uuid>,
    limit: Option<u16>,
}

/// Bounded current-scope directory in stable company/workspace creation order.
/// Follow next_cursor as after; missing or foreign cursors return 409.
/// Concurrent deletion of the cursor requires restarting directory traversal.
/// ```openapi
/// {
///   "path": "/api/v1/workspaces",
///   "method": "get",
///   "operation": {
///     "operationId": "listWorkspaces",
///     "summary": "List an authorized page of workspaces",
///     "description": "Requires installation or member read authorization. Member company/workspace scope is enforced server-side. Optional organization_id filters by organization within authorized scope (foreign organizations return 404). Stable company/workspace creation order; renaming does not move entries. Follow next_cursor as after with unchanged credentials until null. Pages reflect live state, not a snapshot; restart traversal if a cursor workspace is deleted. UUIDs are routing identifiers, not display labels.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "organization_id",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "Optional organization identifier to filter workspaces within authorized scope."
///       },
///       {
///         "name": "after",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "Last next_cursor from this authorized traversal."
///       },
///       {
///         "name": "limit",
///         "in": "query",
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 1000,
///           "default": 1000
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Authorized workspace page, with null next_cursor at the current end.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_cursor"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/WorkspaceDirectoryEntry"
///                   }
///                 },
///                 "next_cursor": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid page size, malformed cursor, or unknown query parameter."
///       },
///       "401": {
///         "description": "Missing, invalid, expired or revoked management credential."
///       },
///       "403": {
///         "description": "Credential lacks management read access."
///       },
///       "409": {
///         "description": "Cursor is missing, deleted or outside the authorized scope. Restart traversal."
///       }
///     }
///   },
///   "schemas": {
///     "WorkspaceDirectoryEntry": {
///       "type": "object",
///       "required": [
///         "id",
///         "name",
///         "route_slug",
///         "organization_id",
///         "organization_name",
///         "is_default",
///         "created_at_ms",
///         "active_key_count",
///         "requests_30d",
///         "requests_by_day",
///         "last_request_at_ms",
///         "slug",
///         "slug_aliases"
///       ],
///       "properties": {
///         "id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "name": {
///           "type": "string"
///         },
///         "route_slug": {
///           "type": "string",
///           "maxLength": 81,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///           "description": "Deprecated compatibility alias for slug.",
///           "deprecated": true
///         },
///         "organization_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "organization_name": {
///           "type": "string"
///         },
///         "is_default": {
///           "type": "boolean"
///         },
///         "created_at_ms": {
///           "type": "integer",
///           "format": "int64"
///         },
///         "active_key_count": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0
///         },
///         "requests_30d": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0,
///           "description": "Request operations created in the last 30 days; retries count once."
///         },
///         "requests_by_day": {
///           "type": "array",
///           "description": "UTC daily counts for today and the preceding 29 days, including zero days.",
///           "items": {
///             "type": "object",
///             "required": [
///               "start_ms",
///               "request_count"
///             ],
///             "properties": {
///               "start_ms": {
///                 "type": "integer",
///                 "format": "int64"
///               },
///               "request_count": {
///                 "type": "integer",
///                 "format": "int64",
///                 "minimum": 0
///               }
///             }
///           }
///         },
///         "last_request_at_ms": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "format": "int64"
///         },
///         "slug": {
///           "type": "string",
///           "maxLength": 81,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///           "description": "Stable, readable workspace slug. Use in dashboard URLs; renaming preserves it."
///         },
///         "slug_aliases": {
///           "type": "array",
///           "items": {
///             "type": "string"
///           },
///           "description": "Previously issued slugs accepted for existing bookmarks."
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn workspaces(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<WorkspacePageQuery>,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Read).await?;
    let (organization_id, project_id) = match authorization {
        crate::state::AdminAuthorization::Installation => (page.organization_id, None),
        crate::state::AdminAuthorization::Operator(operator) => {
            if page
                .organization_id
                .is_some_and(|requested| requested != operator.scope.organization_id)
            {
                return Err(ApiError::not_found());
            }
            (
                Some(operator.scope.organization_id),
                operator.scope.project_id,
            )
        }
    };
    let limit = page.limit.unwrap_or(1000);
    if !(1..=1000).contains(&limit) {
        return Err(ApiError::invalid_request(
            "Workspace page limit must be between 1 and 1000",
        ));
    }
    let mut workspaces = state
        .store
        .workspace_page(
            organization_id,
            project_id,
            page.after,
            i64::from(limit) + 1,
        )
        .await
        .map_err(ApiError::from_store)?;
    let next_cursor = if workspaces.len() > limit as usize {
        workspaces.truncate(limit as usize);
        workspaces.last().map(|workspace| workspace.id)
    } else {
        None
    };
    Ok(Json(
        json!({"data": workspaces, "next_cursor": next_cursor}),
    ))
}

pub async fn rename_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((organization_id, project_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<Name>,
) -> Result<Json<Value>, ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Write,
        organization_id,
        project_id,
    )
    .await?;
    validate_name(&input.name)?;
    if !state
        .store
        .rename_workspace(
            TenantScope {
                organization_id,
                project_id,
            },
            &input.name,
        )
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({"id":project_id,"name":input.name.trim()})))
}

pub async fn delete_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((organization_id, project_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let authorization = authorize_project(
        &state,
        &headers,
        AdminPermission::ManageOperators,
        organization_id,
        project_id,
    )
    .await?;
    if let crate::state::AdminAuthorization::Operator(operator) = authorization
        && operator.scope.project_id.is_some()
    {
        return Err(ApiError::forbidden());
    }
    if !state
        .store
        .delete_empty_workspace(TenantScope {
            organization_id,
            project_id,
        })
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Create within current member scope or installation-selected company scope.
/// Optional Idempotency-Key (1..=128 visible ASCII bytes) is durable and actor-scoped.
/// Replays return 201 with the original workspace identity and current metadata;
/// changed input returns 409, and replay after deletion returns 404 without recreation.
/// Company, zero-funded account, workspace and receipt commit in one transaction.
/// Member/session access is rechecked after lock waits and held through commit;
/// stale authorization is rejected with 401 before creation or receipt replay.
/// ```openapi
/// {
///   "path": "/api/v1/workspaces",
///   "method": "post",
///   "operation": {
///     "operationId": "createWorkspace",
///     "summary": "Create a workspace with retry-safe identity",
///     "description": "Requires installation write access or a company-scoped member allowed to create workspaces. Workspace creation does not require payment readiness and does not authorize paid execution. Optional Idempotency-Key is durable and actor-scoped: identical input returns the original identity and current metadata with 201; changed input returns 409; replay after deletion returns 404 without recreation. Installation credentials share one namespace; members use their stable member identity. Without the header, each successful call creates a workspace. Current member/session authorization is rechecked after lock waits. If an installation caller omits organization_id, company, zero-funded account, zero approved credit, workspace and receipt commit together. No payment or funded balance is created.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "header",
///         "name": "Idempotency-Key",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 128,
///           "pattern": "^[!-~]+$"
///         },
///         "description": "One header containing visible ASCII characters. Retain the same value and input when recovering an uncertain response."
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/WorkspaceCreationInput"
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Created or replayed workspace with its current metadata.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/WorkspaceDirectoryEntry"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid name, malformed JSON syntax, or invalid/repeated Idempotency-Key header."
///       },
///       "422": {
///         "description": "JSON body has an unknown field, invalid field type or UUID, or is missing a required field."
///       },
///       "401": {
///         "description": "Missing, expired or revoked credentials, including member/session authorization lost while waiting for a lock."
///       },
///       "403": {
///         "description": "Credential does not have write access."
///       },
///       "404": {
///         "description": "Company scope is not permitted, or the workspace from the original idempotent creation has been deleted."
///       },
///       "409": {
///         "description": "The requested slug is already in use, or Idempotency-Key belongs to different creation input."
///       },
///       "503": {
///         "description": "Storage unavailable; the outcome may be uncertain. Retry with the same idempotency identity and input."
///       }
///     }
///   },
///   "schemas": {
///     "WorkspaceCreationInput": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "name"
///       ],
///       "properties": {
///         "name": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "description": "Must contain non-whitespace text; at most 200 UTF-8 bytes before trimming. The saved name is trimmed."
///         },
///         "organization_id": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "uuid",
///           "description": "Company scope. Members default to their current company. Installation callers may omit it to create a Personal workspace company."
///         },
///         "spending_limit": {
///           "type": "object",
///           "additionalProperties": false,
///           "required": ["currency", "limit_nanos"],
///           "properties": {
///             "currency": {"type": "string", "pattern": "^[A-Z]{3}$"},
///             "limit_nanos": {"type": "string", "pattern": "^[0-9]+$", "description": "Nonnegative nanounits, at most 9223372036854775807."}
///           },
///           "description": "Optional lifetime retail cap in an existing company account currency. Requires an owner or installation administrator. Saved atomically with the workspace; omitted means no limit."
///         },
///         "slug": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 48,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///           "description": "Optional unique slug. When omitted, generated from the name using pinyin for Chinese, normalized separators, and a numeric suffix on collisions. The value default is reserved."
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn create_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<WorkspaceInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Write).await?;
    let organization_id = match authorization {
        crate::state::AdminAuthorization::Installation => input.organization_id,
        crate::state::AdminAuthorization::Operator(operator) => {
            if authorization.can_manage_platform() {
                input
                    .organization_id
                    .or(Some(operator.scope.organization_id))
            } else {
                if !authorization.permits_project_creation(
                    input
                        .organization_id
                        .unwrap_or(operator.scope.organization_id),
                ) {
                    return Err(ApiError::not_found());
                }
                Some(operator.scope.organization_id)
            }
        }
    };
    validate_name(&input.name)?;
    if let Some(slug) = &input.slug
        && (slug.is_empty()
            || slug.chars().count() > 48
            || slug == "default"
            || !slug
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || slug.starts_with('-')
            || slug.ends_with('-')
            || slug.contains("--"))
    {
        return Err(ApiError::invalid_request(
            "Slug must be 1–48 lowercase letters, numbers, or single hyphens; default is reserved.",
        ));
    }
    let spending_limit = input
        .spending_limit
        .map(|limit| {
            if limit.currency.len() != 3
                || !limit.currency.bytes().all(|c| c.is_ascii_uppercase())
                || limit.limit_nanos.is_empty()
                || !limit.limit_nanos.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(ApiError::invalid_request(
                    "Enter a currency and a nonnegative exact spending limit.",
                ));
            }
            let limit_nanos = limit.limit_nanos.parse::<i64>().map_err(|_| {
                ApiError::invalid_request("Spending limit exceeds the supported range.")
            })?;
            Ok(niu_storage::WorkspaceCreationLimit {
                currency: limit.currency,
                limit_nanos,
            })
        })
        .transpose()?;
    let creation_key =
        creation_idempotency_key(&headers)?.map(|key_sha256| niu_storage::WorkspaceCreationKey {
            actor: audit_actor(authorization),
            key_sha256,
        });

    let scope = state
        .store
        .create_workspace_with_limit(
            organization_id,
            &input.name,
            input.slug.as_deref(),
            spending_limit,
            creation_key,
            match authorization {
                crate::state::AdminAuthorization::Installation => None,
                crate::state::AdminAuthorization::Operator(member) => Some(member),
            },
        )
        .await
        .map_err(ApiError::from_store)?;
    let workspace = state
        .store
        .workspaces(Some(scope.organization_id), Some(scope.project_id))
        .await
        .map_err(ApiError::from_store)?
        .into_iter()
        .next()
        .ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(json!(workspace))))
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations",
///   "method": "post",
///   "operation": {
///     "operationId": "createOrganization",
///     "summary": "Create an organization and its initial zero-funded account",
///     "description": "Authorized for installation administrators and authenticated member accounts. Atomically creates the organization, a durable URL-safe slug, and an initial account in the configured platform currency (USD for legacy installations before currency setup), with zero funding and zero approved credit. When called by a member session, also provisions an organization-wide owner membership for the account. The current session keeps its existing organization until an explicit PUT /api/v1/session/organization selects the new organization; switch before making scoped writes. No payment or funding receipt is recorded. Paid admission still requires permitted capacity and customer pricing. Name is validated and preserved without trimming. Optional Idempotency-Key is durable and actor-scoped: repeating the same input returns the original organization identity and current name with 201; different input returns 409. A deleted organization returns 404 without recreation. Without the header each successful call creates an organization. On uncertain outcomes retry the same key and input.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "name"
///             ],
///             "properties": {
///               "name": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 200,
///                 "description": "Must contain non-whitespace text and fit within 200 UTF-8 bytes."
///               },
///               "slug": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 48,
///                 "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
///                 "description": "Optional unique slug; generated from name when omitted. The value default is reserved."
///               },
///               "currency": {
///                 "type": "string",
///                 "pattern": "^[A-Z]{3}$",
///                 "default": "USD"
///               },
///               "account_kind": {
///                 "type": "string",
///                 "enum": ["personal", "organization"],
///                 "default": "organization",
///                 "description": "Account kind. Personal accounts require platform administration."
///               },
///               "attach_creator": {
///                 "type": "boolean",
///                 "default": true,
///                 "description": "When false (platform administrators only), creates a standalone customer account without adding the caller as a member."
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Organization identity, slug, and initial account currency.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "slug",
///                 "name",
///                 "currency"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "slug": {
///                   "type": "string",
///                   "maxLength": 81,
///                   "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$"
///                 },
///                 "name": {
///                   "type": "string"
///                 },
///                 "currency": {
///                   "type": "string",
///                   "pattern": "^[A-Z]{3}$"
///                 },
///                 "operator_id": {
///                   "type": "string",
///                   "format": "uuid",
///                   "description": "Provisioned owner membership identifier when created by a member session."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid name/slug/currency, malformed JSON syntax, or invalid/repeated Idempotency-Key header."
///       },
///       "401": {
///         "description": "Missing, invalid, expired or revoked management credential."
///       },
///       "403": {
///         "description": "Credential lacks management access."
///       },
///       "422": {
///         "description": "Missing required field, unknown field, or invalid JSON field type."
///       },
///       "503": {
///         "description": "Storage unavailable; creation outcome may be uncertain."
///       },
///       "404": {
///         "description": "The organization from the original idempotent creation was deleted."
///       },
///       "409": {
///         "description": "The requested slug is already in use, or Idempotency-Key was already used with different input."
///       }
///     },
///     "parameters": [
///       {
///         "in": "header",
///         "name": "Idempotency-Key",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 128,
///           "pattern": "^[!-~]+$"
///         },
///         "description": "Exactly one visible-ASCII identity; preserve it with the original input when retrying."
///       }
///     ]
///   }
/// }
/// ```
pub async fn organization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OrganizationInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Read).await?;
    validate_name(&input.name)?;
    let currency = input
        .currency
        .or(state
            .store
            .platform_currency()
            .await
            .map_err(ApiError::from_store)?)
        .unwrap_or_else(|| "USD".into());
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ApiError::invalid_request(
            "Currency must be a three-letter uppercase code",
        ));
    }
    let account_kind = match input.account_kind.as_deref() {
        None | Some("organization") => "organization",
        Some("personal") => "personal",
        Some(_) => {
            return Err(ApiError::invalid_request(
                "account_kind must be personal or organization",
            ));
        }
    };
    let creation_key = creation_idempotency_key(&headers)?;
    let platform_admin = authorization.can_manage_platform();
    match authorization {
        crate::state::AdminAuthorization::Installation => {
            let id = state
                .store
                .create_prepaid_organization_with_key_and_kind(
                    &input.name,
                    &currency,
                    account_kind,
                    creation_key.as_deref(),
                )
                .await
                .map_err(ApiError::from_store)?;
            let record = state
                .store
                .organization_page(Some(id), None, 1)
                .await
                .map_err(ApiError::from_store)?
                .into_iter()
                .next()
                .ok_or_else(ApiError::not_found)?;
            Ok((
                StatusCode::CREATED,
                Json(json!({
                    "id": id,
                    "slug": record.slug,
                    "name": record.name,
                    "account_kind": record.account_kind.unwrap_or_else(|| account_kind.to_string()),
                    "currency": currency,
                })),
            ))
        }
        crate::state::AdminAuthorization::Operator(principal) => {
            let standalone_customer =
                input.attach_creator == Some(false) || account_kind == "personal";
            if standalone_customer {
                if !platform_admin {
                    return Err(ApiError::forbidden());
                }
                let id = state
                    .store
                    .create_prepaid_organization_with_key_and_kind(
                        &input.name,
                        &currency,
                        account_kind,
                        creation_key.as_deref(),
                    )
                    .await
                    .map_err(ApiError::from_store)?;
                let record = state
                    .store
                    .organization_page(Some(id), None, 1)
                    .await
                    .map_err(ApiError::from_store)?
                    .into_iter()
                    .next()
                    .ok_or_else(ApiError::not_found)?;
                return Ok((
                    StatusCode::CREATED,
                    Json(json!({
                        "id": id,
                        "slug": record.slug,
                        "name": record.name,
                        "account_kind": record.account_kind.unwrap_or_else(|| account_kind.to_string()),
                        "currency": currency,
                    })),
                ));
            }
            let created = state
                .store
                .create_account_organization_with_slug(
                    principal,
                    &input.name,
                    input.slug.as_deref(),
                    &currency,
                    creation_key.as_deref(),
                )
                .await
                .map_err(ApiError::from_store)?;
            let current_name = state
                .store
                .organization_name(created.organization_id)
                .await
                .map_err(ApiError::from_store)?
                .ok_or_else(ApiError::not_found)?;
            Ok((
                StatusCode::CREATED,
                Json(json!({
                    "id": created.organization_id,
                    "slug": created.slug,
                    "name": current_name,
                    "account_kind": "organization",
                    "currency": created.currency,
                    "operator_id": created.operator_id,
                })),
            ))
        }
    }
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations",
///   "method": "get",
///   "operation": {
///     "operationId": "listOrganizations",
///     "summary": "List authorized company metadata",
///     "description": "Requires management read authorization. Member company scope is applied before paging, including workspace-scoped members. Stable creation order; renaming does not move entries. Follow next_cursor as after with unchanged credentials until null. Pages reflect live data, not a frozen snapshot; deletion of a cursor requires restarting traversal. Returns only identity/name metadata, never financial data or credentials.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Authorized company metadata.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_cursor"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/CompanyMetadata"
///                   }
///                 },
///                 "next_cursor": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, invalid, expired or revoked management credential."
///       },
///       "403": {
///         "description": "Credential lacks management read access."
///       },
///       "400": {
///         "description": "Invalid page size, cursor syntax or unknown query parameter."
///       },
///       "409": {
///         "description": "Cursor is missing, deleted or outside current company scope."
///       }
///     },
///     "parameters": [
///       {
///         "in": "query",
///         "name": "after",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "in": "query",
///         "name": "limit",
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 1000,
///           "default": 1000
///         }
///       }
///     ]
///   },
///   "schemas": {
///     "CompanyMetadata": {
///       "type": "object",
///       "required": [
///         "id",
///         "slug",
///         "name"
///       ],
///       "properties": {
///         "id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "slug": {
///           "type": "string",
///           "maxLength": 81,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$"
///         },
///         "slug_aliases": {
///           "type": "array",
///           "items": {
///             "type": "string"
///           }
///         },
///         "name": {
///           "type": "string"
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn organizations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<CompanyPageQuery>,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::Read).await?;
    let limit = page.limit.unwrap_or(1000);
    if !(1..=1000).contains(&limit) {
        return Err(ApiError::invalid_request(
            "Company page limit must be between 1 and 1000",
        ));
    }
    let mut organizations = match authorization {
        crate::state::AdminAuthorization::Installation => state
            .store
            .organization_page(None, page.after, i64::from(limit) + 1)
            .await
            .map_err(ApiError::from_store)?,
        crate::state::AdminAuthorization::Operator(operator) => state
            .store
            .member_organization_page(operator, page.after, i64::from(limit) + 1)
            .await
            .map_err(ApiError::from_store)?,
    };
    let next_cursor = if organizations.len() > limit as usize {
        organizations.truncate(limit as usize);
        organizations.last().map(|company| company.id)
    } else {
        None
    };
    Ok(Json(
        json!({"data": organizations, "next_cursor": next_cursor}),
    ))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct OperatorPage {
    organization_id: Option<Uuid>,
    after: Option<Uuid>,
    limit: Option<u32>,
}

pub async fn operators(
    State(state): State<AppState>,
    Query(page): Query<OperatorPage>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize(&state, &headers, AdminPermission::ManageOperators).await?;
    let scope = match authorization {
        crate::state::AdminAuthorization::Installation => {
            page.organization_id.map(|organization_id| OperatorScope {
                organization_id,
                project_id: None,
            })
        }
        crate::state::AdminAuthorization::Operator(operator) => {
            if !authorization.can_manage_platform()
                && page
                    .organization_id
                    .is_some_and(|id| id != operator.scope.organization_id)
            {
                return Err(ApiError::not_found());
            }
            if authorization.can_manage_platform() {
                page.organization_id.map(|organization_id| OperatorScope {
                    organization_id,
                    project_id: None,
                })
            } else {
                Some(operator.scope)
            }
        }
    };
    let limit = page.limit.unwrap_or(1000);
    if !(1..=1000).contains(&limit) {
        return Err(ApiError::invalid_request(
            "User page limit must be between 1 and 1000",
        ));
    }
    let mut operators = state
        .store
        .operator_page(scope, page.after, i64::from(limit) + 1)
        .await
        .map_err(ApiError::from_store)?;
    let next_cursor = if operators.len() > limit as usize {
        operators.truncate(limit as usize);
        operators.last().map(|operator| operator.id)
    } else {
        None
    };
    Ok(Json(json!({"data": operators, "next_cursor": next_cursor})))
}

pub async fn create_operator(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OperatorInput>,
) -> Result<(StatusCode, [(String, String); 1], Json<Value>), ApiError> {
    let scope = OperatorScope {
        organization_id: input.organization_id,
        project_id: input.project_id,
    };
    let authorization = authorize(&state, &headers, AdminPermission::ManageOperators).await?;
    if !authorization.permits_operator_scope(scope) && !authorization.can_manage_platform() {
        return Err(ApiError::not_found());
    }
    let key = creation_idempotency_key(&headers)?;
    if !input.issue_session {
        if input.expires_in_seconds.is_some() {
            return Err(ApiError::invalid_request(
                "Identity-only creation does not accept a session lifetime",
            ));
        }
        let key = key.ok_or_else(|| {
            ApiError::invalid_request("Identity-only creation requires Idempotency-Key")
        })?;
        let password_pair = match (input.email.as_deref(), input.password) {
            (None, None) => None,
            (Some(email), Some(password)) => {
                if !niu_storage::is_valid_email_address(email) {
                    return Err(ApiError::invalid_request("Invalid email address"));
                }
                let hash = crate::admin::passwords::hash_member_password_for_admin(
                    &state, &headers, password,
                )
                .await?;
                Some((email.to_owned(), hash))
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "Supply both email and password or omit both",
                ));
            }
        };
        let operator = state
            .store
            .create_operator_identity_with_password(
                scope,
                &input.name,
                input.role,
                password_pair
                    .as_ref()
                    .map(|(e, h)| (e.as_str(), h.as_str())),
                &key,
                audit_actor(authorization),
            )
            .await
            .map_err(ApiError::from_store)?;
        return Ok((
            StatusCode::CREATED,
            [("cache-control".into(), "no-store".into())],
            Json(json!({"operator":operator,"session":null,"token":null})),
        ));
    }
    if input.email.is_some() || input.password.is_some() {
        return Err(ApiError::invalid_request(
            "Password provisioning during member creation requires issue_session false",
        ));
    }
    if key.is_some() {
        return Err(ApiError::invalid_request(
            "Idempotency-Key requires identity-only creation with issue_session false",
        ));
    }
    let expires_in_seconds = input
        .expires_in_seconds
        .ok_or_else(|| ApiError::invalid_request("Session lifetime is required"))?;
    let issued = state
        .store
        .create_operator(
            scope,
            &input.name,
            input.role,
            expires_in_seconds,
            audit_actor(authorization),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok((
        StatusCode::CREATED,
        [("cache-control".into(), "no-store".into())],
        Json(json!({
            "operator": {
                "id": issued.operator_id,
                "name": input.name.trim(),
                "role": input.role,
                "organization_id": scope.organization_id,
                "project_id": scope.project_id,
                "revoked": false
            },
            "session": issued.session,
            "token": issued.token
        })),
    ))
}

pub async fn operator_sessions(
    State(state): State<AppState>,
    Path(operator_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize_operator_management(&state, &headers, operator_id).await?;
    Ok(Json(json!({
        "data": state.store.operator_sessions(operator_id).await.map_err(ApiError::from_store)?
    })))
}

pub async fn create_operator_session(
    State(state): State<AppState>,
    Path(operator_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<OperatorSessionInput>,
) -> Result<(StatusCode, [(String, String); 1], Json<Value>), ApiError> {
    let authorization = authorize_operator_management(&state, &headers, operator_id).await?;
    let issued = state
        .store
        .create_operator_session(
            operator_id,
            input.expires_in_seconds,
            audit_actor(authorization),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok((
        StatusCode::CREATED,
        [("cache-control".into(), "no-store".into())],
        Json(json!({"session": issued.session, "token": issued.token})),
    ))
}

pub async fn revoke_operator_session(
    State(state): State<AppState>,
    Path((operator_id, session_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let authorization = authorize_operator_management(&state, &headers, operator_id).await?;
    state
        .store
        .revoke_operator_session(operator_id, session_id, audit_actor(authorization))
        .await
        .map_err(ApiError::from_store)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn revoke_operator(
    State(state): State<AppState>,
    Path(operator_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let authorization = authorize_operator_management(&state, &headers, operator_id).await?;
    state
        .store
        .revoke_operator(operator_id, audit_actor(authorization))
        .await
        .map_err(ApiError::from_store)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyListStatus {
    Active,
    Inactive,
}

#[derive(Deserialize, Default)]
pub struct KeyListQuery {
    pub(crate) after: Option<Uuid>,
    pub(crate) limit: Option<u16>,
    pub(crate) reveal: Option<bool>,
    pub(crate) status: Option<KeyListStatus>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayActivityQuery {
    #[serde(default)]
    pending_settlement: bool,
    q: Option<String>,
    operation_id: Option<Uuid>,
    http_status: Option<String>,
    sort: Option<String>,
    limit: Option<u16>,
    after: Option<Uuid>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    model_alias: Option<String>,
    key_id: Option<Uuid>,
    status: Option<String>,
    incident: Option<String>,
    outcome: Option<String>,
}

pub(super) fn gateway_activity_filter(
    query: &GatewayActivityQuery,
) -> Result<niu_storage::GatewayActivityFilter, ApiError> {
    if matches!((query.from_ms, query.to_ms), (Some(from), Some(to)) if from >= to) {
        return Err(ApiError::invalid_request(
            "from_ms must be earlier than to_ms",
        ));
    }
    const MIN_TIMESTAMP_MS: i64 = -62_135_596_800_000;
    const MAX_TIMESTAMP_MS: i64 = 253_402_300_799_999;
    if query
        .from_ms
        .is_some_and(|time| !(MIN_TIMESTAMP_MS..=MAX_TIMESTAMP_MS).contains(&time))
        || query
            .to_ms
            .is_some_and(|time| !(MIN_TIMESTAMP_MS..=MAX_TIMESTAMP_MS).contains(&time))
    {
        return Err(ApiError::invalid_request(
            "Date filters must be valid Unix epoch milliseconds",
        ));
    }
    if query
        .model_alias
        .as_ref()
        .is_some_and(|alias| alias.is_empty() || alias.len() > 200)
    {
        return Err(ApiError::invalid_request(
            "model_alias must contain 1 to 200 bytes",
        ));
    }
    if query.status.as_deref().is_some_and(|status| {
        !matches!(
            status,
            "not_sent"
                | "may_have_executed"
                | "confirmed_completed"
                | "confirmed_not_executed"
                | "output_withheld"
                | "delivery_failed"
                | "recorded_failure"
        )
    }) {
        return Err(ApiError::invalid_request("Unsupported request status"));
    }
    let sort = match query.sort.as_deref().unwrap_or("time_desc") {
        "time_desc" => niu_storage::GatewayActivitySort::Newest,
        "time_asc" => niu_storage::GatewayActivitySort::Oldest,
        "latency_desc" => niu_storage::GatewayActivitySort::Latency,
        "input_desc" => niu_storage::GatewayActivitySort::InputTokens,
        "output_desc" => niu_storage::GatewayActivitySort::OutputTokens,
        _ => return Err(ApiError::invalid_request("Unsupported request sort")),
    };
    let delivery_status = match query.http_status.as_deref() {
        None => None,
        Some("unknown") => Some(niu_storage::GatewayDeliveryFilter::Unknown),
        Some(value) if value.len() == 3 && value.bytes().all(|c| c.is_ascii_digit()) => {
            let code = value
                .parse::<i32>()
                .map_err(|_| ApiError::invalid_request("Unsupported HTTP status"))?;
            if !(100..=599).contains(&code) {
                return Err(ApiError::invalid_request(
                    "HTTP status must be 100 to 599 or unknown",
                ));
            }
            Some(niu_storage::GatewayDeliveryFilter::HttpStatus(code))
        }
        Some(_) => {
            return Err(ApiError::invalid_request(
                "HTTP status must be 100 to 599 or unknown",
            ));
        }
    };
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if search
        .is_some_and(|value| value.chars().count() > 128 || value.chars().any(char::is_control))
    {
        return Err(ApiError::invalid_request(
            "Search must contain at most 128 characters and no control characters",
        ));
    }
    let mut incident_references: Vec<String> = Vec::new();
    if let Some(raw) = query.incident.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        for part in raw.split(',') {
            let value = part.trim();
            let valid = value
                .strip_prefix("incident-")
                .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
            if !valid || incident_references.len() >= 20 {
                return Err(ApiError::invalid_request(
                    "Invalid incident reference filter",
                ));
            }
            if !incident_references.iter().any(|existing| existing == value) {
                incident_references.push(value.to_owned());
            }
        }
    }
    let incomplete_only = match query.outcome.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => false,
        Some("incomplete") => true,
        Some(_) => {
            return Err(ApiError::invalid_request(
                "Unsupported request outcome filter",
            ));
        }
    };
    Ok(niu_storage::GatewayActivityFilter {
        pending_settlement: query.pending_settlement,
        search: search.map(str::to_owned),
        operation_id: query.operation_id,
        sort,
        delivery_status,
        from_ms: query.from_ms,
        to_ms: query.to_ms,
        model_alias: query.model_alias.clone(),
        api_key_id: query.key_id,
        execution: query.status.clone(),
        task_id: None,
        incident_references,
        incomplete_only,
    })
}

/// Read the request metadata that the gateway records automatically. Bodies,
/// prompts and model responses are never included.
/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/requests/{attempt}",
///   "method": "get",
///   "operation": {
///     "operationId": "getGatewayRequest",
///     "summary": "Read a recorded gateway request",
///     "description": "Scoped workspace read access required. Accepts a durable run reference or a legacy attempt UUID. Returns persisted metadata, usage, timing, safe failure classification and customer charges without prompts, response bodies or Provider procurement costs. Missing or foreign attempts return 404. Unknown values remain null. Legacy correlation fields are opaque metadata. Does not contact the upstream service or change billing. Reporting reads use a one-second database lock timeout and a five-second timeout per SQL statement. Timeout returns a sanitized 503 error, never partial results; these are not whole-request deadlines.",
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
///         "name": "attempt",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "description": "Durable run reference or legacy attempt UUID"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Saved request metadata. Cache-Control: no-store.",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "$ref": "#/components/schemas/GatewayRequestMetadata"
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
///         "description": "Workspace read permission denied"
///       },
///       "404": {
///         "description": "Workspace or request unavailable in this scope"
///       }
///     }
///   },
///   "schemas": {
///     "GatewayRequestMetadata": {
///       "type": "object",
///       "required": [
///         "attempt_id",
///         "reference",
///         "operation_id",
///         "api_key_id",
///         "key_name",
///         "task_id",
///         "provider_model",
///         "output_guardrail_outcome",
///         "customer_charge_currency",
///         "task_evidence",
///         "request_kind",
///         "model",
///         "created_at",
///         "execution",
///         "usage_confidence",
///         "customer_charge_status",
///         "dispatched_at",
///         "completed_at",
///         "duration_ms",
///         "prompt_tokens",
///         "completion_tokens",
///         "cache_write_input_tokens",
///         "cached_input_tokens",
///         "reasoning_output_tokens",
///         "customer_charge_nanos",
///         "timing",
///         "failure",
///         "finish_reasons"
///       ],
///       "properties": {
///         "reference": {
///           "type": "string",
///           "description": "Stable public run reference for customer-facing links"
///         },
///         "attempt_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "operation_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "retry": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Durable bounded retry policy and chain position; null for requests outside this policy. Internal correlation identifiers must not be displayed in product UI.",
///           "properties": {
///             "ordinal": {
///               "type": "integer",
///               "minimum": 1,
///               "maximum": 2
///             },
///             "predecessor_attempt_id": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "format": "uuid"
///             },
///             "maximum_attempts": {
///               "type": "integer",
///               "const": 2
///             },
///             "policy_revision": {
///               "type": "string"
///             }
///           },
///           "required": [
///             "ordinal",
///             "predecessor_attempt_id",
///             "maximum_attempts",
///             "policy_revision"
///           ]
///         },
///         "api_key_id": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "uuid"
///         },
///         "key_name": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "invocation_source": {
///           "type": "string",
///           "enum": [
///             "api_key",
///             "workspace_session",
///             "unattributed"
///           ],
///           "description": "Server-derived invocation origin without exposing internal session or operator identifiers."
///         },
///         "task_id": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "provider_model": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "output_guardrail_outcome": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "customer_charge_currency": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "task_evidence": {
///           "description": "Legacy optional correlation metadata; not request content or a complete agent trace."
///         },
///         "request_kind": {
///           "type": "string"
///         },
///         "model": {
///           "type": "string"
///         },
///         "created_at": {
///           "type": "string"
///         },
///         "execution": {
///           "type": "string"
///         },
///         "usage_confidence": {
///           "type": "string"
///         },
///         "customer_charge_status": {
///           "type": "string"
///         },
///         "dispatched_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "completed_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "duration_ms": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "description": "Legacy dispatch-to-completion interval, not complete gateway latency. Null when completion was first confirmed by supplemental reconciliation; confirmation delay is not generation latency. Use timing for independently observed delivery measurements."
///         },
///         "prompt_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "completion_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "cache_write_input_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "cached_input_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "reasoning_output_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "customer_charge_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Customer retail charge only. Null is unknown or absent, never an upstream expense fallback."
///         },
///         "customer_charge_breakdown": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Authoritative customer-only settlement breakdown derived from the immutable customer tariff revision pinned to this attempt.",
///           "required": [
///             "currency",
///             "total_nanos",
///             "lines",
///             "cached_prompt_rate_separate"
///           ],
///           "properties": {
///             "currency": {
///               "type": "string",
///               "pattern": "^[A-Z]{3}$"
///             },
///             "total_nanos": {
///               "type": "string",
///               "pattern": "^-?[0-9]+$"
///             },
///             "cached_prompt_tokens_included_in_input": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "cached_prompt_rate_separate": {
///               "type": "boolean"
///             },
///             "context_tier_minimum_input_tokens": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "request_fee_nanos": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "minimum_charge_nanos": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "lines": {
///               "type": "array",
///               "items": {
///                 "type": "object",
///                 "required": [
///                   "kind",
///                   "amount_nanos"
///                 ],
///                 "properties": {
///                   "kind": {
///                     "type": "string",
///                     "enum": [
///                       "input",
///                       "cached_input",
///                       "cache_write_input",
///                       "output",
///                       "reasoning_output",
///                       "request_fee",
///                       "minimum_adjustment",
///                       "adjustment"
///                     ]
///                   },
///                   "tokens": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   },
///                   "rate_per_million_nanos": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   },
///                   "amount_nanos": {
///                     "type": "string",
///                     "pattern": "^-?[0-9]+$"
///                   },
///                   "cached_tokens_included_at_same_rate": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   }
///                 }
///               }
///             }
///           }
///         },
///         "outstanding_hold_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Unreleased customer balance hold for this attempt strictly from recorded balance reservations."
///         },
///         "outstanding_hold_currency": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "description": "ISO currency code associated with the recorded balance hold or account."
///         },
///         "subsequent_success_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time",
///           "description": "Latest confirmed-completed request timestamp in this workspace for the same model after this incomplete attempt."
///         },
///         "customer_unit_charge": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "required": [
///             "definition_revision",
///             "name",
///             "display_precision",
///             "atoms_per_unit",
///             "charged_atoms",
///             "restored_atoms",
///             "net_atoms"
///           ],
///           "properties": {
///             "definition_revision": {
///               "type": "string",
///               "pattern": "^[1-9][0-9]*$"
///             },
///             "name": {
///               "type": "string"
///             },
///             "display_precision": {
///               "type": "integer",
///               "minimum": 0,
///               "maximum": 9
///             },
///             "atoms_per_unit": {
///               "type": "string",
///               "const": "1000000000"
///             },
///             "charged_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "restored_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "net_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             }
///           }
///         },
///         "timing": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "required": [
///             "dispatch_ms",
///             "headers_ms",
///             "first_output_ms",
///             "http_status",
///             "total_ms",
///             "complete"
///           ],
///           "properties": {
///             "dispatch_ms": {
///               "type": [
///                 "integer",
///                 "null"
///               ]
///             },
///             "headers_ms": {
///               "type": [
///                 "integer",
///                 "null"
///               ]
///             },
///             "first_output_ms": {
///               "type": [
///                 "integer",
///                 "null"
///               ]
///             },
///             "http_status": {
///               "type": [
///                 "integer",
///                 "null"
///               ]
///             },
///             "total_ms": {
///               "type": "integer"
///             },
///             "complete": {
///               "type": "boolean"
///             }
///           }
///         },
///         "admission_denial": {
///           "description": "Recorded Gateway request-rate rejection for a retained unsent attempt. Null includes historical records and unavailable diagnostics. The captured requested key name is provenance, not dispatch or billing authority. This is independent of upstream failure evidence.",
///           "oneOf": [
///             {
///               "type": "null"
///             },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "kind",
///                 "http_status",
///                 "requested_key_name",
///                 "key_name_source",
///                 "recorded_at"
///               ],
///               "properties": {
///                 "kind": {
///                   "type": "string",
///                   "enum": [
///                     "key_request_rate_disabled",
///                     "key_request_rate_exceeded"
///                   ]
///                 },
///                 "http_status": {
///                   "type": "integer",
///                   "enum": [
///                     429
///                   ],
///                   "description": "Gateway admission HTTP status, never an upstream status."
///                 },
///                 "requested_key_name": {
///                   "type": "string",
///                   "description": "Name captured from the authorized key at admission; never inferred from current configuration."
///                 },
///                 "key_name_source": {
///                   "type": "string",
///                   "enum": [
///                     "captured_at_admission"
///                   ]
///                 },
///                 "recorded_at": {
///                   "type": "string",
///                   "format": "date-time"
///                 }
///               }
///             }
///           ]
///         },
///         "failure": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "required": [
///             "kind",
///             "upstream_http_status"
///           ],
///           "properties": {
///             "kind": {
///               "type": "string"
///             },
///             "upstream_http_status": {
///               "type": [
///                 "integer",
///                 "null"
///               ]
///             },
///             "transport_phase": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "enum": [
///                 "connection",
///                 "request",
///                 null
///               ],
///               "description": "Observed transport stage, not execution certainty. Connection does not distinguish DNS/TCP/TLS; historical unknown stays null."
///             }
///           }
///         },
///         "finish_reasons": {
///           "type": [
///             "array",
///             "null"
///           ],
///           "items": {
///             "type": "object",
///             "required": [
///               "index",
///               "reason"
///             ],
///             "properties": {
///               "index": {
///                 "type": "integer"
///               },
///               "reason": {
///                 "type": "string"
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn gateway_request(
    State(state): State<AppState>,
    crate::web::workspace_path::WorkspacePath((organization_id, project_id, attempt)): crate::web::workspace_path::WorkspacePath<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<([(&'static str, &'static str); 1], Json<Value>), ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Read,
        organization_id,
        project_id,
    )
    .await?;
    let attempt = match Uuid::parse_str(&attempt) {
        Ok(id) => id,
        Err(_) => state
            .store
            .request_id_by_reference(
                TenantScope {
                    organization_id,
                    project_id,
                },
                &attempt,
            )
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(ApiError::not_found)?,
    };
    let data = state
        .store
        .gateway_request(
            TenantScope {
                organization_id,
                project_id,
            },
            attempt,
        )
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(([("cache-control", "no-store")], Json(json!({"data": data}))))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/requests",
///   "method": "get",
///   "operation": {
///     "operationId": "listProjectGatewayActivity",
///     "summary": "Read automatically retained gateway request activity",
///     "description": "Returns metadata for model attempts admitted by Niu, newest first by default, with the requested sort applied to the whole range. Request and response bodies, prompts and completions are not included. Pages are bounded to at most 100 entries. Pass the previous response's next_cursor as after to read older matching entries; traversal is a live view, not a cross-page snapshot. Optional filters apply to the whole workspace scope. summary totals cover the selected filters independent of page. Rows and summary in one response share a database snapshot. Reporting reads use a one-second database lock timeout and a five-second timeout per SQL statement. Timeout returns a sanitized 503 error, never partial results; these are not whole-request deadlines. An absent task_id means the caller did not supply X-Niu-Task-ID. Missing usage remains unknown. All workspace responses exclude Provider expenses and platform margins, including for installation administrators. Customer-facing charges and nullable observed request phase timing are included.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "q",
///         "in": "query",
///         "description": "Case-insensitive search of model identifiers, request reference, API key name, or delivery HTTP status across the filtered range. Spaces match hyphens and underscores in model identifiers.",
///         "schema": {
///           "type": "string",
///           "maxLength": 128
///         }
///       },
///       {
///         "name": "http_status",
///         "in": "query",
///         "description": "Recorded delivery HTTP status, or unknown when absent; independent of Provider execution.",
///         "schema": {
///           "type": "string",
///           "pattern": "^(unknown|[1-5][0-9]{2})$"
///         }
///       },
///       {
///         "name": "sort",
///         "in": "query",
///         "description": "Full-range order. Known latency/token values precede unknown values; time and ID break ties. Live traversal is not a cross-page snapshot.",
///         "schema": {
///           "type": "string",
///           "enum": [
///             "time_desc",
///             "time_asc",
///             "latency_desc",
///             "input_desc",
///             "output_desc"
///           ],
///           "default": "time_desc"
///         }
///       },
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
///         "description": "Exclusive cursor from the previous page's next_cursor; continue strictly after this attempt in the same sort order; preserve sort and filters across pages.",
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
///           "maximum": 100,
///           "default": 50
///         }
///       },
///       {
///         "name": "from_ms",
///         "in": "query",
///         "description": "Inclusive creation-time lower bound as Unix epoch milliseconds.",
///         "schema": {
///           "type": "integer",
///           "format": "int64"
///         }
///       },
///       {
///         "name": "to_ms",
///         "in": "query",
///         "description": "Exclusive creation-time upper bound as Unix epoch milliseconds.",
///         "schema": {
///           "type": "integer",
///           "format": "int64"
///         }
///       },
///       {
///         "name": "model_alias",
///         "in": "query",
///         "description": "Exact public model alias filter.",
///         "schema": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200
///         }
///       },
///       {
///         "name": "pending_settlement",
///         "in": "query",
///         "description": "Restrict requests and summary to pending customer settlement before pagination.",
///         "schema": { "type": "boolean", "default": false }
///       },
///       {
///         "name": "operation_id",
///         "in": "query",
///         "description": "Restrict attempts and summaries to one operation within the authorized workspace. Unknown or foreign operations yield an empty result; this does not authorize cross-workspace reads.",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "key_id",
///         "in": "query",
///         "description": "Workspace API key ID filter. Matches the dispatched key or a captured requested key in saved admission-denial evidence while the attempt remains unsent. Does not change billing attribution. Key names and IDs are visible only within the authorized workspace.",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "incident",
///         "in": "query",
///         "description": "Restrict requests and summary to incomplete operations linked to one or more comma-separated workspace-local opaque incident references (incident-<32hex>, up to 20). Transparently recovered operations are excluded.",
///         "schema": {
///           "type": "string",
///           "pattern": "^incident-[0-9a-f]{32}(,incident-[0-9a-f]{32}){0,19}$"
///         }
///       },
///       {
///         "name": "outcome",
///         "in": "query",
///         "description": "Filter by final operation outcome; 'incomplete' returns operations that did not reach confirmed_completed.",
///         "schema": {
///           "type": "string",
///           "enum": [
///             "incomplete"
///           ]
///         }
///       },
///       {
///         "name": "status",
///         "in": "query",
///         "description": "Exact gateway execution state, or output_withheld for recorded blocked/indeterminate output inspection. delivery_failed selects recorded HTTP errors (400–599). recorded_failure selects persisted upstream failure observations, including errors delivered inside HTTP 200 streams, and saved Gateway admission denials while the attempt remains unsent. Missing failure observations are not inferred from execution uncertainty. Completion at the Provider does not establish successful response delivery.",
///         "schema": {
///           "type": "string",
///           "enum": [
///             "not_sent",
///             "may_have_executed",
///             "confirmed_completed",
///             "confirmed_not_executed",
///             "output_withheld",
///             "delivery_failed",
///             "recorded_failure"
///           ]
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Gateway activity wrapped in data, nullable next_cursor, and summary. Each entry includes attempt_id, operation_id, optional workspace api_key_id/key_name and task_id, an optional summary of the latest supplemental execution record for that task, public model alias and nullable provider-reported model, creation/dispatch/completion times, duration_ms, execution status, usage confidence, nullable prompt/completion token counts, and nullable customer charge currency/amount/status and request phase timing. Integer quantities and amounts are decimal strings. Pages follow the requested sort; next_cursor is the last attempt_id when further matching entries remain. summary covers all rows matching the filters, not only the current page.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_cursor",
///                 "summary"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/GatewayActivity"
///                   }
///                 },
///                 "next_cursor": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 },
///                 "summary": {
///                   "type": "object",
///                   "required": [
///                     "request_count",
///                     "usage_count",
///                     "prompt_tokens",
///                     "completion_tokens",
///                     "timing_count",
///                     "average_duration_ms"
///                   ],
///                   "properties": {
///                     "request_count": {
///                       "type": "integer",
///                       "format": "int64"
///                     },
///                     "usage_count": {
///                       "type": "integer",
///                       "format": "int64"
///                     },
///                     "prompt_tokens": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$"
///                     },
///                     "completion_tokens": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$"
///                     },
///                     "timing_count": {
///                       "type": "integer",
///                       "format": "int64"
///                     },
///                     "average_duration_ms": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0,
///                       "description": "Rounded mean of completed gateway request totals over all matching requests. Interrupted phase measurements are excluded. Historical rows without phase timing are excluded because their dispatch interval uses a different boundary. No eligible samples returns null."
///                     },
///                     "unresolved_customer_charge_count": {
///                       "type": "integer",
///                       "minimum": 0
///                     },
///                     "unpriced_request_count": {
///                       "type": "integer",
///                       "minimum": 0
///                     },
///                     "owner_funded_request_count": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "description": "Dispatched requests using the account owner’s API credential without a Niu customer debit."
///                     },
///                     "delivery_statuses": {
///                       "type": "array",
///                       "description": "Counts by recorded delivery HTTP status across all matching requests in the summary snapshot. Null means unknown, not successful or failed.",
///                       "items": {
///                         "type": "object",
///                         "required": [
///                           "http_status",
///                           "request_count"
///                         ],
///                         "properties": {
///                           "http_status": {
///                             "type": [
///                               "integer",
///                               "null"
///                             ],
///                             "minimum": 100,
///                             "maximum": 599
///                           },
///                           "request_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     },
///                     "customer_charges": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": [
///                           "currency",
///                           "amount_nanos",
///                           "charged_requests"
///                         ],
///                         "properties": {
///                           "currency": {
///                             "type": "string",
///                             "pattern": "^[A-Z]{3}$"
///                           },
///                           "amount_nanos": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "charged_requests": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     },
///                     "customer_unit_charges": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "definition_revision",
///                           "name",
///                           "display_precision",
///                           "atoms_per_unit",
///                           "charged_atoms",
///                           "restored_atoms",
///                           "net_atoms",
///                           "charged_requests"
///                         ],
///                         "properties": {
///                           "definition_revision": {
///                             "type": "string",
///                             "pattern": "^[1-9][0-9]*$"
///                           },
///                           "name": {
///                             "type": "string"
///                           },
///                           "display_precision": {
///                             "type": "integer",
///                             "minimum": 0,
///                             "maximum": 9
///                           },
///                           "atoms_per_unit": {
///                             "type": "string",
///                             "const": "1000000000"
///                           },
///                           "charged_atoms": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "restored_atoms": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "net_atoms": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "charged_requests": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     },
///                     "unit_charges_by_model": {
///                       "type": "array",
///                       "items": {
///                         "type": "object"
///                       }
///                     },
///                     "unit_charges_by_key": {
///                       "type": "array",
///                       "items": {
///                         "type": "object"
///                       }
///                     },
///                     "usage_by_model": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "model_alias",
///                           "request_count",
///                           "usage_count",
///                           "prompt_tokens",
///                           "completion_tokens",
///                           "unknown_usage_count"
///                         ],
///                         "properties": {
///                           "model_alias": {
///                             "type": "string"
///                           },
///                           "request_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           },
///                           "usage_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           },
///                           "prompt_tokens": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "completion_tokens": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "unknown_usage_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     },
///                     "charges_by_model": {
///                       "type": "array",
///                       "items": {
///                         "allOf": [
///                           {
///                             "type": "object",
///                             "description": "Full-range customer ledger totals grouped separately by currency; missing amounts stay null. Coverage counts partition each row's requests. Provider expenses are excluded.",
///                             "required": [
///                               "currency",
///                               "amount_nanos",
///                               "request_count",
///                               "charged_requests",
///                               "unresolved_requests",
///                               "unpriced_requests",
///                               "not_charged_requests"
///                             ],
///                             "properties": {
///                               "currency": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ],
///                                 "pattern": "^[A-Z]{3}$"
///                               },
///                               "amount_nanos": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ],
///                                 "pattern": "^[0-9]+$"
///                               },
///                               "request_count": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "charged_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "unresolved_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "unpriced_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "not_charged_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               }
///                             }
///                           },
///                           {
///                             "type": "object",
///                             "required": [
///                               "model_alias"
///                             ],
///                             "properties": {
///                               "model_alias": {
///                                 "type": "string"
///                               }
///                             }
///                           }
///                         ]
///                       }
///                     },
///                     "charges_by_key": {
///                       "type": "array",
///                       "items": {
///                         "allOf": [
///                           {
///                             "type": "object",
///                             "description": "Full-range customer ledger totals grouped separately by currency; missing amounts stay null. Coverage counts partition each row's requests. Provider expenses are excluded.",
///                             "required": [
///                               "currency",
///                               "amount_nanos",
///                               "request_count",
///                               "charged_requests",
///                               "unresolved_requests",
///                               "unpriced_requests",
///                               "not_charged_requests"
///                             ],
///                             "properties": {
///                               "currency": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ],
///                                 "pattern": "^[A-Z]{3}$"
///                               },
///                               "amount_nanos": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ],
///                                 "pattern": "^[0-9]+$"
///                               },
///                               "request_count": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "charged_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "unresolved_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "unpriced_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               },
///                               "not_charged_requests": {
///                                 "type": "integer",
///                                 "minimum": 0
///                               }
///                             }
///                           },
///                           {
///                             "type": "object",
///                             "required": [
///                               "api_key_id",
///                               "key_name"
///                             ],
///                             "properties": {
///                               "api_key_id": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ],
///                                 "format": "uuid"
///                               },
///                               "key_name": {
///                                 "type": [
///                                   "string",
///                                   "null"
///                                 ]
///                               }
///                             }
///                           }
///                         ]
///                       }
///                     },
///                     "usage_by_key": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "api_key_id",
///                           "key_name",
///                           "request_count",
///                           "usage_count",
///                           "prompt_tokens",
///                           "completion_tokens",
///                           "unknown_usage_count"
///                         ],
///                         "properties": {
///                           "api_key_id": {
///                             "type": [
///                               "string",
///                               "null"
///                             ],
///                             "format": "uuid"
///                           },
///                           "key_name": {
///                             "type": [
///                               "string",
///                               "null"
///                             ]
///                           },
///                           "request_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           },
///                           "usage_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           },
///                           "prompt_tokens": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "completion_tokens": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "unknown_usage_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     },
///                     "latency_percentiles": {
///                       "type": "object",
///                       "description": "Discrete percentiles of completed gateway body-consumption durations across the filtered range, independent of pagination. Incomplete or missing measurements are excluded. This is not client receipt time or upstream-only generation time.",
///                       "required": [
///                         "boundary",
///                         "sample_count",
///                         "p50_ms",
///                         "p95_ms",
///                         "p99_ms"
///                       ],
///                       "properties": {
///                         "boundary": {
///                           "type": "string",
///                           "const": "gateway_body_ms"
///                         },
///                         "sample_count": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "p50_ms": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         },
///                         "p95_ms": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         },
///                         "p99_ms": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         }
///                       }
///                     },
///                     "token_categories": {
///                       "type": "object",
///                       "description": "Explicitly reported token subsets over the full filtered snapshot. Sums cover reported requests only; null means no observations. Missing category data is never inferred as zero, and no category-specific billing rate is implied.",
///                       "required": [
///                         "cache_write_input_tokens",
///                         "cached_input_tokens",
///                         "cache_write_input_requests",
///                         "cached_input_requests",
///                         "cache_write_input_unknown_requests",
///                         "cached_input_unknown_requests",
///                         "reasoning_output_tokens",
///                         "reasoning_output_requests",
///                         "reasoning_output_unknown_requests"
///                       ],
///                       "properties": {
///                         "cache_write_input_tokens": {
///                           "type": [
///                             "string",
///                             "null"
///                           ],
///                           "pattern": "^[0-9]+$"
///                         },
///                         "cached_input_tokens": {
///                           "type": [
///                             "string",
///                             "null"
///                           ],
///                           "pattern": "^[0-9]+$"
///                         },
///                         "cache_write_input_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "cached_input_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "cache_write_input_unknown_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "cached_input_unknown_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "reasoning_output_tokens": {
///                           "type": [
///                             "string",
///                             "null"
///                           ],
///                           "pattern": "^[0-9]+$"
///                         },
///                         "reasoning_output_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "reasoning_output_unknown_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         }
///                       }
///                     },
///                     "request_histogram": {
///                       "type": "array",
///                       "maxItems": 24,
///                       "description": "Nonempty time buckets over all filtered requests, independent of pagination. Buckets and other summary aggregates share one database snapshot. Empty ranges return an empty array.",
///                       "items": {
///                         "type": "object",
///                         "required": [
///                           "start_ms",
///                           "end_ms",
///                           "request_count"
///                         ],
///                         "properties": {
///                           "start_ms": {
///                             "type": "integer"
///                           },
///                           "end_ms": {
///                             "type": "integer"
///                           },
///                           "request_count": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         },
///         "headers": {
///           "Cache-Control": {
///             "description": "Request diagnostics must not be cached.",
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Administrator authentication required."
///       },
///       "400": {
///         "description": "Invalid path or query parameter."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "GatewayActivity": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "attempt_id",
///         "operation_id",
///         "api_key_id",
///         "key_name",
///         "task_evidence",
///         "model",
///         "provider_model",
///         "created_at",
///         "execution",
///         "output_guardrail_outcome",
///         "usage_confidence"
///       ],
///       "properties": {
///         "attempt_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "operation_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "retry": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Durable bounded retry policy and chain position; null for requests outside this policy. Internal correlation identifiers must not be displayed in product UI.",
///           "properties": {
///             "ordinal": {
///               "type": "integer",
///               "minimum": 1,
///               "maximum": 2
///             },
///             "predecessor_attempt_id": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "format": "uuid"
///             },
///             "maximum_attempts": {
///               "type": "integer",
///               "const": 2
///             },
///             "policy_revision": {
///               "type": "string"
///             }
///           },
///           "required": [
///             "ordinal",
///             "predecessor_attempt_id",
///             "maximum_attempts",
///             "policy_revision"
///           ]
///         },
///         "api_key_id": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "uuid"
///         },
///         "key_name": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "invocation_source": {
///           "type": "string",
///           "enum": [
///             "api_key",
///             "workspace_session",
///             "unattributed"
///           ],
///           "description": "Server-derived invocation origin without exposing internal session or operator identifiers."
///         },
///         "task_id": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 200
///         },
///         "task_evidence": {
///           "oneOf": [
///             {
///               "type": "null"
///             },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "execution_id",
///                 "source",
///                 "record_id",
///                 "coverage",
///                 "outcomes"
///               ],
///               "properties": {
///                 "execution_id": {
///                   "type": "string",
///                   "format": "uuid",
///                   "description": "Historical correlation reference; external execution imports are no longer supported."
///                 },
///                 "source": {
///                   "type": "string"
///                 },
///                 "record_id": {
///                   "type": "string"
///                 },
///                 "coverage": {
///                   "type": "string",
///                   "enum": [
///                     "complete",
///                     "partial",
///                     "unknown"
///                   ]
///                 },
///                 "outcomes": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "authority",
///                       "result"
///                     ],
///                     "properties": {
///                       "authority": {
///                         "type": "string",
///                         "enum": [
///                           "agent_claim",
///                           "deterministic_validator",
///                           "human_acceptance"
///                         ]
///                       },
///                       "result": {
///                         "type": "string",
///                         "enum": [
///                           "accepted",
///                           "rejected",
///                           "inconclusive"
///                         ]
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           ]
///         },
///         "model": {
///           "type": "string",
///           "description": "Public model alias requested through Niu."
///         },
///         "request_kind": {
///           "type": "string",
///           "enum": [
///             "video",
///             "inference"
///           ],
///           "description": "Durable video recovery-route identity; model names and pricing alone do not establish video kind."
///         },
///         "provider_model": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "description": "Provider-reported model identity when explicitly returned, including identity-validated video query responses. Missing video model fields remain unknown and are never filled from configured route mappings. It is distinct from the public model alias."
///         },
///         "created_at": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "dispatched_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "completed_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "duration_ms": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 0,
///           "description": "Legacy dispatch-to-completion attempt interval. Null when completion was first confirmed by supplemental reconciliation; confirmation delay is not generation latency. Prefer timing.total_ms when timing.complete is true for the full measured gateway request interval; interrupted timing must not be treated as completed latency."
///         },
///         "execution": {
///           "type": "string"
///         },
///         "output_guardrail_outcome": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "enum": [
///             "allowed",
///             "redacted",
///             "blocked",
///             "indeterminate",
///             null
///           ],
///           "description": "Immutable recorded output inspection. Null means no recorded outcome, not successful delivery or content protection. Blocked/indeterminate output is withheld without cancelling incurred usage or customer charges."
///         },
///         "usage_confidence": {
///           "type": "string"
///         },
///         "prompt_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "completion_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "cache_write_input_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Explicitly reported subset of prompt tokens. Null means unknown."
///         },
///         "cached_input_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Explicitly reported subset of prompt tokens. Null means unknown."
///         },
///         "reasoning_output_tokens": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Explicitly reported subset of completion tokens. Null means unknown."
///         },
///         "admission_denial": {
///           "description": "Recorded Gateway request-rate rejection for a retained unsent attempt. Null includes historical records and unavailable diagnostics. The captured requested key name is provenance, not dispatch or billing authority. This is independent of upstream failure evidence.",
///           "oneOf": [
///             {
///               "type": "null"
///             },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "kind",
///                 "http_status",
///                 "requested_key_name",
///                 "key_name_source",
///                 "recorded_at"
///               ],
///               "properties": {
///                 "kind": {
///                   "type": "string",
///                   "enum": [
///                     "key_request_rate_disabled",
///                     "key_request_rate_exceeded"
///                   ]
///                 },
///                 "http_status": {
///                   "type": "integer",
///                   "enum": [
///                     429
///                   ],
///                   "description": "Gateway admission HTTP status, never an upstream status."
///                 },
///                 "requested_key_name": {
///                   "type": "string",
///                   "description": "Name captured from the authorized key at admission; never inferred from current configuration."
///                 },
///                 "key_name_source": {
///                   "type": "string",
///                   "enum": [
///                     "captured_at_admission"
///                   ]
///                 },
///                 "recorded_at": {
///                   "type": "string",
///                   "format": "date-time"
///                 }
///               }
///             }
///           ]
///         },
///         "failure": {
///           "oneOf": [
///             {
///               "type": "null"
///             },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "kind",
///                 "upstream_http_status"
///               ],
///               "properties": {
///                 "kind": {
///                   "type": "string",
///                   "enum": [
///                     "upstream_http_error",
///                     "upstream_region_unavailable",
///                     "upstream_account_restricted",
///                     "upstream_timeout",
///                     "upstream_connection_error",
///                     "upstream_transport_error",
///                     "upstream_invalid_response",
///                     "response_stream_cancelled"
///                   ],
///                   "description": "response_stream_cancelled means the response body was dropped before terminal or explicit upstream failure handling. It does not identify who cancelled delivery or prove upstream nonexecution."
///                 },
///                 "upstream_http_status": {
///                   "type": [
///                     "integer",
///                     "null"
///                   ],
///                   "minimum": 100,
///                   "maximum": 599,
///                   "description": "Recorded upstream non-success status. Null for transport, invalid-response or response-cancellation classifications. This is independent of the HTTP status delivered by Niu."
///                 },
///                 "transport_phase": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "enum": [
///                     "connection",
///                     "request",
///                     null
///                   ],
///                   "description": "Observed transport stage, not execution certainty. Connection does not distinguish DNS/TCP/TLS; historical unknown stays null."
///                 }
///               }
///             }
///           ],
///           "description": "Content-free immutable upstream or delivery diagnosis, independent of payload retention. Null means no recorded classification, not a successful request. Does not establish execution, usage or billing certainty."
///         },
///         "finish_reasons": {
///           "type": [
///             "array",
///             "null"
///           ],
///           "description": "Explicit allowlisted terminal observations, independent of payload retention. Chat indexes identify choices. For nonstreaming Responses interruptions, index zero identifies the whole response; max_output_tokens maps to length and content_filter maps to content_filter. Completed Responses status alone supplies no stop reason. Null means unknown; finish reasons do not establish task success or customer delivery.",
///           "minItems": 1,
///           "maxItems": 128,
///           "items": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "index",
///               "reason"
///             ],
///             "properties": {
///               "index": {
///                 "type": "integer",
///                 "minimum": 0,
///                 "maximum": 4294967295
///               },
///               "reason": {
///                 "type": "string",
///                 "enum": [
///                   "stop",
///                   "length",
///                   "tool_calls",
///                   "content_filter",
///                   "function_call"
///                 ]
///               }
///             }
///           }
///         },
///         "customer_charge_currency": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[A-Z]{3}$"
///         },
///         "customer_charge_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "customer_unit_charge": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "required": [
///             "definition_revision",
///             "name",
///             "display_precision",
///             "atoms_per_unit",
///             "charged_atoms",
///             "restored_atoms",
///             "net_atoms"
///           ],
///           "properties": {
///             "definition_revision": {
///               "type": "string",
///               "pattern": "^[1-9][0-9]*$"
///             },
///             "name": {
///               "type": "string"
///             },
///             "display_precision": {
///               "type": "integer",
///               "minimum": 0,
///               "maximum": 9
///             },
///             "atoms_per_unit": {
///               "type": "string",
///               "const": "1000000000"
///             },
///             "charged_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "restored_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "net_atoms": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             }
///           }
///         },
///         "customer_charge_status": {
///           "type": "string",
///           "enum": [
///             "charged",
///             "owner_funded",
///             "pending",
///             "unpriced",
///             "not_charged"
///           ]
///         },
///         "customer_charge_breakdown": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Authoritative customer-only settlement breakdown derived from the immutable customer tariff revision pinned to this attempt.",
///           "required": [
///             "currency",
///             "total_nanos",
///             "lines",
///             "cached_prompt_rate_separate"
///           ],
///           "properties": {
///             "currency": {
///               "type": "string",
///               "pattern": "^[A-Z]{3}$"
///             },
///             "total_nanos": {
///               "type": "string",
///               "pattern": "^-?[0-9]+$"
///             },
///             "cached_prompt_tokens_included_in_input": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "cached_prompt_rate_separate": {
///               "type": "boolean"
///             },
///             "context_tier_minimum_input_tokens": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "request_fee_nanos": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "minimum_charge_nanos": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "lines": {
///               "type": "array",
///               "items": {
///                 "type": "object",
///                 "required": [
///                   "kind",
///                   "amount_nanos"
///                 ],
///                 "properties": {
///                   "kind": {
///                     "type": "string",
///                     "enum": [
///                       "input",
///                       "cached_input",
///                       "cache_write_input",
///                       "output",
///                       "reasoning_output",
///                       "request_fee",
///                       "minimum_adjustment",
///                       "adjustment"
///                     ]
///                   },
///                   "tokens": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   },
///                   "rate_per_million_nanos": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   },
///                   "amount_nanos": {
///                     "type": "string",
///                     "pattern": "^-?[0-9]+$"
///                   },
///                   "cached_tokens_included_at_same_rate": {
///                     "type": "string",
///                     "pattern": "^[0-9]+$"
///                   }
///                 }
///               }
///             }
///           }
///         },
///         "timing": {
///           "oneOf": [
///             {
///               "type": "null"
///             },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "dispatch_ms",
///                 "headers_ms",
///                 "first_output_ms",
///                 "total_ms",
///                 "complete",
///                 "http_status"
///               ],
///               "description": "Monotonic millisecond offsets from gateway request handling. Missing observations stay null; values do not include client network delivery after body consumption. First output means a meaningful streamed Chat event, not a role, keepalive or usage event.",
///               "properties": {
///                 "dispatch_ms": {
///                   "type": [
///                     "integer",
///                     "null"
///                   ],
///                   "minimum": 0
///                 },
///                 "headers_ms": {
///                   "type": [
///                     "integer",
///                     "null"
///                   ],
///                   "minimum": 0
///                 },
///                 "first_output_ms": {
///                   "type": [
///                     "integer",
///                     "null"
///                   ],
///                   "minimum": 0
///                 },
///                 "total_ms": {
///                   "type": "integer",
///                   "minimum": 0
///                 },
///                 "complete": {
///                   "type": "boolean",
///                   "description": "The response body reached EOF without a stream error; not a claim of successful inference."
///                 },
///                 "http_status": {
///                   "type": [
///                     "integer",
///                     "null"
///                   ],
///                   "minimum": 100,
///                   "maximum": 599
///                 }
///               }
///             }
///           ]
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn gateway_activity(
    State(state): State<AppState>,
    crate::web::workspace_path::WorkspacePath((organization_id, project_id)): crate::web::workspace_path::WorkspacePath<(Uuid, Uuid)>,
    headers: HeaderMap,
    Query(query): Query<GatewayActivityQuery>,
) -> Result<([(&'static str, &'static str); 1], Json<Value>), ApiError> {
    authorize_project(
        &state,
        &headers,
        AdminPermission::Read,
        organization_id,
        project_id,
    )
    .await?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid_request("Limit must be between 1 and 100"));
    }
    let filter = gateway_activity_filter(&query)?;
    let scope = TenantScope {
        organization_id,
        project_id,
    };
    let (mut data, summary) = state
        .store
        .gateway_activity_page(scope, query.after, i64::from(limit) + 1, &filter)
        .await
        .map_err(ApiError::from_store)?;
    let has_more = data.len() > usize::from(limit);
    data.truncate(usize::from(limit));
    let next_cursor = has_more
        .then(|| data.last().map(|entry| entry.attempt_id))
        .flatten();
    let data = serde_json::to_value(data)
        .map_err(|_| ApiError::invalid_request("Activity serialization failed"))?;
    let summary = serde_json::to_value(summary)
        .map_err(|_| ApiError::invalid_request("Activity serialization failed"))?;
    Ok((
        [("cache-control", "no-store")],
        Json(json!({"data": data, "next_cursor": next_cursor, "summary": summary})),
    ))
}
