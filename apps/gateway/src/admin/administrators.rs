//! Platform administrator management: root administrators (and installation
//! credentials) manage delegated platform administrators and root authority.
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State, rejection::JsonRejection},
    http::HeaderMap,
};
use niu_storage::{AdminPermission, PlatformAdminActor, PlatformAdminLevel};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    error::ApiError,
    state::{AdminAuthorization, AppState},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantAdministratorInput {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    operator_id: Option<Uuid>,
    #[serde(default = "default_admin_level")]
    level: PlatformAdminLevel,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    current_password: Option<String>,
}

fn default_admin_level() -> PlatformAdminLevel {
    PlatformAdminLevel::PlatformAdmin
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdministratorUpdateLevel {
    PlatformAdmin,
    RootAdmin,
    None,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAdministratorInput {
    level: AdministratorUpdateLevel,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    current_password: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeAdministratorInput {
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    current_password: Option<String>,
}

async fn verify_root_confirmation(
    state: &AppState,
    headers: &HeaderMap,
    authorization: AdminAuthorization,
    current_password: Option<&str>,
) -> Result<PlatformAdminActor, ApiError> {
    if !authorization.can_manage_administrators() {
        return Err(ApiError::forbidden());
    }
    match authorization {
        AdminAuthorization::Installation => Ok(PlatformAdminActor::Installation),
        AdminAuthorization::Operator(principal) => {
            if let Some(runtime) = state.password_auth.as_deref() {
                runtime.check_origin(headers)?;
                let has_password = state
                    .store
                    .member_password_change_credential(principal.id)
                    .await
                    .map_err(ApiError::from_store)?
                    .is_some();
                if has_password {
                    let provided = current_password
                        .filter(|p| !p.is_empty())
                        .ok_or_else(ApiError::password_confirmation_failed)?;
                    runtime
                        .verify_operator_password(
                            &state.store,
                            principal.id,
                            provided,
                            "admin-manage",
                        )
                        .await?;
                }
            }
            Ok(PlatformAdminActor::RootAdmin(principal.id))
        }
    }
}

/// List current platform and root administrators along with recent grant/revoke history.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/administrators",
///   "method": "get",
///   "operation": {
///     "operationId": "listPlatformAdministrators",
///     "summary": "List platform and root administrators",
///     "description": "Platform administrators only. Returns active root and delegated platform administrators, recent grant/revoke audit events, and whether the current session may modify administrator assignments. Responses carry Cache-Control: no-store.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Current administrators and recent access changes.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "can_manage",
///                     "requires_password_confirmation",
///                     "root_admin_count",
///                     "administrators",
///                     "events"
///                   ],
///                   "properties": {
///                     "can_manage": { "type": "boolean" },
///                     "requires_password_confirmation": { "type": "boolean" },
///                     "root_admin_count": { "type": "integer", "minimum": 0 },
///                     "administrators": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": ["operator_id", "name", "level", "root_admin", "created_at"],
///                         "properties": {
///                           "operator_id": { "type": "string", "format": "uuid" },
///                           "name": { "type": "string" },
///                           "email": { "type": ["string", "null"] },
///                           "level": { "type": "string", "enum": ["platform_admin", "root_admin"] },
///                           "root_admin": { "type": "boolean" },
///                           "organization_id": { "type": ["string", "null"], "format": "uuid" },
///                           "organization_name": { "type": ["string", "null"] },
///                           "created_at": { "type": "string" },
///                           "granted_at": { "type": ["string", "null"] },
///                           "granted_by": { "type": ["string", "null"] },
///                           "granted_reason": { "type": ["string", "null"] }
///                         }
///                       }
///                     },
///                     "events": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": ["id", "operator_id", "operator_name", "granted", "role_level", "actor_kind", "actor_label", "created_at"],
///                         "properties": {
///                           "id": { "type": "string", "format": "uuid" },
///                           "operator_id": { "type": "string", "format": "uuid" },
///                           "operator_name": { "type": "string" },
///                           "operator_email": { "type": ["string", "null"] },
///                           "granted": { "type": "boolean" },
///                           "role_level": { "type": "string", "enum": ["platform_admin", "root_admin"] },
///                           "actor_kind": { "type": "string" },
///                           "actor_operator_id": { "type": ["string", "null"], "format": "uuid" },
///                           "actor_label": { "type": "string" },
///                           "reason": { "type": ["string", "null"] },
///                           "created_at": { "type": "string" }
///                         }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Missing or invalid bearer credential." },
///       "403": { "description": "Caller does not have active platform administrator authority." }
///     }
///   }
/// }
/// ```
pub async fn list_administrators(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let authorization = super::authorize(&state, &headers, AdminPermission::Read).await?;
    if !authorization.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let summary = state
        .store
        .list_platform_administrators()
        .await
        .map_err(ApiError::from_store)?;
    let can_manage = authorization.can_manage_administrators();
    let requires_password_confirmation = match authorization {
        AdminAuthorization::Installation => false,
        AdminAuthorization::Operator(principal) => {
            if principal.root_admin && state.password_auth.is_some() {
                state
                    .store
                    .member_password_change_credential(principal.id)
                    .await
                    .map_err(ApiError::from_store)?
                    .is_some()
            } else {
                false
            }
        }
    };
    Ok(Json(json!({
        "data": {
            "can_manage": can_manage,
            "requires_password_confirmation": requires_password_confirmation,
            "root_admin_count": summary.root_admin_count,
            "administrators": summary.administrators,
            "events": summary.events,
        }
    })))
}

/// Grant platform administrator or root administrator authority to an existing account.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/administrators",
///   "method": "post",
///   "operation": {
///     "operationId": "grantPlatformAdministrator",
///     "summary": "Grant platform or root administrator authority",
///     "description": "Root administrators and installation credentials only. Grants delegated platform administrator or root administrator access to an existing active user account identified by email or operator_id. Requires current_password confirmation when called by a password-authenticated root administrator. Enforces that at least one active root administrator always remains.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "properties": {
///               "email": { "type": "string", "format": "email" },
///               "operator_id": { "type": "string", "format": "uuid" },
///               "level": { "type": "string", "enum": ["platform_admin", "root_admin"], "default": "platform_admin" },
///               "reason": { "type": "string", "maxLength": 240 },
///               "current_password": { "type": "string", "maxLength": 1024 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": { "description": "Administrator role granted or updated." },
///       "400": { "description": "Invalid email, operator ID, or reason." },
///       "401": { "description": "Missing or invalid bearer credential." },
///       "403": { "description": "Caller is not a root administrator or current password confirmation failed." },
///       "404": { "description": "No active user account matches the provided email or operator ID." },
///       "409": { "description": "Operation would leave no active root administrators." },
///       "429": { "description": "Too many password confirmation attempts." }
///     }
///   }
/// }
/// ```
pub async fn grant_administrator(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<GrantAdministratorInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let authorization = super::authorize(&state, &headers, AdminPermission::Read).await?;
    let Json(input) =
        input.map_err(|_| ApiError::invalid_request("Invalid administrator assignment request"))?;
    if input.email.is_none() && input.operator_id.is_none() {
        return Err(ApiError::invalid_request(
            "Provide an account email address or operator ID",
        ));
    }
    let actor = verify_root_confirmation(
        &state,
        &headers,
        authorization,
        input.current_password.as_deref(),
    )
    .await?;
    let administrator = state
        .store
        .grant_platform_administrator(
            input.email.as_deref(),
            input.operator_id,
            input.level,
            input.reason.as_deref(),
            actor,
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": { "administrator": administrator } })))
}

/// Update an administrator's privilege level (promote, demote, or revoke).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/administrators/{operator}",
///   "method": "put",
///   "operation": {
///     "operationId": "updatePlatformAdministrator",
///     "summary": "Update or revoke a platform administrator's authority",
///     "description": "Root administrators and installation credentials only. Promotes a delegated platform administrator to root_admin, demotes a root_admin to platform_admin, or revokes platform access completely with level=none. Rejects any transition that would leave zero active root administrators.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "operator",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": ["level"],
///             "additionalProperties": false,
///             "properties": {
///               "level": { "type": "string", "enum": ["platform_admin", "root_admin", "none"] },
///               "reason": { "type": "string", "maxLength": 240 },
///               "current_password": { "type": "string", "maxLength": 1024 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": { "description": "Administrator privilege level updated or revoked." },
///       "400": { "description": "Invalid request body or reason." },
///       "401": { "description": "Missing or invalid bearer credential." },
///       "403": { "description": "Caller is not a root administrator or current password confirmation failed." },
///       "404": { "description": "Administrator account not found." },
///       "409": { "description": "Operation would leave no active root administrators or account is not currently an administrator." },
///       "429": { "description": "Too many password confirmation attempts." }
///     }
///   }
/// }
/// ```
pub async fn update_administrator(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operator_id): Path<Uuid>,
    input: Result<Json<UpdateAdministratorInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let authorization = super::authorize(&state, &headers, AdminPermission::Read).await?;
    let Json(input) =
        input.map_err(|_| ApiError::invalid_request("Invalid administrator update request"))?;
    let actor = verify_root_confirmation(
        &state,
        &headers,
        authorization,
        input.current_password.as_deref(),
    )
    .await?;
    match input.level {
        AdministratorUpdateLevel::None => {
            state
                .store
                .revoke_platform_administrator(operator_id, input.reason.as_deref(), actor)
                .await
                .map_err(ApiError::from_store)?;
            Ok(Json(json!({
                "data": {
                    "operator_id": operator_id,
                    "revoked": true,
                }
            })))
        }
        AdministratorUpdateLevel::PlatformAdmin => {
            let administrator = state
                .store
                .grant_platform_administrator(
                    None,
                    Some(operator_id),
                    PlatformAdminLevel::PlatformAdmin,
                    input.reason.as_deref(),
                    actor,
                )
                .await
                .map_err(ApiError::from_store)?;
            Ok(Json(json!({ "data": { "administrator": administrator } })))
        }
        AdministratorUpdateLevel::RootAdmin => {
            let administrator = state
                .store
                .grant_platform_administrator(
                    None,
                    Some(operator_id),
                    PlatformAdminLevel::RootAdmin,
                    input.reason.as_deref(),
                    actor,
                )
                .await
                .map_err(ApiError::from_store)?;
            Ok(Json(json!({ "data": { "administrator": administrator } })))
        }
    }
}

/// Revoke platform administrator (and root administrator) access from an account.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/administrators/{operator}",
///   "method": "delete",
///   "operation": {
///     "operationId": "revokePlatformAdministrator",
///     "summary": "Revoke platform administrator access",
///     "description": "Root administrators and installation credentials only. Immediately revokes platform and root administration from the specified account and terminates any active browser admin mode on its sessions. Rejects revoking the last remaining active root administrator.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "operator",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": { "description": "Administrator access revoked." },
///       "401": { "description": "Missing or invalid bearer credential." },
///       "403": { "description": "Caller is not a root administrator or current password confirmation failed." },
///       "404": { "description": "Administrator account not found." },
///       "409": { "description": "Cannot revoke the last remaining active root administrator." },
///       "429": { "description": "Too many password confirmation attempts." }
///     }
///   }
/// }
/// ```
pub async fn revoke_administrator(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operator_id): Path<Uuid>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let authorization = super::authorize(&state, &headers, AdminPermission::Read).await?;
    let input: RevokeAdministratorInput = if body.is_empty() {
        RevokeAdministratorInput::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| ApiError::invalid_request("Invalid administrator revocation request"))?
    };
    let actor = verify_root_confirmation(
        &state,
        &headers,
        authorization,
        input.current_password.as_deref(),
    )
    .await?;
    state
        .store
        .revoke_platform_administrator(operator_id, input.reason.as_deref(), actor)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({
        "data": {
            "operator_id": operator_id,
            "revoked": true,
        }
    })))
}
