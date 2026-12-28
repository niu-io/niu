use crate::{
    error::ApiError,
    request_payloads::PayloadCaptureMode,
    state::{AdminAuthorization, AppState},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use niu_storage::{OperatorAuditActor, PolicyAction, ServicePolicies, ServicePolicySettings};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Write {
    expected_revision: String,
    edition: String,
    action: PolicyAction,
    settings: ServicePolicySettings,
}

fn response(snapshot: ServicePolicies) -> Response {
    let capture = match PayloadCaptureMode::from_env() {
        PayloadCaptureMode::DefaultOn => "default",
        PayloadCaptureMode::OptIn => "opt-in",
        PayloadCaptureMode::Disabled => "disabled",
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"data": {
            "revision": snapshot.revision,
            "published_revision": snapshot.published_revision,
            "updated_at": snapshot.updated_at,
            "edition": snapshot.edition,
            "settings": snapshot.settings,
            "payload_capture": capture
        }})),
    )
        .into_response()
}

/// ```openapi
/// {
///   "path": "/api/v1/public/policies",
///   "method": "get",
///   "operation": {
///     "operationId": "getPublicPolicies",
///     "summary": "Read the published operator and service policies",
///     "description": "Anonymous. When no current edition is published, revision 0 contains example names with empty contact and links. Drafts and audit identities are private. Empty privacy and terms URLs use /privacy and /terms. Empty support URL means no dedicated refund link.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Policy snapshot with the current payload capture mode.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ServicePolicyConfiguration"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Storage unavailable."
///       }
///     }
///   },
///   "schemas": {
///     "ServicePolicySettings": {
///       "type": "object",
///       "properties": {
///         "company_name_zh": {
///           "type": "string",
///           "maxLength": 160,
///           "minLength": 1
///         },
///         "company_name_en": {
///           "type": "string",
///           "maxLength": 160,
///           "minLength": 1
///         },
///         "address": {
///           "type": "string",
///           "maxLength": 320,
///           "minLength": 0
///         },
///         "email": {
///           "type": "string",
///           "maxLength": 254,
///           "minLength": 0
///         },
///         "privacy_url": {
///           "type": "string",
///           "maxLength": 2048,
///           "minLength": 0
///         },
///         "terms_url": {
///           "type": "string",
///           "maxLength": 2048,
///           "minLength": 0
///         },
///         "support_url": {
///           "type": "string",
///           "maxLength": 2048,
///           "minLength": 0
///         }
///       },
///       "required": [
///         "company_name_zh",
///         "company_name_en",
///         "address",
///         "email",
///         "privacy_url",
///         "terms_url",
///         "support_url"
///       ],
///       "additionalProperties": false
///     },
///     "ServicePolicyConfiguration": {
///       "type": "object",
///       "properties": {
///         "data": {
///           "type": "object",
///           "properties": {
///             "revision": {
///               "type": "string",
///               "pattern": "^(0|[1-9][0-9]*)$"
///             },
///             "published_revision": {
///               "type": [
///                 "string",
///                 "null"
///               ]
///             },
///             "updated_at": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "format": "date-time"
///             },
///             "edition": {
///               "type": "string"
///             },
///             "settings": {
///               "$ref": "#/components/schemas/ServicePolicySettings"
///             },
///             "payload_capture": {
///               "type": "string",
///               "enum": [
///                 "default",
///                 "opt-in",
///                 "disabled"
///               ]
///             }
///           },
///           "required": [
///             "revision",
///             "published_revision",
///             "updated_at",
///             "edition",
///             "settings",
///             "payload_capture"
///           ],
///           "additionalProperties": false
///         }
///       },
///       "required": [
///         "data"
///       ],
///       "additionalProperties": false
///     }
///   }
/// }
/// ```
pub(crate) async fn public(State(state): State<AppState>) -> Result<Response, ApiError> {
    Ok(response(
        state
            .store
            .service_policies(true)
            .await
            .map_err(ApiError::from_store)?,
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/policies",
///   "method": "get",
///   "operation": {
///     "operationId": "getServicePolicies",
///     "summary": "Read operator settings and publication state",
///     "description": "Platform administrator or installation credential only. The latest private draft can differ from published_revision. A null published_revision means the built-in example is visible.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Policy snapshot with the current payload capture mode.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ServicePolicyConfiguration"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Storage unavailable."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "403": {
///         "description": "Platform access required."
///       }
///     }
///   }
/// }
/// ```
pub(crate) async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    Ok(response(
        state
            .store
            .service_policies(false)
            .await
            .map_err(ApiError::from_store)?,
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/policies",
///   "method": "put",
///   "operation": {
///     "operationId": "saveServicePolicies",
///     "summary": "Save, publish or withdraw service policies",
///     "description": "Platform administrator or installation credential only. Draft saves private settings. Publish confirms both operator names, address, contact and applicable documents for this edition. External replacements and support links must use HTTPS without credentials. Withdraw reverts public pages to the built-in example. Each change appends an audited revision.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Policy snapshot with the current payload capture mode.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ServicePolicyConfiguration"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Storage unavailable."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "403": {
///         "description": "Platform access required."
///       },
///       "400": {
///         "description": "Invalid settings or revision."
///       },
///       "409": {
///         "description": "Reload the latest revision and edition before retrying."
///       },
///       "413": {
///         "description": "Request exceeds 48 KiB."
///       },
///       "415": {
///         "description": "JSON is required."
///       },
///       "422": {
///         "description": "Invalid request shape."
///       }
///     },
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "properties": {
///               "expected_revision": {
///                 "type": "string",
///                 "pattern": "^(0|[1-9][0-9]*)$"
///               },
///               "edition": {
///                 "type": "string"
///               },
///               "action": {
///                 "type": "string",
///                 "enum": [
///                   "draft",
///                   "publish",
///                   "withdraw"
///                 ]
///               },
///               "settings": {
///                 "$ref": "#/components/schemas/ServicePolicySettings"
///               }
///             },
///             "required": [
///               "expected_revision",
///               "edition",
///               "action",
///               "settings"
///             ],
///             "additionalProperties": false
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub(crate) async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Write>,
) -> Result<Response, ApiError> {
    let actor = match state.authorize_platform_headers(&headers).await? {
        AdminAuthorization::Operator(operator) => OperatorAuditActor::Operator(operator.id),
        AdminAuthorization::Installation => OperatorAuditActor::Installation,
    };
    let expected = body
        .expected_revision
        .parse::<i64>()
        .ok()
        .filter(|v| *v >= 0 && v.to_string() == body.expected_revision)
        .ok_or_else(|| ApiError::invalid_request("Provide the current policy revision"))?;
    if !body.settings.valid(body.action == PolicyAction::Publish) {
        return Err(ApiError::invalid_request(
            "Check operator names, postal address, contact email and public HTTPS links",
        ));
    }
    Ok(response(
        state
            .store
            .save_service_policies(expected, &body.edition, body.action, &body.settings, actor)
            .await
            .map_err(ApiError::from_store)?,
    ))
}
