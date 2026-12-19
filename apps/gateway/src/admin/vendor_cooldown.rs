//! Platform-only inspection of the fixed safe-failure cooldown policy.
use super::{AdminPermission, ApiError, AppState, HeaderMap, Json, Path, State, Uuid, Value, json};

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{vendor}/cooldown",
///   "method": "get",
///   "operation": {
///     "operationId": "getVendorCooldown",
///     "summary": "Read credential safe-failure cooldown",
///     "description": "Platform administration only. Evidence-gated passive circuit breaker: three new confirmed pre-execution failures (HTTP 401/502/503/529 or connection error) across managed text routes within 60 seconds isolate new selection; upstream HTTP 503/529 responses with a Retry-After header or HTTP 402/insufficient_quota immediately isolate the credential, honoring the upstream Retry-After wait window without premature truncation. Per-model HTTP 429 rate limits isolate only the affected model in per-model health rather than unrelated sibling models. Uncertain execution never counts. State is shared in PostgreSQL, survives restart, and cooldown expiry only permits bounded verification rechecks — recovery requires new valid execution evidence after the failure, and manual clearing without evidence is forbidden.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "vendor",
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
///         "description": "Current isolation state and recovery status. When active is true, cooling_down indicates an active wait window while awaiting_verification indicates the wait window elapsed and new valid execution evidence is still required before traffic resumes.",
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
///                   "additionalProperties": false,
///                   "required": [
///                     "policy_revision",
///                     "failure_threshold",
///                     "window_seconds",
///                     "cooldown_seconds",
///                     "active",
///                     "cooling_down",
///                     "awaiting_verification",
///                     "cooldown_until",
///                     "qualifying_failures",
///                     "auto_recheck_state"
///                   ],
///                   "properties": {
///                     "policy_revision": {
///                       "type": "string",
///                       "enum": [
///                         "openrouter-auth-cooldown-v1",
///                         "gateway-safe-cooldown-v2",
///                         "gateway-safe-cooldown-v3"
///                       ]
///                     },
///                     "failure_threshold": {
///                       "type": "integer",
///                       "const": 3
///                     },
///                     "window_seconds": {
///                       "type": "integer",
///                       "const": 60
///                     },
///                     "cooldown_seconds": {
///                       "type": "integer",
///                       "const": 60
///                     },
///                     "active": {
///                       "type": "boolean"
///                     },
///                     "cooling_down": {
///                       "type": "boolean"
///                     },
///                     "awaiting_verification": {
///                       "type": "boolean"
///                     },
///                     "recovery_required": {
///                       "type": "boolean"
///                     },
///                     "cooldown_until": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     },
///                     "retry_after_until": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     },
///                     "retry_after_remaining_seconds": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 1
///                     },
///                     "tripped_at": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     },
///                     "last_failure_http_status": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ]
///                     },
///                     "last_failure_kind": {
///                       "type": [
///                         "string",
///                         "null"
///                       ]
///                     },
///                     "recovered_at": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     },
///                     "recovery_evidence_source": {
///                       "type": [
///                         "string",
///                         "null"
///                       ]
///                     },
///                     "auto_recheck_state": {
///                       "type": "string"
///                     },
///                     "auto_recheck_blocked_reason": {
///                       "type": [
///                         "string",
///                         "null"
///                       ]
///                     },
///                     "qualifying_failures": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "description": "New qualifying failures recorded in the current rolling window, not total upstream failures."
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid administrative credential."
///       },
///       "403": {
///         "description": "Platform permission required."
///       },
///       "404": {
///         "description": "Credential not found."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(vendor): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Read)
        .await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let data = state
        .store
        .vendor_cooldown(vendor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"data": data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{vendor}/cooldown",
///   "method": "delete",
///   "operation": {
///     "operationId": "clearVendorCooldown",
///     "summary": "Manual cooldown bypass rejected (verification evidence required)",
///     "description": "Platform administration only. Manual clearing of credential isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a bounded verification probe with explicit budget authorization or wait for automatic bounded recovery.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "vendor",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "401": {
///         "description": "Invalid administrative credential."
///       },
///       "403": {
///         "description": "Platform permission required."
///       },
///       "404": {
///         "description": "Credential not found."
///       },
///       "409": {
///         "description": "Manual cooldown clearing without new valid execution evidence is rejected."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn clear(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(vendor): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Write)
        .await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    state
        .store
        .vendor(vendor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Err(ApiError::verification_evidence_required(
        "Credential isolation cannot be cleared manually without new valid execution evidence. Run a bounded verification probe with explicit budget authorization or allow automatic recovery to verify.",
    ))
}
