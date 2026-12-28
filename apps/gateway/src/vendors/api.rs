use super::models::{make_model, validate_model};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MAX_MODEL_CATALOG_BYTES: usize = 2 * 1024 * 1024;

pub(super) async fn qiniu_public_document(state: &AppState, timeout: Duration) -> Option<String> {
    const URL: &str = "https://www.qiniu.com/ai/models";
    let client = crate::upstream::configured_client_for_endpoint(state, URL, timeout)
        .await
        .ok()?;
    // This public request must never receive the saved Provider credential.
    let mut response = client.get(URL).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_MODEL_CATALOG_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).ok()
}

/// Diagnostics use only server-owned authentication, never client headers.
/// Anthropic catalogs are bounded to one maximal page; incomplete catalogs
/// must not be mistaken for a complete inventory or a missing model.
fn model_catalog_request(
    client: &reqwest::Client,
    endpoint: &str,
    adapter: &str,
    api_key: &str,
) -> reqwest::RequestBuilder {
    let request = client
        .get(endpoint)
        .header(axum::http::header::ACCEPT, "application/json");
    if adapter == "anthropic" {
        request
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .query(&[("limit", "1000")])
    } else if adapter == "gemini" {
        request
            .header("x-goog-api-key", api_key)
            .query(&[("pageSize", "1000")])
    } else {
        request.bearer_auth(api_key)
    }
}

/// Normalize only the documented catalog envelope and descriptive fields.
/// Native resource names become model IDs accepted by GenerateContent; no
/// upstream price automatically enables a billing capability.
fn catalog_models(catalog: &Value, adapter: &str) -> Option<Vec<Value>> {
    let field = if adapter == "gemini" {
        "models"
    } else {
        "data"
    };
    let models = catalog.get(field)?.as_array()?;
    Some(models.iter().map(|model| {
        if adapter != "gemini" { return model.clone(); }
        json!({
            "id": model.get("name").and_then(Value::as_str).and_then(|name| name.strip_prefix("models/")),
            "name": model.get("displayName"),
            "description": model.get("description"),
            "context_length": model.get("inputTokenLimit"),
            "top_provider": { "max_completion_tokens": model.get("outputTokenLimit") }
        })
    }).collect())
}

fn catalog_complete(catalog: &Value, adapter: &str) -> bool {
    match adapter {
        "anthropic" => catalog.get("has_more").and_then(Value::as_bool) == Some(false),
        "gemini" => catalog
            .get("nextPageToken")
            .is_none_or(|token| token.as_str() == Some("")),
        _ => true,
    }
}

pub(super) async fn installation(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    state.authorize_platform_headers(headers).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateVendor {
    name: String,
    adapter: String,
    api_base: String,
    api_key: String,
    #[serde(default = "enabled")]
    enabled: bool,
    #[serde(default)]
    create_supplier: bool,
    supplier_id: Option<Uuid>,
    /// Funding/ownership account. Access scope is independent.
    personal_organization_id: Option<Uuid>,
    /// `personal` restricts access to the funding account. `internal` shares the
    /// owner-funded credential with every organization on an Internal-use
    /// installation. Omission preserves the pre-scope API behavior: an explicit
    /// funding account creates a personal credential; Resale without one creates
    /// commercial shared supply; Internal use requires an explicit choice.
    #[serde(default)]
    access_scope: Option<niu_storage::VendorAccessScope>,
}
fn enabled() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonalOwnerInput {
    organization_id: Uuid,
    expected_revision: i64,
}

/// Installation-owned credentials require explicit administrative assignment.
/// Account ownership is immutable, available only in Internal use, and does not activate any commercial offer.
pub async fn assign_personal_owner(
    State(state): State<AppState>,
    Path(vendor_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<PersonalOwnerInput>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    if state.operating_mode != crate::state::OperatingMode::Internal {
        return Err(ApiError::invalid_request(
            "Owner-funded API keys are available only in Internal use",
        ));
    }
    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    state
        .store
        .assign_personal_vendor_owner(vendor_id, input.organization_id, input.expected_revision)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"assigned": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateVendor {
    name: String,
    api_base: String,
    enabled: bool,
    expected_revision: i64,
    api_key: Option<String>,
    #[serde(default = "enabled")]
    preserve_active_offers: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelInput {
    pub alias: String,
    pub upstream_model: String,
    #[serde(default)]
    pub public_catalog: bool,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default = "empty_capabilities")]
    pub capabilities: Value,
    #[serde(default, deserialize_with = "pricing_input")]
    pub pricing: Option<Option<Value>>,
    pub expected_revision: Option<i64>,
}
fn pricing_input<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<Value>>, D::Error> {
    // Missing preserves stored pricing; explicit null clears it.
    Option::<Value>::deserialize(deserializer).map(Some)
}

fn empty_capabilities() -> Value {
    json!({})
}

impl ModelInput {
    pub(super) fn storage(self) -> niu_storage::VendorModelInput {
        niu_storage::VendorModelInput {
            alias: self.alias,
            upstream_model: self.upstream_model,
            public_catalog: self.public_catalog,
            enabled: self.enabled,
            capabilities: self.capabilities,
            pricing: self.pricing.flatten(),
            expected_revision: self.expected_revision,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorFilter {
    supplier: Option<Uuid>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections",
///   "method": "get",
///   "operation": {
///     "operationId": "listVendors",
///     "parameters": [
///       {
///         "name": "supplier",
///         "in": "query",
///         "required": false,
///         "description": "Filter by explicit Provider business ownership; no name matching or unassociated fallback. Platform administration is required. A missing or deleted Provider returns 404; an active Provider without configurations returns an empty data array.",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "summary": "List Provider API-key configurations without credentials",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "responses": {
///       "404": { "description": "Selected Provider does not exist or has been deleted." },
///       "200": {
///         "description": "Vendor metadata. All management responses use Cache-Control no-store.",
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
///                     "$ref": "#/components/schemas/Vendor"
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "description": "Returns every matching configuration, including disabled configurations, in one data array. Optional Provider filtering uses explicit business ownership. No pagination or silent row cap; response memory grows with list size. Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned."
///   },
///   "schemas": {
///     "Vendor": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "id",
///         "name",
///         "adapter",
///         "api_base",
///         "enabled",
///         "revision",
///         "has_credential"
///       ],
///       "properties": {
///         "id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "name": {
///           "type": "string"
///         },
///         "adapter": {
///           "type": "string",
///           "enum": [
///             "openrouter",
///             "openai",
///             "anthropic",
///             "gemini",
///             "ark"
///           ]
///         },
///         "api_base": {
///           "type": "string",
///           "format": "uri"
///         },
///         "enabled": {
///           "type": "boolean"
///         },
///         "revision": {
///           "type": "integer",
///           "minimum": 1
///         },
///         "has_credential": {
///           "type": "boolean"
///         },
///         "cooling_down": {
///           "type": "boolean",
///           "readOnly": true,
///           "description": "Whether this credential is currently paused by the passive safe-failure circuit breaker."
///         },
///         "cooldown_until": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time",
///           "readOnly": true,
///           "description": "Timestamp when the active credential cooldown expires, or null when not cooling down."
///         },
///         "owner_funded": {
///           "type": "boolean",
///           "readOnly": true,
///           "description": "Configuration-list metadata identifying a credential paid directly by one account. Not accepted in configuration writes."
///         },
///         "access_scope": {
///           "type": "string",
///           "enum": ["commercial", "personal", "internal"],
///           "readOnly": true,
///           "description": "Effective credential access scope. commercial is shared commercial supply; personal is restricted to its funding account; internal is an owner-funded credential shared with every organization while Internal use is active and restricted to its funding account in Resale."
///         },
///         "supplier": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Provider ownership on configuration-list reads; credentials and commercial data are excluded.",
///           "required": [
///             "id",
///             "name"
///           ],
///           "additionalProperties": false,
///           "properties": {
///             "id": {
///               "type": "string",
///               "format": "uuid"
///             },
///             "name": {
///               "type": "string"
///             }
///           }
///         }
///       }
///     },
///     "VendorCreate": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "name",
///         "adapter",
///         "api_base",
///         "api_key"
///       ],
///       "properties": {
///         "name": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 100
///         },
///         "adapter": {
///           "type": "string",
///           "enum": [
///             "openrouter",
///             "openai",
///             "anthropic",
///             "gemini",
///             "ark"
///           ]
///         },
///         "api_base": {
///           "type": "string",
///           "format": "uri",
///           "maxLength": 2048,
///           "description": "HTTPS endpoint or HTTP loopback endpoint without URL credentials or query parameters."
///         },
///         "api_key": {
///           "type": "string",
///           "writeOnly": true,
///           "minLength": 1,
///           "maxLength": 8192
///         },
///         "enabled": {
///           "type": "boolean",
///           "default": true
///         },
///         "supplier_id": {
///           "type": "string",
///           "format": "uuid",
///           "description": "Existing Provider business to own this API-key configuration. Mutually exclusive with create_supplier=true; ownership and creation commit atomically."
///         },
///         "personal_organization_id": {
///           "type": "string", "format": "uuid",
///           "description": "Internal use only: platform-administrator-selected account paying the Provider directly. Access scope is independent. Ownership is created atomically; routes remain owner-funded and do not require resale tariffs. Rejected in Resale mode."
///         },
///         "access_scope": {
///           "type": "string",
///           "enum": ["personal", "internal"],
///           "description": "Internal use only: explicit owner-funded credential access. personal restricts use to the funding account; internal shares the owner-funded credential with every organization while Internal use is active. Rejected in Resale mode, where connections are always shared commercial supply."
///         },
///         "create_supplier": {
///           "type": "boolean",
///           "default": false,
///           "description": "Atomically create a Provider business with this name and its explicit configuration ownership link. Omission preserves legacy configuration-only creation."
///         }
///       }
///     },
///     "VendorUpdate": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "name",
///         "api_base",
///         "enabled",
///         "expected_revision"
///       ],
///       "properties": {
///         "name": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 100
///         },
///         "api_base": {
///           "type": "string",
///           "format": "uri",
///           "maxLength": 2048
///         },
///         "api_key": {
///           "type": "string",
///           "writeOnly": true,
///           "minLength": 1,
///           "maxLength": 8192,
///           "description": "Omit for metadata updates. Only permitted when attaching an initial or reconnected secret to a connection with has_credential=false; connections already holding a key MUST use POST /api/v1/admin/providers/connections/{id}/rotate (otherwise 409 safe_key_rotation_required)."
///         },
///         "enabled": {
///           "type": "boolean"
///         },
///         "expected_revision": {
///           "type": "integer",
///           "minimum": 1
///         },
///         "preserve_active_offers": {
///           "type": "boolean",
///           "default": true,
///           "deprecated": true,
///           "description": "Deprecated compatibility field (no-op). Direct PUT never clears upstream health/Retry-After isolation or silently re-authorizes commercial offers; use POST /api/v1/admin/providers/connections/{id}/rotate for candidate-verified rotation."
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(filter): Query<VendorFilter>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    if let Some(supplier) = filter.supplier {
        state
            .store
            .supplier_profile(supplier)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(ApiError::not_found)?;
    }
    let mut data = state
        .store
        .vendors_with_supplier(filter.supplier)
        .await
        .map_err(ApiError::from_store)?;
    let vendor_ids: Vec<Uuid> = data
        .iter()
        .filter_map(|row| {
            row.get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
        })
        .collect();
    if !vendor_ids.is_empty()
        && let Ok(identities) = state
            .store
            .list_vendor_credential_identities(&vendor_ids)
            .await
    {
        let map: std::collections::BTreeMap<Uuid, niu_storage::VendorCredentialIdentity> =
            identities.into_iter().map(|i| (i.vendor_id, i)).collect();
        for row in &mut data {
            if let Some(id) = row
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
                && let Some(ident) = map.get(&id)
                && let Ok(val) = serde_json::to_value(ident)
                && let Some(obj) = row.as_object_mut()
            {
                obj.insert("identity".to_owned(), val);
            }
        }
    }
    Ok(Json(json!({"data":data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections",
///   "method": "post",
///   "operation": {
///     "operationId": "createVendor",
///     "summary": "Create an encrypted Provider API-key configuration",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/VendorCreate"
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Created vendor metadata wrapped in data. The credential is never returned.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "$ref": "#/components/schemas/Vendor"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid vendor configuration."
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "409": {
///         "description": "Vendor name already exists."
///       },
///       "503": {
///         "description": "Storage or credential encryption unavailable."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [],
///     "x-niu-implementation": "implemented",
///     "description": " Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned."
///   }
/// }
/// ```
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateVendor>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let internal_mode = state.operating_mode == crate::state::OperatingMode::Internal;
    if !internal_mode && (input.personal_organization_id.is_some() || input.access_scope.is_some())
    {
        return Err(ApiError::invalid_request(
            "Owner-funded API keys are available only in Internal use",
        ));
    }
    let access_scope = match input.access_scope {
        Some(niu_storage::VendorAccessScope::Commercial) => {
            return Err(ApiError::invalid_request(
                "Commercial supply is selected by omitting a funding account, not by access scope",
            ));
        }
        Some(scope) => scope,
        // Preserve pre-scope behavior in Internal use only when the caller named
        // a funding account. Do not silently bind Internal use to the current account.
        None if input.personal_organization_id.is_some() => {
            niu_storage::VendorAccessScope::Personal
        }
        None if internal_mode => {
            return Err(ApiError::invalid_request(
                "Choose personal or internal access scope for this Provider connection",
            ));
        }
        None => niu_storage::VendorAccessScope::Commercial,
    };
    let personal_owner = match access_scope {
        niu_storage::VendorAccessScope::Commercial => None,
        niu_storage::VendorAccessScope::Personal | niu_storage::VendorAccessScope::Internal => {
            Some(match input.personal_organization_id {
                Some(owner) => owner,
                None if internal_mode => match authorization {
                    crate::state::AdminAuthorization::Operator(operator) => {
                        operator.scope.organization_id
                    }
                    crate::state::AdminAuthorization::Installation => {
                        state
                            .store
                            .default_workspace()
                            .await
                            .map_err(ApiError::from_store)?
                            .organization_id
                    }
                },
                None => {
                    return Err(ApiError::invalid_request(
                        "Personal access scope requires a funding account",
                    ));
                }
            })
        }
    };

    if input.create_supplier && input.supplier_id.is_some() {
        return Err(ApiError::invalid_request(
            "Choose a new or existing Provider, not both",
        ));
    }
    validate_model(
        "validation",
        make_model(
            &input.adapter,
            &input.api_base,
            "validation",
            json!({}),
            None,
        )?,
    )?;
    let id = Uuid::new_v4();
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let ciphertext = cipher
        .seal(id, &input.api_key)
        .map_err(ApiError::invalid_request)?;
    let vendor = state
        .store
        .create_vendor_with_access_scope(
            niu_storage::VendorInput {
                id,
                name: input.name,
                adapter: input.adapter,
                api_base: input.api_base,
                enabled: input.enabled,
                credential_ciphertext: ciphertext,
            },
            input.create_supplier,
            input.supplier_id,
            personal_owner,
            access_scope,
        )
        .await
        .map_err(ApiError::from_store)?;
    let mut vendor = serde_json::to_value(vendor).map_err(|_| ApiError::unavailable())?;
    vendor["owner_funded"] = json!(personal_owner.is_some());
    vendor["access_scope"] = json!(access_scope.as_str());
    Ok((StatusCode::CREATED, Json(json!({"data":vendor}))))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/retire",
///   "method": "post",
///   "operation": {
///     "operationId": "retireVendorConnection",
///     "summary": "Retire a Provider API-key connection without deleting history",
///     "description": "Platform administration required. Disables the connection and every model binding, erases the stored credential and appends an immutable retirement audit event. Existing offers, requests, earnings, incidents and audit history are retained; in-flight attempts keep their pinned configuration, while new dispatch is blocked. Idempotent for an already retired connection. Not a hard delete.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}}],
///     "responses": {
///       "200": {"description": "Retired connection wrapped in data.", "content": {"application/json": {"schema": {"type": "object", "required": ["data"], "properties": {"data": {"$ref": "#/components/schemas/Vendor"}}}}}},
///       "404": {"description": "Vendor does not exist."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn retire(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let vendor = state
        .store
        .retire_vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"data":vendor})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}",
///   "method": "put",
///   "operation": {
///     "operationId": "updateVendor",
///     "summary": "Update Provider connection metadata or attach a key to a credential-less connection",
///     "description": "Adapter is immutable. Updates metadata (name, api_base, enabled) without clearing upstream health, cooldown, or Retry-After isolation. Direct api_key replacement on an already-configured connection (has_credential=true) is rejected with 409 safe_key_rotation_required; use POST /api/v1/admin/providers/connections/{id}/rotate to verify a replacement candidate key before cutover. Paused connections must be re-verified via POST /api/v1/admin/providers/connections/{id}/resume. Requires installation administration or an explicitly granted platform administrator. Credentials are write-only and never returned.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/VendorUpdate"
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Updated vendor metadata wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "$ref": "#/components/schemas/Vendor"
///                 },
///                 "reauthorized_offers": {
///                   "type": "integer",
///                   "minimum": 0,
///                   "description": "Always 0 for direct PUT (deprecated compatibility field; verified offer re-authorization occurs only via POST /api/v1/admin/providers/connections/{id}/rotate)."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid configuration or credential."
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Vendor does not exist."
///       },
///       "409": {
///         "description": "Stale revision, conflicting name, direct key overwrite on an active connection (safe_key_rotation_required), paused credential requiring POST /resume (resume_reverification_required), or duplicate secret (duplicate_credential)."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<UpdateVendor>,
) -> Result<Json<Value>, ApiError> {
    let actor = match state.authorize_platform_headers(&headers).await? {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(operator) => {
            niu_storage::OperatorAuditActor::Operator(operator.id)
        }
    };
    if input.enabled {
        let directly_funded = state
            .store
            .personal_vendor_organization(id)
            .await
            .map_err(ApiError::from_store)?
            .is_some();
        match state.operating_mode {
            crate::state::OperatingMode::Internal if !directly_funded => {
                return Err(ApiError::invalid_request(
                    "Internal use cannot enable shared commercial credentials",
                ));
            }
            crate::state::OperatingMode::Resale if directly_funded => {
                return Err(ApiError::invalid_request(
                    "Resale requires a commercial Provider connection",
                ));
            }
            _ => {}
        }
    }

    let current = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    validate_model(
        "validation",
        make_model(
            &current.adapter,
            &input.api_base,
            "validation",
            json!({}),
            None,
        )?,
    )?;
    let (ciphertext, credential_hmac) = if let Some(key) = input.api_key {
        if current.has_credential {
            return Err(ApiError::from_store(
                niu_storage::StoreError::SafeKeyRotationRequired,
            ));
        }
        let cipher = state
            .vendor_cipher
            .as_ref()
            .ok_or_else(ApiError::unavailable)?;
        let personal_owner = state
            .store
            .personal_vendor_organization(id)
            .await
            .map_err(ApiError::from_store)?;
        let security_domain_key = match personal_owner {
            Some(org) => format!("org:{org}"),
            None => "commercial".to_owned(),
        };
        let normalized_secret = key.trim();
        let hmac = cipher
            .fingerprint_credential(
                &security_domain_key,
                &current.adapter,
                &input.api_base,
                normalized_secret,
            )
            .map_err(ApiError::invalid_request)?;
        let sealed = cipher.seal(id, &key).map_err(ApiError::invalid_request)?;
        (Some(sealed), Some(hmac))
    } else {
        (None, None)
    };
    let (vendor, reauthorized_offers) = state
        .store
        .update_vendor_with_actor_and_hmac(
            id,
            niu_storage::VendorUpdate {
                name: input.name,
                api_base: input.api_base,
                enabled: input.enabled,
                expected_revision: input.expected_revision,
                credential_ciphertext: ciphertext,
            },
            actor,
            input.preserve_active_offers,
            credential_hmac.as_ref().map(|h| h.as_slice()),
        )
        .await
        .map_err(ApiError::from_store)?;
    let owner_funded = state
        .store
        .personal_vendor_organization(id)
        .await
        .map_err(ApiError::from_store)?
        .is_some();
    let access_scope = state
        .store
        .vendor_access_scope(id)
        .await
        .map_err(ApiError::from_store)?;
    let mut vendor = serde_json::to_value(vendor).map_err(|_| ApiError::unavailable())?;
    vendor["owner_funded"] = json!(owner_funded);
    vendor["access_scope"] = json!(
        access_scope
            .unwrap_or(niu_storage::VendorAccessScope::Commercial)
            .as_str()
    );
    Ok(Json(json!({
        "data": vendor,
        "reauthorized_offers": reauthorized_offers
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/models",
///   "method": "get",
///   "operation": {
///     "operationId": "listVendorModels",
///     "summary": "List model bindings for one Provider API-key configuration",
///     "description": "Management reads include route eligibility in available, an owner_funded flag and the effective access_scope. Owner-funded routes use their funding account and are excluded from shared commercial supply and customer tariffs; personal scope restricts them to that account, while internal scope shares them with every organization on an Internal-use installation. Internal-scope and commercial routes honor their explicit public_catalog publication flag; personal routes remain private. Available does not establish upstream entitlement, service quality or commercial qualification. Requires installation administration or an explicitly granted platform administrator. These platform-only route prices are procurement configuration, not customer selling tariffs.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Model mappings wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/VendorModel"
///                   }
///                 }
///               },
///               "required": [
///                 "data"
///               ]
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Vendor does not exist."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "VendorModel": {
///       "type": "object",
///       "required": [
///         "alias",
///         "vendor_id",
///         "upstream_model",
///         "enabled",
///         "public_catalog",
///         "capabilities",
///         "pricing",
///         "revision"
///       ],
///       "properties": {
///         "alias": {
///           "type": "string"
///         },
///         "public_model_id": {
///           "type": ["string", "null"],
///           "description": "Shared retail and inference identity for this mapping on publication. The alias remains the Provider route key."
///         },
///         "vendor_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "upstream_model": {
///           "type": "string"
///         },
///         "enabled": {
///           "type": "boolean"
///         },
///         "public_catalog": {
///           "type": "boolean"
///         },
///         "available": {
///           "type": "boolean",
///           "readOnly": true,
///           "description": "Configuration eligibility in the management list; not an upstream health or entitlement check."
///         },
///         "has_text_offer": {"type":"boolean","readOnly":true,"description":"A text Provider offer has a current revision for this model mapping."},
///         "owner_funded": {
///           "type": "boolean",
///           "readOnly": true,
///           "description": "Management-list metadata identifying owner-funded routes. Omitted from configuration writes."
///         },
///         "capabilities": {
///           "$ref": "#/components/schemas/VendorCapabilities"
///         },
///         "pricing": {
///           "$ref": "#/components/schemas/VendorRoutePricing"
///         },
///         "revision": {
///           "type": "integer",
///           "minimum": 1
///         }
///       }
///     },
///     "VendorCapabilities": {
///       "type": "object",
///       "additionalProperties": false,
///       "properties": {
///         "catalog": {
///           "$ref": "#/components/schemas/CatalogMetadata"
///         },
///         "video_schema": {
///           "$ref": "#/components/schemas/VideoSchema"
///         },
///         "provider_assets": {
///           "description": "Explicit FastRouter asset protocol on an Ark adapter; not processing readiness or commercial qualification.",
///           "oneOf": [
///             { "type": "null" },
///             {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["channel"],
///               "properties": {
///                 "channel": { "type": "string", "const": "fastrouter-actions-v1" }
///               }
///             }
///           ]
///         },
///         "supports_tool_calls": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_streaming_tool_calls": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_structured_output": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_embeddings": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_embedding_dimensions": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_embedding_base64": {
///           "type": "boolean",
///           "default": false
///         },
///         "supports_generate_content": {
///           "type": "boolean",
///           "default": false,
///           "description": "Native GenerateContent opt-in for static or managed gemini routes. Pair with supports_tool_calls, supports_streaming_tool_calls, supports_structured_output, or supports_generate_content_streaming as needed."
///         },
///         "supports_generate_content_streaming": {
///           "type": "boolean",
///           "default": false,
///           "description": "Explicit native :streamGenerateContent SSE/JSON stream opt-in; requires supports_generate_content on a gemini route."
///         },
///         "supports_messages_streaming_tools": {
///           "type": "boolean",
///           "default": false,
///           "description": "Explicit native client-tool SSE capability; requires supports_messages_tools and supports_messages_streaming. JSON arguments are bounded and validated at block completion."
///         },
///         "supports_messages_tools": {
///           "type": "boolean",
///           "default": false,
///           "description": "Explicit buffered native client-tool capability; requires supports_messages. Streaming tools require the separate supports_messages_streaming_tools capability."
///         },
///         "supports_messages_streaming": {
///           "type": "boolean",
///           "default": false,
///           "description": "Explicit native text SSE opt-in; requires supports_messages."
///         },
///         "supports_messages": {
///           "type": "boolean",
///           "default": false,
///           "description": "Explicit native Messages nonstreaming text capability for OpenRouter or Anthropic routes. Does not imply streaming, tools or media support."
///         },
///         "supports_responses": {
///           "type": "boolean",
///           "default": false
///         }
///       }
///     },
///     "CatalogMetadata": {
///       "type": "object",
///       "additionalProperties": false,
///       "description": "Descriptive provider metadata, stored under capabilities.catalog on vendor mappings and exposed as catalog on model listings. Advertised USD per-token prices are separate from billing rates. Missing values mean unknown, never zero.",
///       "properties": {
///         "name": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 300
///         },
///         "name_pinned": {
///           "type": "boolean",
///           "readOnly": true,
///           "description": "On administrator mappings, an edited name is retained across upstream catalog syncs. Clear the name to follow the upstream name again. The server derives this flag."
///         },
///         "description": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 12000
///         },
///         "context_length": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         },
///         "max_completion_tokens": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         },
///         "input_modalities": {
///           "type": "array",
///           "maxItems": 16,
///           "items": {
///             "type": "string",
///             "maxLength": 40
///           }
///         },
///         "output_modalities": {
///           "type": "array",
///           "maxItems": 16,
///           "items": {
///             "type": "string",
///             "maxLength": 40
///           }
///         },
///         "supported_parameters": {
///           "type": "array",
///           "maxItems": 64,
///           "items": { "type": "string", "minLength": 1, "maxLength": 80 }
///         },
///         "input_price": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 64,
///           "description": "Advertised USD per input token."
///         },
///         "output_price": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 64,
///           "description": "Advertised USD per output token."
///         }
///       }
///     },
///     "VideoSchema": {
///       "type": "object",
///       "additionalProperties": false,
///       "description": "Versioned constraints for the exact alias/upstream model/channel. The enclosing capabilities document is limited to 16 KiB. Backend validation enforces relative bounds, defaults, input transport, roles and incompatible controls. Configuration does not qualify a route or enable unsupported media/callback transport.",
///       "required": [
///         "version",
///         "revision",
///         "model_alias",
///         "upstream_model",
///         "channel",
///         "maximum_body_bytes",
///         "maximum_content_items",
///         "inputs",
///         "controls",
///         "required_controls",
///         "exclusive_controls",
///         "callbacks_qualified"
///       ],
///       "properties": {
///         "version": {
///           "type": "integer",
///           "const": 1
///         },
///         "revision": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 256,
///           "description": "Trimmed canonical revision with no control characters; at most 256 UTF-8 bytes."
///         },
///         "model_alias": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "description": "Must match the enclosing model alias."
///         },
///         "upstream_model": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "description": "Must match the enclosing upstream mapping."
///         },
///         "channel": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 256,
///           "description": "Exact canonical channel contract; at most 256 UTF-8 bytes."
///         },
///         "maximum_body_bytes": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 16777216
///         },
///         "maximum_content_items": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 32
///         },
///         "inputs": {
///           "type": "object",
///           "additionalProperties": false,
///           "minProperties": 1,
///           "properties": {
///             "text": {
///               "$ref": "#/components/schemas/VideoInputRule"
///             },
///             "image_url": {
///               "$ref": "#/components/schemas/VideoInputRule"
///             },
///             "video_url": {
///               "$ref": "#/components/schemas/VideoInputRule"
///             },
///             "audio_url": {
///               "$ref": "#/components/schemas/VideoInputRule"
///             }
///           }
///         },
///         "controls": {
///           "type": "object",
///           "additionalProperties": false,
///           "properties": {
///             "duration": {
///               "$ref": "#/components/schemas/VideoIntegerControl"
///             },
///             "seed": {
///               "$ref": "#/components/schemas/VideoIntegerControl"
///             },
///             "frames_per_second": {
///               "$ref": "#/components/schemas/VideoIntegerControl"
///             },
///             "resolution": {
///               "$ref": "#/components/schemas/VideoChoiceControl"
///             },
///             "ratio": {
///               "$ref": "#/components/schemas/VideoChoiceControl"
///             },
///             "watermark": {
///               "$ref": "#/components/schemas/VideoBooleanControl"
///             },
///             "camera_fixed": {
///               "$ref": "#/components/schemas/VideoBooleanControl"
///             },
///             "return_last_frame": {
///               "$ref": "#/components/schemas/VideoBooleanControl"
///             },
///             "callback_url": {
///               "$ref": "#/components/schemas/VideoHttpsControl"
///             }
///           }
///         },
///         "required_controls": {
///           "type": "array",
///           "maxItems": 9,
///           "uniqueItems": true,
///           "description": "Every named control must be configured.",
///           "items": {
///             "type": "string",
///             "enum": [
///               "duration",
///               "resolution",
///               "ratio",
///               "seed",
///               "watermark",
///               "camera_fixed",
///               "return_last_frame",
///               "frames_per_second",
///               "callback_url"
///             ]
///           }
///         },
///         "exclusive_controls": {
///           "type": "array",
///           "maxItems": 32,
///           "description": "Each pair names distinct configured controls; both cannot have defaults.",
///           "items": {
///             "type": "array",
///             "minItems": 2,
///             "maxItems": 2,
///             "uniqueItems": true,
///             "items": {
///               "type": "string",
///               "enum": [
///                 "duration",
///                 "resolution",
///                 "ratio",
///                 "seed",
///                 "watermark",
///                 "camera_fixed",
///                 "return_last_frame",
///                 "frames_per_second",
///                 "callback_url"
///               ]
///             }
///           }
///         },
///         "output": {
///           "$ref": "#/components/schemas/VideoOutputSchema"
///         },
///         "callbacks_qualified": {
///           "type": "boolean",
///           "description": "Required for a callback_url declaration; separate adapter/offer qualification and callback authentication still apply."
///         }
///       }
///     },
///     "VideoInputRule": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "maximum_items",
///         "maximum_bytes",
///         "https",
///         "data_mime_types",
///         "roles",
///         "role_required"
///       ],
///       "description": "Item/count bounds cannot exceed the enclosing request limits. Non-text inputs require HTTPS or at least one allowed Base64 MIME type; required roles need at least one allowed role. Names are trimmed, control-free and limited to 256 UTF-8 bytes.",
///       "properties": {
///         "maximum_items": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 32
///         },
///         "maximum_bytes": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 16777216
///         },
///         "https": {
///           "type": "boolean"
///         },
///         "data_mime_types": {
///           "type": "array",
///           "maxItems": 16,
///           "uniqueItems": true,
///           "items": {
///             "type": "string",
///             "minLength": 1,
///             "maxLength": 256,
///             "pattern": "/"
///           }
///         },
///         "roles": {
///           "type": "array",
///           "maxItems": 16,
///           "uniqueItems": true,
///           "items": {
///             "type": "string",
///             "minLength": 1,
///             "maxLength": 256
///           }
///         },
///         "role_required": {
///           "type": "boolean"
///         }
///       }
///     },
///     "VideoIntegerControl": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "kind",
///         "minimum",
///         "maximum"
///       ],
///       "description": "Signed 64-bit integer bounds; maximum must be at least minimum and any default must lie within them. The dashboard edits exact JavaScript-safe integers only.",
///       "properties": {
///         "kind": {
///           "type": "string",
///           "const": "integer"
///         },
///         "minimum": {
///           "type": "integer",
///           "format": "int64"
///         },
///         "maximum": {
///           "type": "integer",
///           "format": "int64"
///         },
///         "default": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "format": "int64"
///         }
///       }
///     },
///     "VideoChoiceControl": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "kind",
///         "values"
///       ],
///       "description": "Values are canonical names of at most 256 UTF-8 bytes; any default must be one of them.",
///       "properties": {
///         "kind": {
///           "type": "string",
///           "const": "choice"
///         },
///         "values": {
///           "type": "array",
///           "minItems": 1,
///           "maxItems": 64,
///           "uniqueItems": true,
///           "items": {
///             "type": "string",
///             "minLength": 1,
///             "maxLength": 256
///           }
///         },
///         "default": {
///           "type": [
///             "string",
///             "null"
///           ]
///         }
///       }
///     },
///     "VideoBooleanControl": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "kind"
///       ],
///       "properties": {
///         "kind": {
///           "type": "string",
///           "const": "boolean"
///         },
///         "default": {
///           "type": [
///             "boolean",
///             "null"
///           ]
///         }
///       }
///     },
///     "VideoHttpsControl": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "kind",
///         "maximum_bytes"
///       ],
///       "properties": {
///         "kind": {
///           "type": "string",
///           "const": "https_url"
///         },
///         "maximum_bytes": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 8192
///         }
///       }
///     },
///     "VideoOutputSchema": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "specifications",
///         "estimator",
///         "estimator_revision"
///       ],
///       "description": "Optional effective output mapping for this schema revision. Requires resolution, ratio and positive duration controls, each with a default or required input. Pixel estimation requires a positive frame-rate control or an observed output frame rate. With allow_unmapped_output enabled, owner-funded generation accepts other supported combinations without an estimate. Customer-funded generation still requires a mapped pair. Estimates never establish reported usage or maximum liability. The ark-direct-v1 adapter qualifies video_tokens only; openrouter-video-v1 supports owner-funded text generation with seconds estimates and unknown reported quantity.",
///       "properties": {
///         "estimator": {
///           "type": "string",
///           "enum": [
///             "SeedancePixelsV1",
///             "OutputSecondsV1"
///           ]
///         },
///         "observed_frames_per_second": {"type":"integer","minimum":1,"maximum":4294967295,"description":"Observed output FPS for pixel estimates when no request FPS control exists. Never sent upstream."},
///         "allow_unmapped_output": {"type":"boolean","default":false,"description":"Allow owner-funded generation for otherwise supported combinations without an effective output estimate."},
///         "estimator_revision": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 256,
///           "description": "Reviewed configuration reference; at most 256 UTF-8 bytes."
///         },
///         "specifications": {
///           "type": "array",
///           "minItems": 1,
///           "maxItems": 256,
///           "items": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "resolution",
///               "ratio",
///               "width",
///               "height"
///             ],
///             "properties": {
///               "resolution": {
///                 "type": "string",
///                 "description": "Must be accepted by the configured resolution control."
///               },
///               "ratio": {
///                 "type": "string",
///                 "description": "Must be accepted by the configured ratio control; each resolution/ratio pair is unique."
///               },
///               "width": {
///                 "type": "integer",
///                 "minimum": 1,
///                 "maximum": 4294967295
///               },
///               "height": {
///                 "type": "integer",
///                 "minimum": 1,
///                 "maximum": 4294967295
///               }
///             }
///           }
///         }
///       }
///     },
///     "VendorModelInput": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "alias",
///         "upstream_model"
///       ],
///       "properties": {
///         "alias": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "pattern": "^[A-Za-z0-9._/-]+$"
///         },
///         "upstream_model": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200
///         },
///         "enabled": {
///           "type": "boolean",
///           "default": true
///         },
///         "public_catalog": {
///           "type": "boolean",
///           "default": false
///         },
///         "capabilities": {
///           "$ref": "#/components/schemas/VendorCapabilities"
///         },
///         "pricing": {
///           "$ref": "#/components/schemas/VendorRoutePricing",
///           "description": "Optional validated route pricing. Personal-owned credentials require null pricing; non-null pricing is rejected at save. Null clears pricing; omission preserves existing pricing on updates and leaves cost unknown on creates."
///         },
///         "expected_revision": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         }
///       }
///     },
///     "VendorRoutePricing": {
///       "type": [
///         "object",
///         "null"
///       ],
///       "additionalProperties": false,
///       "required": [
///         "currency",
///         "api_prompt_rate",
///         "api_completion_rate",
///         "cash_prompt_rate",
///         "cash_completion_rate",
///         "max_input_tokens"
///       ],
///       "properties": {
///         "currency": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         },
///         "api_prompt_rate": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0,
///           "description": "Currency nanounits per million tokens. JSON integer, not a decimal string. Platform procurement metadata only."
///         },
///         "api_completion_rate": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0,
///           "description": "Currency nanounits per million tokens. JSON integer, not a decimal string. Platform procurement metadata only."
///         },
///         "cash_prompt_rate": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0,
///           "description": "Currency nanounits per million tokens. JSON integer, not a decimal string. Platform procurement metadata only."
///         },
///         "cash_completion_rate": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 0,
///           "description": "Currency nanounits per million tokens. JSON integer, not a decimal string. Platform procurement metadata only."
///         },
///         "max_input_tokens": {
///           "type": "integer",
///           "format": "int64",
///           "minimum": 1,
///           "description": "Operator-attested provider token bound used for pre-dispatch liability admission; not an estimated token count."
///         },
///         "max_output_tokens": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "format": "int64",
///           "minimum": 1,
///           "description": "Optional explicit maximum output token override. When omitted or null, inherits catalog.max_completion_tokens (defaulting to 16384 when absent)."
///         }
///       },
///       "description": "Confidential route procurement configuration, separate from customer selling tariffs. max_output_tokens is optional (null/omitted inherits catalog.max_completion_tokens). Combined charges at the configured bounds must fit a signed 64-bit nanounit amount; invalid or overflowing configurations are rejected. Personal-owned credentials require null pricing."
///     }
///   }
/// }
/// ```
pub async fn list_models(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({"data":state.store.vendor_models_with_availability(id).await.map_err(ApiError::from_store)?}),
    ))
}

/// Read the provider's model catalog using its encrypted server-side
/// credential. Only a small allowlist of model metadata reaches the dashboard.
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/catalog",
///   "method": "get",
///   "operation": {
///     "operationId": "listProviderModelCatalog",
///     "summary": "Discover upstream models for a Provider API-key configuration",
///     "description": "Makes a bounded GET to the configured provider /models endpoint using the encrypted server-side credential. Anthropic uses x-api-key and anthropic-version 2023-06-01; Gemini uses x-goog-api-key and normalizes native model resource names. Both request at most 1000 models and reject an incomplete catalog rather than returning a truncated inventory. No inference request is sent. Redirects are blocked, the response body is capped at 2 MiB, and only allowlisted model IDs and catalog metadata (display name, description, context and output limits, modalities, and advertised USD token prices) are returned. Provider credentials and raw response data are never returned. Requires installation administration or an explicitly granted platform administrator. Explicit OpenRouter integrations first verify the saved credential with /key (64 KiB response bound, no identity or budget fields returned), then use /models/user?output_modalities=all; other integrations use /models. Discovery reports the effective integration and inventory scope. Catalog-read success does not verify inference, management authority, or prices. No fallback from denied credential-filtered discovery to public inventory is performed.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Provider model metadata wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "discovery"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "maxItems": 2000,
///                   "items": {
///                     "$ref": "#/components/schemas/ProviderCatalogModel"
///                   }
///                 },
///                 "discovery": {
///                   "type": "object",
///                   "required": [
///                     "integration",
///                     "inventory_scope",
///                     "credential_access",
///                     "inference_verified",
///                     "management_access",
///                     "prices"
///                   ],
///                   "properties": {
///                     "integration": {
///                       "type": "object",
///                       "description": "Effective integration identity, saved selection, source and revision."
///                     },
///                     "inventory_scope": {
///                       "type": "string",
///                       "enum": [
///                         "credential_filtered",
///                         "instance_reported"
///                       ]
///                     },
///                     "credential_access": {
///                       "type": "string",
///                       "const": "catalog_read_succeeded"
///                     },
///                     "inference_verified": {
///                       "type": "boolean",
///                       "const": false
///                     },
///                     "management_access": {
///                       "type": "string",
///                       "const": "not_checked"
///                     },
///                     "prices": {
///                       "type": "string",
///                       "const": "advertised_only"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Vendor does not exist."
///       },
///       "502": {
///         "description": "Provider rejected the credential or returned an invalid catalog or request error."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "ProviderTextPrice": {
///       "type": "object",
///       "description": "Published synchronous text rates in nanounits per million tokens, before agreements. The first band starts at zero. Preview only.",
///       "required": [
///         "source",
///         "currency",
///         "bands",
///         "write_ceiling"
///       ],
///       "properties": {
///         "source": {
///           "type": "string",
///           "format": "uri"
///         },
///         "currency": {
///           "type": "string"
///         },
///         "effective_until_epoch": {
///           "type": ["integer", "null"],
///           "description": "Exclusive end of this price in Unix seconds, if scheduled."
///         },
///         "write_ceiling": {
///           "type": "boolean"
///         },
///         "bands": {
///           "type": "array",
///           "minItems": 1,
///           "items": {
///             "type": "object",
///             "required": [
///               "minimum_input_tokens",
///               "prompt_rate",
///               "completion_rate"
///             ],
///             "properties": {
///               "cached_prompt_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$"
///               },
///               "cache_write_prompt_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$"
///               },
///               "reasoning_completion_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$"
///               },
///               "minimum_input_tokens": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$"
///               },
///               "prompt_rate": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$"
///               },
///               "completion_rate": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$"
///               }
///             }
///           }
///         }
///       }
///     },
///     "ProviderCatalogModel": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "id",
///         "name",
///         "context_length",
///         "catalog"
///       ],
///       "properties": {
///         "public_text_price": {"$ref":"#/components/schemas/ProviderTextPrice"},
///         "openrouter_text_price": {"$ref":"#/components/schemas/ProviderTextPrice","description":"Comparison only. Never a substitute for a direct provider's price."},
///         "catalog": {
///           "$ref": "#/components/schemas/CatalogMetadata"
///         },
///         "id": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "description": "Provider model ID used for inference routing."
///         },
///         "name": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 300,
///           "description": "Display name supplied by the provider."
///         },
///         "context_length": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn catalog(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let (_, result) = read_inventory(&state, id, InventoryRead::Preview).await?;
    Ok(Json(result))
}

enum InventoryRead {
    Preview,
    Import,
    Refresh,
}

/// Internal catalog reader shared by admin catalog routes and bounded background
/// metadata synchronization. Preserves SSRF, DNS, TLS, and byte-limit guards.
pub(crate) async fn read_vendor_catalog_internal(
    state: &AppState,
    id: Uuid,
) -> Result<(i64, Value), ApiError> {
    read_inventory(state, id, InventoryRead::Refresh).await
}

async fn read_inventory(
    state: &AppState,
    id: Uuid,
    purpose: InventoryRead,
) -> Result<(i64, Value), ApiError> {
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let integration = state
        .store
        .vendor_integration(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let ciphertext = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::unavailable)?;
    let api_key = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?
        .open(id, &ciphertext)
        .map_err(|_| ApiError::unavailable())?;
    // Explicit integration identity determines discovery, not the adapter or
    // hostname. A filtered listing does not establish successful inference.
    let credential_filtered = integration.effective_type == "openrouter";
    let catalog_path = if credential_filtered {
        "models/user"
    } else {
        "models"
    };
    let endpoint = format!("{}/{catalog_path}", vendor.api_base.trim_end_matches('/'));
    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(1, 5));
    let client = match crate::upstream::configured_client_for_endpoint(state, &endpoint, timeout)
        .await
    {
        Ok(client) => client,
        Err(crate::upstream::EndpointError::PrivateAddress) => {
            return Err(ApiError::upstream_message(
                "The provider endpoint resolves to a private or reserved address and was blocked. If this machine uses fake-IP DNS (198.18.0.0/15, common with Clash, Surge or Mihomo), configure real DNS resolution for the provider hostname or disable fake-IP for it.",
            ));
        }
        Err(crate::upstream::EndpointError::InvalidUrl) => {
            return Err(ApiError::upstream_message(
                "The provider endpoint URL is invalid.",
            ));
        }
        Err(crate::upstream::EndpointError::ResolutionFailed)
        | Err(crate::upstream::EndpointError::ClientConfiguration)
        | Err(crate::upstream::EndpointError::InvalidTimeout) => {
            return Err(ApiError::upstream_message(
                "The provider model catalog could not be reached.",
            ));
        }
    };
    if credential_filtered {
        // OpenRouter can return public inventory for an invalid bearer on
        // /models/user. Verify current-key identity without management APIs.
        let key_endpoint = format!("{}/key", vendor.api_base.trim_end_matches('/'));
        let mut identity = client.get(&key_endpoint).bearer_auth(&api_key)
            .header(reqwest::header::ACCEPT, "application/json").send().await
            .map_err(|_| ApiError::upstream_message("The provider credential could not be verified. Retry or use manual model setup."))?;
        if matches!(
            identity.status(),
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
        ) {
            return Err(ApiError::upstream_message(
                "The provider rejected the saved API key. Check the key and provider account access.",
            ));
        }
        if !identity.status().is_success() {
            return Err(ApiError::upstream_message(
                "The provider current-key endpoint could not verify this credential. Retry or use manual model setup.",
            ));
        }
        let mut identity_body = Vec::new();
        while let Some(chunk) = identity.chunk().await.map_err(|_| {
            ApiError::upstream_message("The provider credential response could not be read.")
        })? {
            if identity_body.len().saturating_add(chunk.len()) > 65_536 {
                return Err(ApiError::upstream_message(
                    "The provider credential response exceeds the safety limit.",
                ));
            }
            identity_body.extend_from_slice(&chunk);
        }
        let identity: Value = serde_json::from_slice(&identity_body).map_err(|_| {
            ApiError::upstream_message("The provider returned an invalid credential response.")
        })?;
        if identity["data"]["label"].as_str().is_none()
            || identity["data"]["is_free_tier"].as_bool().is_none()
        {
            return Err(ApiError::upstream_message(
                "The provider did not return a recognized current-key identity. Use manual model setup for unsupported deployments.",
            ));
        }
        // Identity may include confidential usage/budget fields. Never return it.
    }
    let catalog_adapter = if credential_filtered {
        "openrouter"
    } else {
        vendor.adapter.as_str()
    };
    let request = model_catalog_request(&client, &endpoint, catalog_adapter, &api_key);
    let request = if credential_filtered {
        request.query(&[("output_modalities", "all")])
    } else {
        request
    };
    let mut response = request.send().await.map_err(|_| {
        ApiError::upstream_message("The provider model catalog could not be reached.")
    })?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        if status == reqwest::StatusCode::FORBIDDEN
            && vendor.api_base.trim_end_matches('/') == "https://api.qnaigc.com/v1"
        {
            let body = crate::provider_rejections::bounded_body(response).await;
            if crate::provider_rejections::qiniu_chat_banned(Some(&vendor.api_base), status, &body)
            {
                return Err(ApiError::upstream_message(
                    crate::provider_rejections::QINIU_CHAT_BANNED,
                ));
            }
        }
        return Err(ApiError::upstream_message(
            "The provider rejected the saved API key. Check the key and provider account access.",
        ));
    }
    if status.is_redirection() {
        return Err(ApiError::upstream_message(
            "The provider redirected the catalog request; Niu stopped it for safety.",
        ));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ApiError::upstream_message(
            "The provider rate limited model discovery. Try again shortly.",
        ));
    }
    if !status.is_success() {
        return Err(ApiError::upstream_message(
            "The provider returned an error while listing models.",
        ));
    }

    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len().saturating_add(chunk.len()) > MAX_MODEL_CATALOG_BYTES {
                    return Err(ApiError::upstream_message(
                        "The provider model catalog exceeds Niu's 2 MiB safety limit.",
                    ));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => {
                return Err(ApiError::upstream_message(
                    "The provider model catalog could not be read.",
                ));
            }
        }
    }
    let catalog: Value = serde_json::from_slice(&body).map_err(|_| {
        ApiError::upstream_message("The provider returned an invalid model catalog.")
    })?;
    if !catalog_complete(&catalog, catalog_adapter) {
        return Err(ApiError::upstream_message(
            "The provider catalog is incomplete or invalid; Niu cannot report it as a complete inventory.",
        ));
    }
    let models = catalog_models(&catalog, catalog_adapter).ok_or_else(|| {
        ApiError::upstream_message("The provider returned an invalid model catalog.")
    })?;
    // Legacy connections may predate integration settings. The exact official
    // endpoint establishes advertised units, never credential scope or entitlement.
    let price_adapter = if vendor.api_base.trim_end_matches('/') == "https://openrouter.ai/api/v1"
        && vendor.adapter == "openrouter"
        && integration.source == "unspecified"
    {
        "openrouter"
    } else {
        integration.effective_type.as_str()
    };
    let pricing = crate::providers::adapters::find(price_adapter).map(|adapter| {
        if price_adapter == "openrouter" {
            let mut pricing = adapter.pricing(&catalog);
            pricing.observed_at_ms = crate::providers::adapters::now_ms();
            pricing
        } else {
            adapter.pricing(&serde_json::Value::Null)
        }
    });
    let qiniu_html = if vendor.api_base.trim_end_matches('/') == "https://api.qnaigc.com/v1" {
        qiniu_public_document(state, timeout).await
    } else {
        None
    };
    let qiniu_metadata = qiniu_html
        .as_deref()
        .and_then(crate::providers::adapters::qiniu_model_square_metadata);
    let data = models
        .iter()
        .filter_map(|model| {
            let id = model.get("id")?.as_str()?;
            if id.is_empty() || id.len() > 200 {
                return None;
            }
            let mut metadata =
                crate::providers::adapters::metadata(&integration.effective_type, model);
            if let Some(extra) = qiniu_metadata.as_ref().and_then(|items| items.get(id)) {
                if metadata.name.is_none() {
                    metadata.name = extra.name.clone();
                }
                if metadata.description.is_none() {
                    metadata.description = extra.description.clone();
                }
                if metadata.context_length.is_none() {
                    metadata.context_length = extra.context_length;
                }
                if metadata.max_completion_tokens.is_none() {
                    metadata.max_completion_tokens = extra.max_completion_tokens;
                }
                if metadata.input_modalities.is_empty() {
                    metadata.input_modalities = extra.input_modalities.clone();
                }
                if metadata.output_modalities.is_empty() {
                    metadata.output_modalities = extra.output_modalities.clone();
                }
                if metadata.supported_parameters.is_empty() {
                    metadata.supported_parameters = extra.supported_parameters.clone();
                }
            }
            let name = model
                .get("name")
                .or_else(|| model.get("display_name"))
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty() && name.len() <= 300)
                .or(metadata.name.as_deref())
                .unwrap_or(id);
            // An inventory may contain just IDs. The normalized metadata
            // type uses empty arrays for unknown fields. Preserve omissions
            // during refresh while honoring explicit empty lists.
            let mut catalog = json!(metadata);
            if matches!(purpose, InventoryRead::Refresh)
                && let Some(fields) = catalog.as_object_mut()
            {
                for field in [
                    "input_modalities",
                    "output_modalities",
                    "supported_parameters",
                ] {
                    if !model[field].is_array()
                        && !model["architecture"][field].is_array()
                        && fields
                            .get(field)
                            .and_then(Value::as_array)
                            .is_some_and(Vec::is_empty)
                    {
                        fields.remove(field);
                    }
                }
            }
            Some(json!({
                "id": id,
                "name": name,
                "context_length": model.get("context_length").and_then(Value::as_u64),
                "catalog": catalog,
            }))
        })
        .collect::<Vec<_>>();
    let mut result = json!({
        "data": data,
        "pricing": pricing,
        "discovery": {
            "integration": integration,
            "inventory_scope": if credential_filtered { "credential_filtered" } else { "instance_reported" },
            "credential_access": "catalog_read_succeeded",
            "inference_verified": false,
            "management_access": "not_checked",
            "prices": "advertised_only",
        }
    });
    if matches!(purpose, InventoryRead::Preview) {
        super::onboarding::preview_public_rates(
            state,
            &vendor.api_base,
            &mut result,
            qiniu_html.as_deref(),
        )
        .await;
    }
    Ok((vendor.revision, result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckModelInput {
    alias: String,
}

/// Check provider reachability and whether the configured upstream model is
/// listed. This is a bounded catalog read, not a billable inference request.
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/check",
///   "method": "post",
///   "operation": {
///     "operationId": "checkVendorModel",
///     "summary": "Check provider reachability and whether a mapped model is listed",
///     "description": "Performs a bounded GET to the provider's /models endpoint. Anthropic and Gemini use native authentication headers and a 1000-model page; absence from an incomplete page remains unknown. It does not send an inference request. Redirects are blocked, response bodies are capped at 2 MiB, and provider response content and credentials are never returned. A listed model does not prove inference entitlement or quota. Requires installation administration or an explicitly granted platform administrator.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": [
///               "alias"
///             ],
///             "properties": {
///               "alias": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 200
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Sanitized provider check result wrapped in data.",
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
///                     "status",
///                     "model",
///                     "http_status",
///                     "duration_ms",
///                     "checked_at_ms"
///                   ],
///                   "properties": {
///                     "status": {
///                       "type": "string",
///                       "enum": [
///                         "connected",
///                         "credentials_rejected",
///                         "account_chat_banned",
///                         "endpoint_unavailable",
///                         "private_endpoint_blocked",
///                         "invalid_endpoint",
///                         "redirect_blocked",
///                         "provider_rate_limited",
///                         "provider_error",
///                         "model_catalog_unavailable",
///                         "model_catalog_too_large",
///                         "invalid_model_catalog"
///                       ]
///                     },
///                     "model": {
///                       "type": "string",
///                       "enum": [
///                         "listed",
///                         "not_listed",
///                         "unknown"
///                       ]
///                     },
///                     "http_status": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ]
///                     },
///                     "duration_ms": {
///                       "type": "integer",
///                       "minimum": 0
///                     },
///                     "checked_at_ms": {
///                       "type": "integer",
///                       "minimum": 0
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid model alias."
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Model alias is not mapped to this vendor."
///       },
///       "503": {
///         "description": "Credential decryption or storage unavailable."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn check_model(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CheckModelInput>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    if input.alias.trim().is_empty() || input.alias.len() > 200 {
        return Err(ApiError::invalid_request("Invalid model alias"));
    }
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let served_model = state
        .store
        .vendor_served_models(id)
        .await
        .map_err(ApiError::from_store)?
        .into_iter()
        .find(|m| m.alias == input.alias)
        .ok_or_else(ApiError::not_found)?;
    let ciphertext = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| ApiError::invalid_request("Provider connection has no stored API key"))?;
    let api_key = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?
        .open(id, &ciphertext)
        .map_err(|_| ApiError::unavailable())?;
    let endpoint = format!("{}/models", vendor.api_base.trim_end_matches('/'));
    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(1, 5));
    let started = Instant::now();

    let client =
        match crate::upstream::configured_client_for_endpoint(&state, &endpoint, timeout).await {
            Ok(client) => client,
            Err(crate::upstream::EndpointError::PrivateAddress) => {
                return Ok(check_response(
                    "private_endpoint_blocked",
                    "unknown",
                    None,
                    started,
                ));
            }
            Err(crate::upstream::EndpointError::InvalidUrl) => {
                return Ok(check_response("invalid_endpoint", "unknown", None, started));
            }
            Err(crate::upstream::EndpointError::ResolutionFailed)
            | Err(crate::upstream::EndpointError::ClientConfiguration)
            | Err(crate::upstream::EndpointError::InvalidTimeout) => {
                return Ok(check_response(
                    "endpoint_unavailable",
                    "unknown",
                    None,
                    started,
                ));
            }
        };
    let mut response = match model_catalog_request(&client, &endpoint, &vendor.adapter, &api_key)
        .send()
        .await
    {
        Ok(response) => response,
        Err(_) => {
            return Ok(check_response(
                "endpoint_unavailable",
                "unknown",
                None,
                started,
            ));
        }
    };
    let status = response.status();
    let status_code = status.as_u16();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        if status == reqwest::StatusCode::FORBIDDEN
            && vendor.api_base.trim_end_matches('/') == "https://api.qnaigc.com/v1"
        {
            let body = crate::provider_rejections::bounded_body(response).await;
            if crate::provider_rejections::qiniu_chat_banned(Some(&vendor.api_base), status, &body)
            {
                return Ok(check_response(
                    "account_chat_banned",
                    "unknown",
                    Some(status_code),
                    started,
                ));
            }
        }
        return Ok(check_response(
            "credentials_rejected",
            "unknown",
            Some(status_code),
            started,
        ));
    }
    if status.is_redirection() {
        return Ok(check_response(
            "redirect_blocked",
            "unknown",
            Some(status_code),
            started,
        ));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Ok(check_response(
            "provider_rate_limited",
            "unknown",
            Some(status_code),
            started,
        ));
    }
    if !status.is_success() {
        let result = if status == reqwest::StatusCode::NOT_FOUND
            || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
        {
            "model_catalog_unavailable"
        } else {
            "provider_error"
        };
        return Ok(check_response(
            result,
            "unknown",
            Some(status_code),
            started,
        ));
    }

    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len().saturating_add(chunk.len()) > MAX_MODEL_CATALOG_BYTES {
                    return Ok(check_response(
                        "model_catalog_too_large",
                        "unknown",
                        Some(status_code),
                        started,
                    ));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => {
                return Ok(check_response(
                    "provider_error",
                    "unknown",
                    Some(status_code),
                    started,
                ));
            }
        }
    }
    let Ok(catalog) = serde_json::from_slice::<Value>(&body) else {
        return Ok(check_response(
            "invalid_model_catalog",
            "unknown",
            Some(status_code),
            started,
        ));
    };
    let Some(models) = catalog_models(&catalog, &vendor.adapter) else {
        return Ok(check_response(
            "invalid_model_catalog",
            "unknown",
            Some(status_code),
            started,
        ));
    };
    let listed = models.iter().any(|model| {
        model.get("id").and_then(Value::as_str) == Some(served_model.upstream_model.as_str())
    });
    Ok(check_response(
        "connected",
        if listed {
            "listed"
        } else if !catalog_complete(&catalog, &vendor.adapter) {
            "unknown"
        } else {
            "not_listed"
        },
        Some(status_code),
        started,
    ))
}

fn check_response(
    status: &str,
    model: &str,
    http_status: Option<u16>,
    started: Instant,
) -> Json<Value> {
    let checked_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64;
    Json(json!({
        "data": {
            "status": status,
            "model": model,
            "http_status": http_status,
            "duration_ms": started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            "checked_at_ms": checked_at_ms
        }
    }))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/models",
///   "method": "post",
///   "operation": {
///     "operationId": "upsertVendorModel",
///     "summary": "Create or update a model mapping with optimistic revision checks",
///     "description": "Omit expected_revision to create; provide the current revision to update. Aliases cannot be reassigned to another vendor. Disabled mappings still override static file aliases. Requires installation administration or an explicitly granted platform administrator. These platform-only route prices are procurement configuration, not customer selling tariffs. Omit pricing to preserve it on update; explicit null clears it. Changes do not rewrite previously pinned request prices.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/VendorModelInput"
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Persisted model mapping wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "$ref": "#/components/schemas/VendorModel"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid alias, capabilities or pricing."
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Vendor does not exist."
///       },
///       "409": {
///         "description": "Stale revision, existing alias or different vendor ownership."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn upsert_model(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(mut input): Json<ModelInput>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if input.expected_revision.is_some() && input.pricing.is_none() {
        let previous = state
            .store
            .vendor_route(&input.alias)
            .await
            .map_err(ApiError::from_store)?;
        if let Some(previous) = previous {
            if previous.vendor.id != id {
                return Err(ApiError::from_store(niu_storage::StoreError::Conflict));
            }
            input.pricing = Some(previous.model.pricing);
        }
    }
    validate_model(
        &input.alias,
        make_model(
            &vendor.adapter,
            &vendor.api_base,
            &input.upstream_model,
            input.capabilities.clone(),
            input.pricing.clone().flatten(),
        )?,
    )?;
    let model = state
        .store
        .upsert_vendor_model(id, input.storage())
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":model})))
}

/// Explicit metadata refresh; discovery GET stays read-only.
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/catalog",
///   "method": "post",
///   "operation": {
///     "operationId": "refreshProviderCatalogMetadata",
///     "summary": "Refresh descriptive metadata for existing vendor model mappings",
///     "description": "Fetches the bounded provider catalog and updates matching upstream IDs only. Preserves administrator-edited display names, aliases, routing, capability declarations and billing prices. Increments revisions when metadata changes. Omitted limits, modalities and supported parameters keep their existing values per alias. Display-only edits retain serving evidence. Changes to protocol capabilities or modality declarations require fresh evidence. Missing provider models are retained. Requires installation administration or an explicitly granted platform administrator.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Number of updated mappings.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "properties": {
///                 "updated": {
///                   "type": "integer",
///                   "minimum": 0
///                 }
///               },
///               "required": [
///                 "updated"
///               ]
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Vendor does not exist."
///       },
///       "409": {
///         "description": "Configuration changed during catalog retrieval; no metadata was updated. Retry against the current configuration."
///       },
///       "502": {
///         "description": "Provider catalog unavailable or invalid."
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       }
///     },
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn refresh_catalog(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let (revision, result) = read_vendor_catalog_internal(&state, id).await?;
    let entries = result["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| Some((entry["id"].as_str()?.to_owned(), entry["catalog"].clone())))
        .collect();
    let updated = state
        .store
        .refresh_vendor_catalog(id, revision, entries)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"updated": updated})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierAssociation {
    supplier_id: Uuid,
    expected_revision: i64,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/supplier",
///   "method": "get",
///   "operation": {
///     "operationId": "getConfigurationProvider",
///     "summary": "Read the Provider owning an API configuration",
///     "description": "Installation credential or explicitly granted platform administrator required. Provider membership and customer ownership alone do not grant access. Returns the Provider identity and name, or null when no association exists, including an unknown configuration. Never returns credentials or procurement values.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "id",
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
///         "description": "Provider association or null.",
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
///                       "type": "null"
///                     },
///                     {
///                       "type": "object",
///                       "required": [
///                         "id",
///                         "name"
///                       ],
///                       "properties": {
///                         "id": {
///                           "type": "string",
///                           "format": "uuid"
///                         },
///                         "name": {
///                           "type": "string"
///                         }
///                       }
///                     }
///                   ]
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid or missing administrative credential."
///       },
///       "403": {
///         "description": "Installation administration required."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn supplier(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let data = state
        .store
        .vendor_supplier(id)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/supplier",
///   "method": "put",
///   "operation": {
///     "operationId": "associateConfigurationProvider",
///     "summary": "Associate an API configuration with a Provider",
///     "description": "Installation credential or explicitly granted platform administrator required. Provider membership and customer ownership alone do not grant access. Atomic and audited. The first association requires the current configuration revision. Repeating the same Provider association is idempotent even with the original revision and does not increment it again. A different Provider cannot take over an existing association. Deleted Providers cannot receive configurations. Association and deletion serialize: once ownership commits, deletion returns 409. Does not activate, qualify or price an offer.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "id",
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
///             "additionalProperties": false,
///             "required": [
///               "supplier_id",
///               "expected_revision"
///             ],
///             "properties": {
///               "supplier_id": {
///                 "type": "string",
///                 "format": "uuid"
///               },
///               "expected_revision": {
///                 "type": "integer",
///                 "format": "int64",
///                 "description": "Current configuration revision for a first association; ignored on an identical existing association."
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "204": {
///         "description": "Association established or already present; no response body."
///       },
///       "409": {
///         "description": "Unknown or deleted Provider, unknown configuration, stale first-association revision, conflicting offer ownership or attempted reassignment."
///       },
///       "422": {
///         "description": "Malformed request fields or unknown properties."
///       },
///       "401": {
///         "description": "Invalid or missing administrative credential."
///       },
///       "403": {
///         "description": "Installation administration required."
///       },
///       "503": {
///         "description": "Storage unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn associate_supplier(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<SupplierAssociation>,
) -> Result<StatusCode, ApiError> {
    installation(&state, &headers).await?;
    state
        .store
        .associate_vendor_supplier(id, input.supplier_id, input.expected_revision)
        .await
        .map_err(ApiError::from_store)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetManagementInput {
    expected_revision: i64,
    upstream_project: String,
    access_key: String,
    secret_key: String,
}

pub async fn asset_management_configuration(
    State(state): State<AppState>,
    Path(vendor): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    state
        .store
        .vendor(vendor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let configured = state
        .store
        .asset_management_configuration(vendor)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({"data":configured.map(|(revision,upstream_project,configured)| json!({"revision":revision,"upstream_project":upstream_project,"configured":configured,"dispatch_available":false}))}),
    ))
}

pub async fn configure_asset_management(
    State(state): State<AppState>,
    Path(vendor): Path<Uuid>,
    headers: HeaderMap,
    input: Result<Json<AssetManagementInput>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let Json(input) = input.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::request_too_large()
        } else {
            ApiError::invalid_request("Invalid asset management configuration")
        }
    })?;
    let revision = input
        .expected_revision
        .checked_add(1)
        .filter(|revision| *revision > 0)
        .ok_or_else(|| ApiError::invalid_request("Invalid asset management revision"))?;
    let configuration = state
        .store
        .vendor(vendor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let origin = url::Url::parse(&configuration.api_base)
        .map_err(|_| ApiError::invalid_request("A direct Ark account is required"))?;
    if !niu_media::providers::volcengine::is_direct_ark_https_origin(&origin) {
        return Err(ApiError::invalid_request(
            "A direct Ark account is required",
        ));
    }
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(|| ApiError::invalid_request("Credential encryption is unavailable"))?;
    let encrypted = cipher
        .seal_asset_management(
            vendor,
            revision,
            &input.upstream_project,
            &input.access_key,
            &input.secret_key,
        )
        .map_err(|_| {
            ApiError::invalid_request("Invalid asset management credentials or binding")
        })?;
    let revision = state
        .store
        .save_asset_management_credential_bound(
            vendor,
            configuration.revision,
            input.expected_revision,
            &input.upstream_project,
            &encrypted,
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({"data":{"revision":revision,"upstream_project":input.upstream_project,"configured":true,"dispatch_available":false}}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeAssetManagementInput {
    expected_revision: i64,
    #[serde(default)]
    erase_history: bool,
    #[serde(default)]
    confirm_erase: bool,
}

pub async fn revoke_asset_management(
    State(state): State<AppState>,
    Path(vendor): Path<Uuid>,
    headers: HeaderMap,
    input: Result<Json<RevokeAssetManagementInput>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let Json(input) = input.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::request_too_large()
        } else {
            ApiError::invalid_request("Invalid asset management revocation")
        }
    })?;
    if input.erase_history && !input.confirm_erase {
        return Err(ApiError::invalid_request(
            "Explicit confirmation is required to erase stored asset credentials",
        ));
    }
    let erased = state
        .store
        .revoke_asset_management_credentials(vendor, input.expected_revision, input.erase_history)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({"data":{"revision":input.expected_revision,"configured":false,"dispatch_available":false,"erased_revisions":erased}}),
    ))
}

/// Explicit discovery and atomic import for an already saved Provider connection.
/// ```openapi
/// {"path":"/api/v1/admin/providers/connections/{id}/import","method":"post","operation":{"operationId":"importPersonalProviderModels","security":[{"bearerAuth":[]}],"summary":"Discover and import Provider models","description":"Platform administration required. Reads the bounded upstream catalog, then atomically creates missing model mappings. Owner-funded mappings are enabled; shared commercial mappings start disabled and unpriced. Existing mappings, disabled choices, prices and grants are preserved. Aliases already occupied by another Provider or route pool are deterministically disambiguated so multi-provider imports never fail on shared model names. No inference or payment is performed. Catalog access is not inference verification or selling eligibility. Credential revision conflicts abort the import; retry is safe and adds only missing upstream IDs.","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string","format":"uuid"}}],"responses":{"200":{"description":"Import counts and discovery evidence."},"400":{"description":"Unsupported catalog identifiers."},"409":{"description":"Connection changed concurrently during import; no models imported."},"502":{"description":"Upstream catalog read failed; saved connection is retained."}},"x-niu-implementation":"implemented"}}
/// ```
pub async fn import_models(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let supplier = state
        .store
        .vendor_supplier(id)
        .await
        .map_err(ApiError::from_store)?;
    let (revision, result) = read_inventory(&state, id, InventoryRead::Import).await?;
    let prefix = resolve_import_prefix(supplier.as_ref(), &vendor.name);
    let data = result["data"]
        .as_array()
        .ok_or_else(ApiError::unavailable)?;
    // Discovery order is upstream-defined. Alias planning is sorted so the same
    // catalog yields the same aliases regardless of listing order, and a
    // basename collision is resolved within the batch instead of aborting the
    // whole import with an alias conflict.
    let mut catalogs = std::collections::BTreeMap::new();
    for model in data {
        let upstream = model["id"].as_str().ok_or_else(ApiError::unavailable)?;
        catalogs.entry(upstream).or_insert(&model["catalog"]);
    }
    let upstreams = catalogs.keys().copied().collect::<Vec<_>>();
    let aliases = plan_imported_model_aliases(&prefix, &upstreams);
    let mut entries = Vec::with_capacity(aliases.len());
    for (upstream, alias) in aliases {
        let capabilities =
            imported_model_capabilities(&vendor.adapter, &upstream, catalogs[upstream.as_str()]);
        validate_model(
            &alias,
            make_model(
                &vendor.adapter,
                &vendor.api_base,
                &upstream,
                capabilities.clone(),
                None,
            )?,
        )?;
        entries.push(niu_storage::VendorModelInput {
            alias,
            upstream_model: upstream,
            public_catalog: false,
            enabled: true,
            capabilities,
            pricing: None,
            expected_revision: None,
        });
    }
    let imported = state
        .store
        .import_discovered_vendor_models(id, revision, entries)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({"data":{"imported":imported,"discovered":data.len()},"discovery":result["discovery"]}),
    ))
}

const MAX_MODEL_ALIAS_BYTES: usize = 200;
const MAX_ALIAS_PREFIX_BYTES: usize = 48;

/// Resolve the canonical model-alias namespace for a connection import.
/// Connections owned by a Provider business always use the Provider's slug (or
/// Provider name if slug is absent) so API-key labels never leak into model IDs.
fn resolve_import_prefix(supplier: Option<&Value>, vendor_name: &str) -> String {
    let source = supplier
        .and_then(|owner| {
            owner["slug"]
                .as_str()
                .filter(|slug| !slug.trim().is_empty())
                .or_else(|| {
                    owner["name"]
                        .as_str()
                        .filter(|name| !name.trim().is_empty())
                })
        })
        .unwrap_or(vendor_name);
    vendor_alias_prefix(source)
}

/// Provider names are display labels, not identifiers. Derive a readable,
/// ASCII-safe namespace without depending on the caller's punctuation.
fn vendor_alias_prefix(name: &str) -> String {
    let mut prefix = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            prefix.push(character.to_ascii_lowercase());
        } else if !prefix.is_empty() && !prefix.ends_with('-') {
            prefix.push('-');
        }
    }
    while prefix.ends_with('-') {
        prefix.pop();
    }
    if prefix.is_empty() {
        prefix.push_str("provider");
    }
    prefix.truncate(MAX_ALIAS_PREFIX_BYTES);
    while prefix.ends_with('-') {
        prefix.pop();
    }
    prefix
}

fn normalize_alias_segment(segment: &str) -> String {
    let mut normalized = String::new();
    for character in segment.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_') {
            normalized.push(character.to_ascii_lowercase());
        } else if !normalized.is_empty() && !normalized.ends_with('-') {
            normalized.push('-');
        }
    }
    while normalized.ends_with('-') {
        normalized.pop();
    }
    normalized
}

/// The upstream path is metadata only; it is never rewritten for dispatch.
/// Slash-separated maker namespaces become alias components so a repeated maker
/// prefix can be recognized instead of copied into the public alias.
fn alias_path(upstream: &str) -> Vec<String> {
    let mut path = upstream
        .split('/')
        .map(normalize_alias_segment)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if path.is_empty() {
        path.push(format!("model-{}", short_alias_hash(upstream)));
    }
    path
}

fn short_alias_hash(value: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(value.as_bytes())
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn model_alias_with_suffix(base: &str, suffix: usize, upstream: &str) -> String {
    let numeric = if suffix == 0 {
        String::new()
    } else {
        format!("-{suffix}")
    };
    let candidate = format!("{base}{numeric}");
    if candidate.len() <= MAX_MODEL_ALIAS_BYTES {
        return candidate;
    }
    // Keep collision suffixes and a stable upstream digest when a long ID must
    // be shortened; truncating alone could make distinct models indistinguishable.
    let tail = format!("{numeric}-{}", short_alias_hash(upstream));
    let mut head = base
        .chars()
        .take(MAX_MODEL_ALIAS_BYTES.saturating_sub(tail.len()))
        .collect::<String>();
    while head.ends_with(['-', '.', '_']) {
        head.pop();
    }
    if head.is_empty() {
        head.push_str("model");
    }
    format!("{head}{tail}")
}

/// Plan one alias per unique upstream ID. The preferred alias is
/// `provider/model-basename`; if that basename is shared, a compact full upstream
/// path is used, then a numeric suffix. Sorting by path complexity and upstream
/// ID makes the assignment independent of catalog order.
fn plan_imported_model_aliases(prefix: &str, upstreams: &[&str]) -> Vec<(String, String)> {
    let prefix = vendor_alias_prefix(prefix);
    let mut unique = upstreams.to_vec();
    unique.sort_unstable();
    unique.dedup();
    let mut ordered = unique
        .into_iter()
        .map(|upstream| (alias_path(upstream).len(), upstream))
        .collect::<Vec<_>>();
    ordered.sort_unstable_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(right.1)));
    let mut used = std::collections::BTreeSet::new();
    let mut planned = Vec::with_capacity(ordered.len());
    let candidate_count = ordered.len();
    for (_, upstream) in ordered {
        let mut path = alias_path(upstream);
        if path.first().is_some_and(|segment| segment == &prefix) {
            path.remove(0);
        }
        if path.is_empty() {
            path.push("model".to_owned());
        }
        let preferred = format!("{prefix}/{}", path[path.len() - 1]);
        let compact = format!("{prefix}/{}", path.join("-"));
        let mut candidates = vec![preferred];
        if candidates[0] != compact {
            candidates.push(compact);
        }
        let mut chosen = None;
        'candidate: for candidate in candidates {
            for suffix in 0..=candidate_count {
                let alias = model_alias_with_suffix(&candidate, suffix, upstream);
                if used.insert(alias.clone()) {
                    chosen = Some(alias);
                    break 'candidate;
                }
            }
        }
        // The bounded suffix search always finds a free candidate; the fallback
        // only keeps the function panic-free if that invariant ever changes.
        let alias = match chosen {
            Some(alias) => alias,
            None => {
                let mut fallback = format!("{prefix}/model-{}", short_alias_hash(upstream));
                while !used.insert(fallback.clone()) {
                    fallback.push_str("-x");
                }
                fallback
            }
        };
        planned.push((upstream.to_owned(), alias));
    }
    planned
}

/// Imported capabilities honor explicit upstream `supported_parameters` when
/// provided (e.g. OpenRouter), and default-enable standard Chat capabilities
/// (`supports_tool_calls`, `supports_streaming_tool_calls`,
/// `supports_structured_output`) for OpenAI-compatible Chat models whose
/// `/v1/models` response omits `supported_parameters` (e.g. OpenAI, Qiniu,
/// DeepSeek, BabelArk, FastRouter, custom gateways). Non-chat modalities
/// (embeddings, video, audio, image-only, rerank) and native adapters keep
/// Chat capability flags off.
pub(super) fn imported_model_capabilities(
    adapter: &str,
    upstream_model: &str,
    catalog: &Value,
) -> Value {
    let openai_compatible_adapter = matches!(adapter, "openai" | "openrouter");
    let declares_embedding_output = catalog["output_modalities"]
        .as_array()
        .is_some_and(|modes| {
            modes.iter().any(|m| {
                m.as_str().is_some_and(|value| {
                    matches!(
                        value.to_ascii_lowercase().as_str(),
                        "embedding" | "embeddings"
                    )
                })
            })
        });
    let is_embedding_model = openai_compatible_adapter
        && (declares_embedding_output || niu_media::has_embedding_modality_token(upstream_model));
    let non_text_output = catalog["output_modalities"]
        .as_array()
        .is_some_and(|modes| {
            !modes.is_empty() && !modes.iter().any(|m| m.as_str() == Some("text"))
        });
    let openai_compatible_chat = openai_compatible_adapter
        && !is_embedding_model
        && !non_text_output
        && !niu_media::has_non_chat_modality_token(upstream_model);
    let openrouter_chat = adapter == "openrouter" && openai_compatible_chat;
    let messages = openrouter_chat
        || (adapter == "anthropic"
            && !non_text_output
            && !declares_embedding_output
            && !niu_media::has_non_chat_modality_token(upstream_model));
    let declared_parameters = catalog["supported_parameters"]
        .as_array()
        .filter(|parameters| !parameters.is_empty());
    let advertised = |parameter: &str| {
        declared_parameters.is_some_and(|parameters| {
            parameters.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|value| value.eq_ignore_ascii_case(parameter))
            })
        })
    };
    let tool_calls = openai_compatible_chat;
    let streaming_tool_calls = openai_compatible_chat;
    let structured_output = openai_compatible_chat;
    // OpenRouter natively serves `/api/v1/responses` and `/api/v1/messages`
    // across text Chat models even though `/v1/models` omits them from
    // `supported_parameters`. Generic OpenAI-compatible gateways still require
    // an explicit upstream declaration for `/responses`.
    let responses = openrouter_chat
        || (openai_compatible_adapter && !is_embedding_model && advertised("responses"));
    json!({
        "catalog": catalog,
        "supports_tool_calls": tool_calls,
        "supports_streaming_tool_calls": streaming_tool_calls,
        "supports_structured_output": structured_output,
        "supports_embeddings": is_embedding_model,
        "supports_embedding_dimensions": is_embedding_model,
        "supports_embedding_base64": is_embedding_model,
        "supports_responses": responses,
        "supports_messages": messages,
        "supports_messages_streaming": messages,
        "supports_messages_tools": messages,
        "supports_messages_streaming_tools": messages
    })
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ProbeModelHealthInput {
    #[serde(default)]
    aliases: Option<Vec<String>>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    expected_revision: Option<i64>,
    #[serde(default)]
    probe_budget_authorized: bool,
    #[serde(default)]
    probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    probe_budget_currency: super::onboarding::ProbeCurrency,
    #[serde(default)]
    idempotency_key: Option<Uuid>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ClearModelHealthQuery {
    #[serde(default)]
    #[allow(dead_code)]
    alias: Option<String>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/health",
///   "method": "get",
///   "operation": {
///     "operationId": "listVendorModelHealth",
///     "summary": "List per-model upstream health observations for a Provider connection",
///     "description": "Platform administration required. Returns recorded per-model health entries (refused 403, region_unavailable 451/403, rate_limited 429, not_found 404, or verified healthy) for this upstream API-key connection, including cooldown/backoff vs awaiting_verification status and automatic recovery state. Credentials are never returned.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "id",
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
///         "description": "Recorded per-model health entries wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "recovery": {
///                   "type": [
///                     "object",
///                     "null"
///                   ],
///                   "required": [
///                     "version",
///                     "active",
///                     "currency",
///                     "cap_nanos",
///                     "allocated_nanos",
///                     "expires_at"
///                   ],
///                   "properties": {
///                     "version": {
///                       "type": "integer",
///                       "minimum": 0
///                     },
///                     "active": {
///                       "type": "boolean"
///                     },
///                     "currency": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "enum": [
///                         "USD",
///                         "CNY",
///                         null
///                       ]
///                     },
///                     "cap_nanos": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "maximum": 50000000
///                     },
///                     "allocated_nanos": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "maximum": 50000000
///                     },
///                     "expires_at": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     }
///                   }
///                 },
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "$ref": "#/components/schemas/VendorModelHealthEntry"
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid or expired administrative credential."
///       },
///       "403": {
///         "description": "Platform administration permission required."
///       },
///       "404": {
///         "description": "Provider connection does not exist."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "VendorModelHealthEntry": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "vendor_id",
///         "model_alias",
///         "status",
///         "http_status",
///         "consecutive_failures",
///         "last_checked_at",
///         "unhealthy_until",
///         "active_unhealthy",
///         "cooling_down",
///         "awaiting_verification",
///         "auto_recheck_state"
///       ],
///       "properties": {
///         "vendor_id": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "model_alias": {
///           "type": "string"
///         },
///         "status": {
///           "type": "string",
///           "enum": [
///             "healthy",
///             "refused",
///             "not_found",
///             "region_unavailable",
///             "rate_limited"
///           ]
///         },
///         "http_status": {
///           "type": [
///             "integer",
///             "null"
///           ]
///         },
///         "consecutive_failures": {
///           "type": "integer",
///           "minimum": 0
///         },
///         "last_checked_at": {
///           "type": "string",
///           "format": "date-time"
///         },
///         "last_failure_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "unhealthy_until": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "retry_after_seconds": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         },
///         "retry_after_until": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "retry_after_remaining_seconds": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1
///         },
///         "active_unhealthy": {
///           "type": "boolean"
///         },
///         "cooling_down": {
///           "type": "boolean"
///         },
///         "awaiting_verification": {
///           "type": "boolean"
///         },
///         "recovered_at": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "format": "date-time"
///         },
///         "recovery_evidence_source": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "auto_recheck_state": {
///           "type": "string"
///         },
///         "auto_recheck_blocked_reason": {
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
pub async fn list_model_health(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let data = state
        .store
        .list_vendor_model_health(id)
        .await
        .map_err(ApiError::from_store)?;
    let recovery = state
        .store
        .rate_recovery(id)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": data, "recovery":recovery })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RateRecoveryInput {
    expected_revision: i64,
    expected_version: i64,
    authorize_rate_recovery: bool,
    currency: super::onboarding::ProbeCurrency,
    cap_nanos: i64,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/recovery",
///   "method": "put",
///   "operation": {
///     "operationId": "setProviderRateRecovery",
///     "x-niu-implementation": "implemented",
///     "summary": "Authorize or revoke bounded HTTP 429 recovery for one Provider key",
///     "description": "Platform administrators only. Authorize a separate 24-hour total of reserved verification bounds across enabled models on this credential revision. Only after rate-limit waits. Use the version from GET health. Set authorize_rate_recovery false and cap_nanos zero to revoke future reservations. No automatic renewal or reuse of single-run budgets.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "id",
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
///               "expected_revision",
///               "expected_version",
///               "authorize_rate_recovery",
///               "currency",
///               "cap_nanos"
///             ],
///             "properties": {
///               "expected_revision": {
///                 "type": "integer",
///                 "minimum": 1
///               },
///               "expected_version": {
///                 "type": "integer",
///                 "minimum": 0
///               },
///               "authorize_rate_recovery": {
///                 "type": "boolean"
///               },
///               "currency": {
///                 "type": "string",
///                 "enum": [
///                   "USD",
///                   "CNY"
///                 ]
///               },
///               "cap_nanos": {
///                 "type": "integer",
///                 "minimum": 0,
///                 "maximum": 50000000
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Current recovery decision",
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
///                     "version",
///                     "active",
///                     "currency",
///                     "cap_nanos",
///                     "allocated_nanos",
///                     "expires_at"
///                   ],
///                   "properties": {
///                     "version": {
///                       "type": "integer",
///                       "minimum": 0
///                     },
///                     "active": {
///                       "type": "boolean"
///                     },
///                     "currency": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "enum": [
///                         "USD",
///                         "CNY",
///                         null
///                       ]
///                     },
///                     "cap_nanos": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "maximum": 50000000
///                     },
///                     "allocated_nanos": {
///                       "type": "integer",
///                       "minimum": 0,
///                       "maximum": 50000000
///                     },
///                     "expires_at": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "date-time"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid authorization or limit"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Platform administrator required"
///       },
///       "409": {
///         "description": "Key or decision changed, or key not eligible"
///       }
///     }
///   }
/// }
/// ```
pub async fn set_rate_recovery(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let actor = match state.authorize_platform_headers(&headers).await? {
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
    };
    let input: RateRecoveryInput = serde_json::from_slice(&body)
        .map_err(|_| ApiError::invalid_request("Invalid recovery authorization"))?;
    if !(0..=MAX_PROTOCOL_PROBE_BUDGET_CAP_NANOS).contains(&input.cap_nanos)
        || input.authorize_rate_recovery != (input.cap_nanos > 0)
        || input.expected_version < 0
        || input.expected_revision < 1
    {
        return Err(ApiError::invalid_request(
            "Invalid recovery limit or decision",
        ));
    }
    state
        .store
        .set_rate_recovery(
            id,
            input.expected_revision,
            input.expected_version,
            input.currency.code(),
            input.cap_nanos,
            actor,
        )
        .await
        .map_err(ApiError::from_store)?;
    let data = state
        .store
        .rate_recovery(id)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/health",
///   "method": "post",
///   "operation": {
///     "operationId": "probeVendorModelHealth",
///     "summary": "Run a budgeted, idempotent live verification probe on enabled models of a Provider connection",
///     "description": "Platform administration required. Requires explicit probe_budget_authorized=true, a client-supplied idempotency_key (body or Idempotency-Key header), verified procurement pricing, and a verifiable conservative pre-dispatch cost upper bound within probe_budget_cap_nanos (default 2000000 nanos = $0.002). Every dispatched probe is reserved and settled in vendor_onboarding_job_probes and platform_probe_expenses; replays with the same idempotency_key return durable results without re-sending upstream requests. Only strictly validated execution results (valid body, usage, and matching response model) recover isolated models; unverified 2xx or uncertain executions never mark a model healthy. For free read-only catalog checks without inference charges, call POST /api/v1/admin/providers/connections/{id}/check.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}}
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["probe_budget_authorized", "idempotency_key"],
///             "properties": {
///               "aliases": {
///                 "type": "array",
///                 "maxItems": 50,
///                 "items": {"type": "string", "minLength": 1, "maxLength": 200}
///               },
///               "limit": {
///                 "type": "integer",
///                 "minimum": 1,
///                 "maximum": 50
///               },
///               "expected_revision": {
///                 "type": "integer",
///                 "minimum": 1
///               },
///               "probe_budget_authorized": {
///                 "type": "boolean"
///               },
///               "probe_budget_currency": {"type":"string","enum":["USD","CNY"],"default":"USD"},
///               "probe_budget_cap_nanos": {
///                 "type": "integer",
///                 "minimum": 0,
///                 "maximum": 50000000
///               },
///               "idempotency_key": {
///                 "type": "string",
///                 "format": "uuid"
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Budgeted per-model probe summary and expense accounting wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["job_id", "replayed", "probed", "healthy", "unhealthy", "skipped", "probe_budget_cap_nanos", "probe_spent_nanos", "results"],
///                   "properties": {
///                     "job_id": {"type": "string", "format": "uuid"},
///                     "replayed": {"type": "boolean"},
///                     "probed": {"type": "integer", "minimum": 0},
///                     "healthy": {"type": "integer", "minimum": 0},
///                     "unhealthy": {"type": "integer", "minimum": 0},
///                     "skipped": {"type": "integer", "minimum": 0},
///                     "probe_budget_cap_nanos": {"type": "integer", "minimum": 0},
///                     "probe_spent_nanos": {"type": "integer", "minimum": 0},
///                     "results": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": ["alias", "upstream_model", "status", "http_status", "duration_ms"],
///                         "properties": {
///                           "alias": {"type": "string"},
///                           "upstream_model": {"type": "string"},
///                           "status": {"type": "string", "enum": ["healthy", "refused", "region_unavailable", "not_found", "credentials_rejected", "rate_limited", "capability_unconfirmed", "uncertain", "skipped_unpriced", "skipped_unbounded", "skipped_budget_exhausted", "skipped_retry_after_active", "error"]},
///                           "http_status": {"type": ["integer", "null"]},
///                           "duration_ms": {"type": "integer", "minimum": 0},
///                           "reserved_bound_nanos": {"type": ["integer", "null"]},
///                           "actual_cost_nanos": {"type": ["integer", "null"]},
///                           "retry_after_seconds": {"type": ["integer", "null"]},
///                           "retry_after_until": {"type": ["string", "null"], "format": "date-time"}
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
///       "400": {"description": "Missing probe_budget_authorized=true, missing idempotency_key, invalid payload, or connection has no stored API key."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Provider connection does not exist."},
///       "409": {"description": "Expected credential revision mismatch, idempotency key reused with different target/parameters, or probe job already running."},
///       "429": {"description": "An explicit upstream Retry-After wait window is still active for the target credential/models; probing is blocked until it elapses."},
///       "503": {"description": "Credential decryption or storage unavailable."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn probe_model_health(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = match authorization {
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
    };
    let input: ProbeModelHealthInput = if body.is_empty() {
        ProbeModelHealthInput::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| ApiError::invalid_request("Invalid health probe payload"))?
    };
    if !input.probe_budget_authorized {
        return Err(ApiError::probe_budget_required(
            "Live model health verification requires explicit probe_budget_authorized: true, probe_budget_cap_nanos, and an idempotency_key. Use POST /api/v1/admin/providers/connections/{id}/check for free read-only catalog inspection.",
        ));
    }
    let idempotency_key = input
        .idempotency_key
        .or_else(|| {
            headers
                .get("idempotency-key")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| Uuid::parse_str(s.trim()).ok())
        })
        .ok_or_else(|| {
            ApiError::invalid_request(
                "Live model health verification requires an idempotency_key (UUID in body or Idempotency-Key header) to prevent duplicate probe charges.",
            )
        })?;
    let budget_cap_nanos = input
        .probe_budget_cap_nanos
        .unwrap_or(DEFAULT_PROTOCOL_PROBE_BUDGET_CAP_NANOS);
    if !(0..=MAX_PROTOCOL_PROBE_BUDGET_CAP_NANOS).contains(&budget_cap_nanos) {
        return Err(ApiError::invalid_request(
            "probe_budget_cap_nanos must be between 0 and 50000000",
        ));
    }
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if let Some(expected) = input.expected_revision
        && expected != vendor.revision
    {
        return Err(ApiError::conflict_message(
            "Credential revision changed before verification started; refresh and retry.",
        ));
    }
    if !vendor.has_credential {
        return Err(ApiError::invalid_request(
            "Provider connection has no stored API key",
        ));
    }
    let ciphertext = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| ApiError::invalid_request("Provider connection has no stored API key"))?;
    let api_key = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?
        .open(id, &ciphertext)
        .map_err(|_| ApiError::unavailable())?;

    let all_models = state
        .store
        .vendor_served_models(id)
        .await
        .map_err(ApiError::from_store)?;
    let limit = input.limit.unwrap_or(50).clamp(1, 50);
    let targets: Vec<niu_storage::VendorModelView> = if let Some(ref aliases) = input.aliases {
        if aliases.len() > 50 {
            return Err(ApiError::invalid_request(
                "At most 50 aliases may be probed in one request",
            ));
        }
        let wanted: std::collections::BTreeSet<&str> = aliases.iter().map(String::as_str).collect();
        all_models
            .into_iter()
            .filter(|m| wanted.contains(m.alias.as_str()))
            .take(limit)
            .collect()
    } else {
        all_models
            .into_iter()
            .filter(|m| {
                m.enabled
                    && m.capabilities.get("video_schema").is_none()
                    && m.capabilities
                        .get("supports_embeddings")
                        .and_then(Value::as_bool)
                        != Some(true)
            })
            .take(limit)
            .collect()
    };

    // Respect explicit upstream hard Retry-After wait windows across ALL probe
    // entrypoints: NEVER dispatch a paid probe before upstream's Retry-After elapses!
    // (Local backoff without an upstream Retry-After still permits explicit admin verification.)
    if let Some((rem, until)) = state
        .store
        .active_upstream_retry_after_wait(id, None)
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::upstream_retry_after_active(
            u32::try_from(rem).unwrap_or(1),
            &until,
        ));
    }
    let mut ready_targets = Vec::with_capacity(targets.len());
    let mut blocked_retry_after_targets: Vec<(niu_storage::VendorModelView, i32, String)> =
        Vec::new();
    for model in targets {
        if let Some((rem, until)) = state
            .store
            .active_upstream_retry_after_wait(id, Some(&model.alias))
            .await
            .map_err(ApiError::from_store)?
        {
            blocked_retry_after_targets.push((model, rem, until));
        } else {
            ready_targets.push(model);
        }
    }
    if ready_targets.is_empty() && !blocked_retry_after_targets.is_empty() {
        let (_, rem, until) = blocked_retry_after_targets
            .iter()
            .min_by_key(|(_, rem, _)| *rem)
            .cloned()
            .unwrap_or_else(|| blocked_retry_after_targets[0].clone());
        return Err(ApiError::upstream_retry_after_active(
            u32::try_from(rem).unwrap_or(1),
            &until,
        ));
    }

    let personal_owner = state
        .store
        .personal_vendor_organization(id)
        .await
        .map_err(ApiError::from_store)?;
    let probe_payer = if personal_owner.is_some() {
        "owner_account"
    } else {
        "platform"
    };
    let requested_aliases_for_fp: Option<Vec<String>> = input.aliases.as_ref().map(|aliases| {
        let mut sorted: Vec<String> = aliases.to_vec();
        sorted.sort();
        sorted.dedup();
        sorted
    });
    let request_fingerprint = {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(
            json!({
                "vendor_id": id,
                "vendor_revision": vendor.revision,
                "aliases": requested_aliases_for_fp,
                "target_aliases": ready_targets.iter().map(|m| (&m.alias, &m.upstream_model)).collect::<Vec<_>>(),
                "limit": limit,
                "probe_budget_cap_nanos": budget_cap_nanos,
                "probe_payer": probe_payer,
            })
            .to_string()
            .as_bytes(),
        );
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(digest.len() * 2);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    };

    let lease_owner = format!("health-probe-{}", Uuid::new_v4());
    let job = match state
        .store
        .begin_health_probe_job(niu_storage::BeginHealthProbeJobInput {
            vendor_id: id,
            provider_id: None,
            job_kind: "health_probe",
            expected_vendor_revision: Some(vendor.revision),
            probe_budget_authorized: true,
            probe_budget_cap_nanos: budget_cap_nanos,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer,
            lease_owner: &lease_owner,
            idempotency_key,
            request_fingerprint: &request_fingerprint,
            actor,
        })
        .await
        .map_err(ApiError::from_store)?
    {
        niu_storage::HealthProbeJobStart::Created(job) => job,
        niu_storage::HealthProbeJobStart::Existing(existing) => {
            if existing.status == "running" {
                return Err(ApiError::conflict_message(
                    "A health verification job with this idempotency_key is already running.",
                ));
            }
            let mut snapshot = existing.coverage_diff;
            if let Some(obj) = snapshot.as_object_mut() {
                obj.insert("job_id".to_owned(), json!(existing.id));
                obj.insert("replayed".to_owned(), json!(true));
                obj.insert(
                    "probe_budget_cap_nanos".to_owned(),
                    json!(existing.probe_budget_cap_nanos),
                );
                obj.insert(
                    "probe_spent_nanos".to_owned(),
                    json!(existing.probe_spent_nanos),
                );
                return Ok(Json(json!({ "data": snapshot })));
            }
            return Ok(Json(json!({
                "data": {
                    "job_id": existing.id,
                    "replayed": true,
                    "probed": 0,
                    "healthy": 0,
                    "unhealthy": 0,
                    "skipped": 0,
                    "probe_budget_cap_nanos": existing.probe_budget_cap_nanos,
                    "probe_spent_nanos": existing.probe_spent_nanos,
                    "results": [],
                }
            })));
        }
    };

    let mut probed = 0usize;
    let mut healthy = 0usize;
    let mut unhealthy = 0usize;
    let mut skipped = 0usize;
    let mut total_spent_nanos = 0_i64;
    let mut recovered_any = false;
    let mut results = Vec::with_capacity(ready_targets.len() + blocked_retry_after_targets.len());

    for (blocked_model, rem, until) in blocked_retry_after_targets {
        skipped += 1;
        results.push(json!({
            "alias": blocked_model.alias,
            "upstream_model": blocked_model.upstream_model,
            "status": "skipped_retry_after_active",
            "http_status": Value::Null,
            "duration_ms": 0,
            "reserved_bound_nanos": Value::Null,
            "actual_cost_nanos": Value::Null,
            "retry_after_seconds": rem,
            "retry_after_until": until,
        }));
    }

    for model in ready_targets {
        let started = Instant::now();
        let pricing = state
            .store
            .resolve_verified_protocol_probe_pricing(id, &model.alias)
            .await
            .map_err(ApiError::from_store)?;
        let Some(pricing) = pricing else {
            skipped += 1;
            results.push(json!({
                "alias": model.alias,
                "upstream_model": model.upstream_model,
                "status": "skipped_unpriced",
                "http_status": Value::Null,
                "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "reserved_bound_nanos": Value::Null,
                "actual_cost_nanos": Value::Null,
                "retry_after_seconds": Value::Null,
            }));
            continue;
        };
        let rates = super::onboarding::VerifiedProbeRates::from_verified_protocol_pricing(&pricing);
        let Some(cap) = super::onboarding::verifiable_probe_hard_cap(
            &vendor.adapter,
            &vendor.api_base,
            &model.upstream_model,
            &rates,
            input.probe_budget_currency.code(),
        ) else {
            skipped += 1;
            results.push(json!({
                "alias": model.alias,
                "upstream_model": model.upstream_model,
                "status": "skipped_unbounded",
                "http_status": Value::Null,
                "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "reserved_bound_nanos": Value::Null,
                "actual_cost_nanos": Value::Null,
                "retry_after_seconds": Value::Null,
            }));
            continue;
        };
        let Some(reserved_bound_nanos) = rates.conservative_probe_bound_nanos(&cap) else {
            skipped += 1;
            results.push(json!({
                "alias": model.alias,
                "upstream_model": model.upstream_model,
                "status": "skipped_unbounded",
                "http_status": Value::Null,
                "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "reserved_bound_nanos": Value::Null,
                "actual_cost_nanos": Value::Null,
                "retry_after_seconds": Value::Null,
            }));
            continue;
        };

        let decision = state
            .store
            .reserve_job_probe_dispatch(niu_storage::ReserveJobProbeInput {
                job_id: job.id,
                lease_owner: &lease_owner,
                claim_generation: job.claim_generation,
                vendor_id: id,
                provider_id: job.provider_id.or(pricing.provider_id),
                vendor_revision: vendor.revision,
                model_alias: &model.alias,
                upstream_model: &model.upstream_model,
                currency: &rates.currency,
                reserved_bound_nanos,
                rate_snapshot: &rates.rate_snapshot,
            })
            .await
            .map_err(ApiError::from_store)?;

        if decision != niu_storage::ProbeDispatchDecision::DispatchNow {
            skipped += 1;
            results.push(json!({
                "alias": model.alias,
                "upstream_model": model.upstream_model,
                "status": "skipped_budget_exhausted",
                "http_status": Value::Null,
                "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "reserved_bound_nanos": reserved_bound_nanos,
                "actual_cost_nanos": Value::Null,
                "retry_after_seconds": Value::Null,
            }));
            continue;
        }

        probed += 1;
        let outcome = super::onboarding::run_single_bounded_probe(
            &state,
            &vendor.adapter,
            &vendor.api_base,
            &api_key,
            &model.upstream_model,
            &rates,
            &cap,
        )
        .await;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        let _ = state
            .store
            .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                job_id: job.id,
                lease_owner: &lease_owner,
                claim_generation: job.claim_generation,
                model_alias: &model.alias,
                new_state: outcome.ledger_state,
                http_status: outcome.http_status,
                response_model: outcome.response_model.as_deref(),
                usage_json: outcome.usage.as_ref(),
                actual_cost_nanos: outcome.actual_cost_nanos,
                prompt_tokens: outcome.prompt_tokens,
                cached_input_tokens: outcome.cached_input_tokens,
                completion_tokens: outcome.completion_tokens,
                reasoning_tokens: outcome.reasoning_tokens,
            })
            .await;

        let settled_cost = match outcome.ledger_state {
            "confirmed_not_executed" => 0,
            "confirmed_verified" | "confirmed_unverified" => outcome.actual_cost_nanos.unwrap_or(0),
            _ => reserved_bound_nanos,
        };
        total_spent_nanos = total_spent_nanos.saturating_add(settled_cost);

        let status_label = match outcome.ledger_state {
            "confirmed_verified" => {
                let recovered = state
                    .store
                    .record_verified_probe_recovery(niu_storage::VerifiedProbeRecoveryInput {
                        vendor_id: id,
                        expected_vendor_revision: vendor.revision,
                        model_alias: &model.alias,
                        expected_upstream_model: &model.upstream_model,
                        http_status: outcome.http_status,
                        source: "bounded_probe",
                        job_id: job.id,
                    })
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, job_id = %job.id, "Could not persist model recovery");
                        false
                    });
                if recovered {
                    recovered_any = true;
                    healthy += 1;
                    "healthy"
                } else {
                    unhealthy += 1;
                    "uncertain"
                }
            }
            "confirmed_unverified" => "capability_unconfirmed",
            "dispatched_uncertain" => "uncertain",
            _ => {
                let retry_after_i32 = outcome
                    .retry_after_seconds
                    .and_then(|s| i32::try_from(s).ok());
                if outcome.regional_rejection || outcome.http_status == Some(451) {
                    let _ = state
                        .store
                        .record_vendor_model_unhealthy_for_revision(
                            id,
                            Some(vendor.revision),
                            &model.alias,
                            "region_unavailable",
                            outcome.http_status.or(Some(451)),
                            900,
                            retry_after_i32,
                        )
                        .await;
                    unhealthy += 1;
                    "region_unavailable"
                } else if outcome.http_status == Some(403) {
                    let _ = state
                        .store
                        .record_vendor_model_unhealthy_for_revision(
                            id,
                            Some(vendor.revision),
                            &model.alias,
                            "refused",
                            Some(403),
                            30,
                            retry_after_i32,
                        )
                        .await;
                    unhealthy += 1;
                    "refused"
                } else if outcome.http_status == Some(404) {
                    let _ = state
                        .store
                        .record_vendor_model_unhealthy_for_revision(
                            id,
                            Some(vendor.revision),
                            &model.alias,
                            "not_found",
                            Some(404),
                            30,
                            retry_after_i32,
                        )
                        .await;
                    unhealthy += 1;
                    "not_found"
                } else if outcome.http_status == Some(429) {
                    let _ = state
                        .store
                        .record_vendor_model_unhealthy_for_revision(
                            id,
                            Some(vendor.revision),
                            &model.alias,
                            "rate_limited",
                            Some(429),
                            30,
                            retry_after_i32,
                        )
                        .await;
                    unhealthy += 1;
                    "rate_limited"
                } else if outcome.http_status == Some(401) {
                    "credentials_rejected"
                } else {
                    "error"
                }
            }
        };

        results.push(json!({
            "alias": model.alias,
            "upstream_model": model.upstream_model,
            "status": status_label,
            "http_status": outcome.http_status,
            "duration_ms": duration_ms,
            "reserved_bound_nanos": reserved_bound_nanos,
            "actual_cost_nanos": outcome.actual_cost_nanos,
            "retry_after_seconds": outcome.retry_after_seconds,
        }));
    }

    let summary = json!({
        "job_id": job.id,
        "replayed": false,
        "probed": probed,
        "healthy": healthy,
        "unhealthy": unhealthy,
        "skipped": skipped,
        "probe_budget_cap_nanos": budget_cap_nanos,
        "probe_spent_nanos": total_spent_nanos,
        "results": results,
    });
    let _ = state
        .store
        .finish_protocol_qualification_job(
            job.id,
            &lease_owner,
            job.claim_generation,
            "succeeded",
            summary.clone(),
            None,
            None,
            None,
        )
        .await;
    if recovered_any {
        super::publication::invalidate_local_snapshot();
    }
    Ok(Json(json!({ "data": summary })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/health",
///   "method": "delete",
///   "operation": {
///     "operationId": "clearVendorModelHealth",
///     "summary": "Manual health-flag bypass rejected (verification evidence required)",
///     "description": "Platform administration required. Manual clearing of per-model health isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a budgeted verification probe via POST /api/v1/admin/providers/connections/{id}/health or wait for automatic bounded recovery.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}},
///       {"name": "alias", "in": "query", "required": false, "schema": {"type": "string", "minLength": 1, "maxLength": 200}}
///     ],
///     "responses": {
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Provider connection does not exist."},
///       "409": {"description": "Manual health-flag clearing without new valid execution evidence is rejected."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn clear_model_health(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(_query): Query<ClearModelHealthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    installation(&state, &headers).await?;
    state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Err(ApiError::verification_evidence_required(
        "Model health isolation cannot be cleared manually without new valid execution evidence. Run a budgeted verification probe via POST /health with explicit probe_budget_authorized=true or allow automatic recovery to verify.",
    ))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NativeProtocolKind {
    Messages,
    Responses,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualifyModelProtocolsInput {
    alias: String,
    #[serde(default)]
    protocols: Option<Vec<NativeProtocolKind>>,
    #[serde(default = "default_true")]
    apply_verified: bool,
    #[serde(default)]
    expected_revision: Option<i64>,
    #[serde(default)]
    probe_budget_authorized: bool,
    #[serde(default)]
    probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    probe_budget_currency: super::onboarding::ProbeCurrency,
    idempotency_key: Uuid,
}

fn default_true() -> bool {
    true
}

const DEFAULT_PROTOCOL_PROBE_BUDGET_CAP_NANOS: i64 = 2_000_000; // $0.002 USD
const MAX_PROTOCOL_PROBE_BUDGET_CAP_NANOS: i64 = 50_000_000; // $0.05 USD
const PROTOCOL_PROBE_MAX_INPUT_TOKENS: i64 = 64;
const PROTOCOL_PROBE_MAX_OUTPUT_TOKENS: i64 = 32;

fn protocol_probe_upper_bound_nanos(
    pricing: &niu_storage::VerifiedProtocolProbePricing,
) -> Option<i64> {
    super::onboarding::VerifiedProbeRates::from_verified_protocol_pricing(pricing)
        .conservative_probe_bound_nanos(&super::onboarding::ProbeHardCap {
            max_prompt_tokens: PROTOCOL_PROBE_MAX_INPUT_TOKENS,
            max_output_tokens: PROTOCOL_PROBE_MAX_OUTPUT_TOKENS,
            max_thinking_tokens: 0,
            gemini_disable_thinking: false,
            text_only_modality: false,
        })
}

fn protocol_reasoning(usage: &Value) -> Option<i64> {
    usage
        .pointer("/output_tokens_details/reasoning_tokens")
        .or_else(|| usage.pointer("/completion_tokens_details/reasoning_tokens"))
        .and_then(Value::as_i64)
}

fn protocol_probe_actual_cost_nanos(
    pricing: &niu_storage::VerifiedProtocolProbePricing,
    prompt_tokens: i64,
    completion_tokens: i64,
    cached_tokens: Option<i64>,
    usage: &Value,
) -> Option<i64> {
    super::onboarding::VerifiedProbeRates::from_verified_protocol_pricing(pricing).protocol_cost(
        prompt_tokens,
        completion_tokens,
        cached_tokens.unwrap_or(0),
        protocol_reasoning(usage).unwrap_or(0),
        usage,
    )
}

fn protocol_probe_slot_alias(alias: &str, suffix: &str) -> String {
    let max_prefix = 255usize.saturating_sub(suffix.len());
    let prefix: String = alias.chars().take(max_prefix).collect();
    format!("{prefix}{suffix}")
}

fn extract_messages_usage(body: &Value) -> Option<(i64, i64, Option<i64>, Value)> {
    let u = body.get("usage")?.as_object()?;
    let input = u.get("input_tokens").and_then(Value::as_i64)?;
    let output = u.get("output_tokens").and_then(Value::as_i64)?;
    if input < 0 || output < 0 {
        return None;
    }
    let cached = u
        .get("cache_read_input_tokens")
        .and_then(Value::as_i64)
        .filter(|&v| v >= 0);
    let cache_write = u
        .get("cache_creation_input_tokens")
        .and_then(Value::as_i64)
        .filter(|&v| v >= 0);
    let aggregate_input = input
        .saturating_add(cached.unwrap_or(0))
        .saturating_add(cache_write.unwrap_or(0));
    Some((aggregate_input, output, cached, Value::Object(u.clone())))
}

fn extract_messages_sse_usage(body: &str) -> Option<(i64, i64, Option<i64>, Value)> {
    let mut input: Option<i64> = None;
    let mut output: Option<i64> = None;
    let mut cached: Option<i64> = None;
    let mut cache_write: Option<i64> = None;
    for line in body.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(data.trim()) else {
            continue;
        };
        if let Some(u) = val.pointer("/message/usage").and_then(Value::as_object) {
            if let Some(v) = u.get("input_tokens").and_then(Value::as_i64) {
                input = Some(v);
            }
            if let Some(v) = u.get("output_tokens").and_then(Value::as_i64) {
                output = Some(output.unwrap_or(0).max(v));
            }
            if let Some(v) = u.get("cache_read_input_tokens").and_then(Value::as_i64) {
                cached = Some(v);
            }
            if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_i64) {
                cache_write = Some(v);
            }
        }
        if let Some(u) = val.get("usage").and_then(Value::as_object) {
            if let Some(v) = u.get("input_tokens").and_then(Value::as_i64) {
                input = Some(input.unwrap_or(0).max(v));
            }
            if let Some(v) = u.get("output_tokens").and_then(Value::as_i64) {
                output = Some(output.unwrap_or(0).max(v));
            }
            if let Some(v) = u.get("cache_read_input_tokens").and_then(Value::as_i64) {
                cached = Some(v);
            }
            if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_i64) {
                cache_write = Some(v);
            }
        }
    }
    let (Some(i), Some(o)) = (input, output) else {
        return None;
    };
    if i < 0 || o < 0 {
        return None;
    }
    let agg = i
        .saturating_add(cached.unwrap_or(0))
        .saturating_add(cache_write.unwrap_or(0));
    Some((
        agg,
        o,
        cached,
        json!({
            "input_tokens": i,
            "output_tokens": o,
            "cache_read_input_tokens": cached,
            "cache_creation_input_tokens": cache_write
        }),
    ))
}

fn extract_responses_usage(body: &Value) -> Option<(i64, i64, Option<i64>, Value)> {
    let u = body.get("usage")?.as_object()?;
    let input = u
        .get("input_tokens")
        .or_else(|| u.get("prompt_tokens"))
        .and_then(Value::as_i64)?;
    let output = u
        .get("output_tokens")
        .or_else(|| u.get("completion_tokens"))
        .and_then(Value::as_i64)?;
    if input < 0 || output < 0 {
        return None;
    }
    let cached = body
        .pointer("/usage/input_tokens_details/cached_tokens")
        .or_else(|| body.pointer("/usage/prompt_tokens_details/cached_tokens"))
        .and_then(Value::as_i64)
        .filter(|&v| v >= 0);
    Some((input, output, cached, Value::Object(u.clone())))
}

fn has_native_messages_structure_and_usage(body: &Value) -> (bool, bool) {
    let Some(obj) = body.as_object() else {
        return (false, false);
    };
    let has_content_array = obj.get("content").and_then(Value::as_array).is_some();
    let has_message_shape = obj.get("type").and_then(Value::as_str) == Some("message")
        || obj.get("role").and_then(Value::as_str) == Some("assistant")
        || obj
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty());
    let has_native_structure = has_content_array && has_message_shape;
    let has_usage = extract_messages_usage(body).is_some();
    (has_native_structure, has_usage)
}

fn has_native_messages_sse_events(body: &str) -> bool {
    body.contains("event: message_start")
        || body.contains("\"type\":\"message_start\"")
        || body.contains("\"type\": \"message_start\"")
        || body.contains("event: message_delta")
        || body.contains("\"type\":\"message_delta\"")
        || body.contains("event: content_block_delta")
        || body.contains("\"type\":\"content_block_delta\"")
}

fn has_native_responses_structure_and_usage(body: &Value) -> (bool, bool) {
    let Some(obj) = body.as_object() else {
        return (false, false);
    };
    let has_object = obj.get("object").and_then(Value::as_str) == Some("response");
    let has_id_and_output = obj
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        && obj.get("output").and_then(Value::as_array).is_some();
    let has_native_structure = has_object || has_id_and_output;
    let has_usage = extract_responses_usage(body).is_some();
    (has_native_structure, has_usage)
}

fn is_deterministic_non_executing_http_status(status: u16) -> bool {
    matches!(
        status,
        400 | 401 | 402 | 403 | 404 | 405 | 413 | 415 | 422 | 429 | 451 | 501
    )
}

struct RecordedProtocolProbe {
    verified: bool,
    http_status: Option<i32>,
    has_native_structure: bool,
    has_usage: bool,
    settlement_status: &'static str,
    reserved_bound_nanos: i64,
    actual_cost_nanos: Option<i64>,
    detail: Option<String>,
}

#[allow(clippy::too_many_arguments)]
async fn run_budgeted_protocol_probe(
    state: &AppState,
    job_id: Uuid,
    lease_owner: &str,
    claim_generation: i64,
    vendor_id: Uuid,
    vendor_revision: i64,
    provider_id: Option<Uuid>,
    slot_alias: &str,
    upstream_model: &str,
    pricing: &niu_storage::VerifiedProtocolProbePricing,
    rate_snapshot: &Value,
    reserved_bound_nanos: i64,
    endpoint: &str,
    adapter: &str,
    api_key: &str,
    payload: Value,
    is_messages: bool,
    is_stream: bool,
) -> Result<RecordedProtocolProbe, ApiError> {
    let decision = state
        .store
        .reserve_job_probe_dispatch(niu_storage::ReserveJobProbeInput {
            job_id,
            lease_owner,
            claim_generation,
            vendor_id,
            vendor_revision,
            provider_id,
            model_alias: slot_alias,
            upstream_model,
            currency: &pricing.currency,
            reserved_bound_nanos,
            rate_snapshot,
        })
        .await
        .map_err(ApiError::from_store)?;
    if !matches!(decision, niu_storage::ProbeDispatchDecision::DispatchNow) {
        return Ok(RecordedProtocolProbe {
            verified: false,
            http_status: None,
            has_native_structure: false,
            has_usage: false,
            settlement_status: "released_not_executed",
            reserved_bound_nanos: 0,
            actual_cost_nanos: Some(0),
            detail: Some(
                "Probe budget cap exhausted before dispatching this protocol check".to_owned(),
            ),
        });
    }

    let timeout = Duration::from_secs(12);
    let client =
        match crate::upstream::configured_client_for_endpoint(state, endpoint, timeout).await {
            Ok(c) => c,
            Err(_) => {
                let _ = state
                    .store
                    .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                        job_id,
                        lease_owner,
                        claim_generation,
                        model_alias: slot_alias,
                        new_state: "confirmed_not_executed",
                        http_status: None,
                        response_model: None,
                        usage_json: None,
                        prompt_tokens: None,
                        cached_input_tokens: None,
                        completion_tokens: None,
                        reasoning_tokens: None,
                        actual_cost_nanos: Some(0),
                    })
                    .await;
                return Ok(RecordedProtocolProbe {
                    verified: false,
                    http_status: None,
                    has_native_structure: false,
                    has_usage: false,
                    settlement_status: "released_not_executed",
                    reserved_bound_nanos,
                    actual_cost_nanos: Some(0),
                    detail: Some("Endpoint disallowed by outbound security policy".to_owned()),
                });
            }
        };

    let mut req = client.post(endpoint).header(
        "accept",
        if is_stream {
            "text/event-stream"
        } else {
            "application/json"
        },
    );
    if is_messages {
        req = req.header("anthropic-version", "2023-06-01");
        req = if adapter == "anthropic" {
            req.header("x-api-key", api_key)
        } else {
            req.bearer_auth(api_key)
        };
    } else {
        req = req.bearer_auth(api_key);
    }

    let response = match req.json(&payload).send().await {
        Ok(r) => r,
        Err(err) => {
            let deterministic_before_send = err.is_connect() && !err.is_timeout();
            let (new_state, settlement_status, actual_cost) = if deterministic_before_send {
                ("confirmed_not_executed", "released_not_executed", Some(0))
            } else {
                ("dispatched_uncertain", "reconciliation_required", None)
            };
            let _ = state
                .store
                .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                    job_id,
                    lease_owner,
                    claim_generation,
                    model_alias: slot_alias,
                    new_state,
                    http_status: None,
                    response_model: None,
                    usage_json: None,
                    prompt_tokens: None,
                    cached_input_tokens: None,
                    completion_tokens: None,
                    reasoning_tokens: None,
                    actual_cost_nanos: actual_cost,
                })
                .await;
            return Ok(RecordedProtocolProbe {
                verified: false,
                http_status: None,
                has_native_structure: false,
                has_usage: false,
                settlement_status,
                reserved_bound_nanos,
                actual_cost_nanos: actual_cost,
                detail: Some(format!("Upstream transport error: {}", err.without_url())),
            });
        }
    };

    let status_u16 = response.status().as_u16();
    let status_i32 = i32::from(status_u16);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !(200..300).contains(&status_u16) {
        let deterministic = is_deterministic_non_executing_http_status(status_u16);
        let (new_state, settlement_status, actual_cost) = if deterministic {
            ("confirmed_not_executed", "released_not_executed", Some(0))
        } else {
            ("dispatched_uncertain", "reconciliation_required", None)
        };
        let _ = state
            .store
            .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                job_id,
                lease_owner,
                claim_generation,
                model_alias: slot_alias,
                new_state,
                http_status: Some(status_i32),
                response_model: None,
                usage_json: None,
                prompt_tokens: None,
                cached_input_tokens: None,
                completion_tokens: None,
                reasoning_tokens: None,
                actual_cost_nanos: actual_cost,
            })
            .await;
        return Ok(RecordedProtocolProbe {
            verified: false,
            http_status: Some(status_i32),
            has_native_structure: false,
            has_usage: false,
            settlement_status,
            reserved_bound_nanos,
            actual_cost_nanos: actual_cost,
            detail: Some(format!("Upstream returned HTTP {status_u16}")),
        });
    }

    let bytes = match response.bytes().await {
        Ok(b) if b.len() <= 256 * 1024 => b,
        _ => {
            let _ = state
                .store
                .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                    job_id,
                    lease_owner,
                    claim_generation,
                    model_alias: slot_alias,
                    new_state: "dispatched_uncertain",
                    http_status: Some(status_i32),
                    response_model: None,
                    usage_json: None,
                    prompt_tokens: None,
                    cached_input_tokens: None,
                    completion_tokens: None,
                    reasoning_tokens: None,
                    actual_cost_nanos: None,
                })
                .await;
            return Ok(RecordedProtocolProbe {
                verified: false,
                http_status: Some(status_i32),
                has_native_structure: false,
                has_usage: false,
                settlement_status: "reconciliation_required",
                reserved_bound_nanos,
                actual_cost_nanos: None,
                detail: Some("Upstream 2xx body unreadable or exceeded 256 KiB bound".to_owned()),
            });
        }
    };

    if is_stream {
        let text = std::str::from_utf8(&bytes).unwrap_or("");
        let has_native_structure =
            content_type.contains("text/event-stream") && has_native_messages_sse_events(text);
        let usage_extracted = extract_messages_sse_usage(text);
        let has_usage = usage_extracted.is_some();
        let verified = has_native_structure && has_usage;
        let (prompt_tokens, completion_tokens, cached_tokens, usage_json) = match usage_extracted {
            Some((p, c, ca, u)) => (Some(p), Some(c), ca, Some(u)),
            None => (None, None, None, None),
        };
        let actual_cost = match (prompt_tokens, completion_tokens, usage_json.as_ref()) {
            (Some(p), Some(c), Some(u)) => {
                protocol_probe_actual_cost_nanos(pricing, p, c, cached_tokens, u)
            }
            _ => None,
        };
        let (new_state, settlement_status) = match (verified, actual_cost.is_some()) {
            (true, true) => ("confirmed_verified", "settled"),
            (false, true) => ("confirmed_unverified", "settled"),
            _ => ("dispatched_uncertain", "reconciliation_required"),
        };
        let _ = state
            .store
            .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                job_id,
                lease_owner,
                claim_generation,
                model_alias: slot_alias,
                new_state,
                http_status: Some(status_i32),
                response_model: None,
                usage_json: usage_json.as_ref(),
                prompt_tokens,
                cached_input_tokens: cached_tokens,
                completion_tokens,
                reasoning_tokens: usage_json.as_ref().and_then(protocol_reasoning),
                actual_cost_nanos: actual_cost,
            })
            .await;
        let detail = if verified {
            None
        } else if !has_native_structure {
            Some("Streaming /v1/messages did not return native Anthropic SSE events".to_owned())
        } else {
            Some(
                "Streaming /v1/messages lacked native usage counts; marked pending reconciliation"
                    .to_owned(),
            )
        };
        return Ok(RecordedProtocolProbe {
            verified,
            http_status: Some(status_i32),
            has_native_structure,
            has_usage,
            settlement_status,
            reserved_bound_nanos,
            actual_cost_nanos: actual_cost,
            detail,
        });
    }

    let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) else {
        let _ = state
            .store
            .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                job_id,
                lease_owner,
                claim_generation,
                model_alias: slot_alias,
                new_state: "dispatched_uncertain",
                http_status: Some(status_i32),
                response_model: None,
                usage_json: None,
                prompt_tokens: None,
                cached_input_tokens: None,
                completion_tokens: None,
                reasoning_tokens: None,
                actual_cost_nanos: None,
            })
            .await;
        return Ok(RecordedProtocolProbe {
            verified: false,
            http_status: Some(status_i32),
            has_native_structure: false,
            has_usage: false,
            settlement_status: "reconciliation_required",
            reserved_bound_nanos,
            actual_cost_nanos: None,
            detail: Some(
                "Upstream 2xx response was not valid JSON; marked pending reconciliation"
                    .to_owned(),
            ),
        });
    };

    let (has_native_structure, has_usage, usage_extracted) = if is_messages {
        let (s, u) = has_native_messages_structure_and_usage(&parsed);
        (s, u, extract_messages_usage(&parsed))
    } else {
        let (s, u) = has_native_responses_structure_and_usage(&parsed);
        (s, u, extract_responses_usage(&parsed))
    };
    let response_model = parsed
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let verified = has_native_structure && has_usage;
    let (prompt_tokens, completion_tokens, cached_tokens, usage_json) = match usage_extracted {
        Some((p, c, ca, u)) => (Some(p), Some(c), ca, Some(u)),
        None => (None, None, None, None),
    };
    let actual_cost = match (prompt_tokens, completion_tokens, usage_json.as_ref()) {
        (Some(p), Some(c), Some(u)) => {
            protocol_probe_actual_cost_nanos(pricing, p, c, cached_tokens, u)
        }
        _ => None,
    };
    let (new_state, settlement_status) = match (verified, actual_cost.is_some()) {
        (true, true) => ("confirmed_verified", "settled"),
        (false, true) => ("confirmed_unverified", "settled"),
        _ => ("dispatched_uncertain", "reconciliation_required"),
    };
    let _ = state
        .store
        .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
            job_id,
            lease_owner,
            claim_generation,
            model_alias: slot_alias,
            new_state,
            http_status: Some(status_i32),
            response_model: response_model.as_deref(),
            usage_json: usage_json.as_ref(),
            prompt_tokens,
            cached_input_tokens: cached_tokens,
            completion_tokens,
            reasoning_tokens: usage_json.as_ref().and_then(protocol_reasoning),
            actual_cost_nanos: actual_cost,
        })
        .await;
    let detail = if verified {
        None
    } else if !has_native_structure {
        Some(if is_messages {
            "Response lacked native Anthropic Messages structure (content array)".to_owned()
        } else {
            "Response lacked native OpenAI Responses structure (object='response' or output array)"
                .to_owned()
        })
    } else {
        Some("Response lacked native token usage counts; marked pending reconciliation".to_owned())
    };
    Ok(RecordedProtocolProbe {
        verified,
        http_status: Some(status_i32),
        has_native_structure,
        has_usage,
        settlement_status,
        reserved_bound_nanos,
        actual_cost_nanos: actual_cost,
        detail,
    })
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/protocols",
///   "method": "post",
///   "operation": {
///     "operationId": "qualifyProviderModelProtocols",
///     "summary": "Live-verify native Messages and Responses support on a Provider model under bounded probe authorization",
///     "description": "Platform administration required. Enforces the same paid-probe safety gates as onboarding: requires explicit probe_budget_authorized=true, a client-supplied idempotency_key, verified procurement pricing on the target model, and a conservative pre-dispatch cost upper bound within probe_budget_cap_nanos (default 2000000 nanos = $0.002). Records every probe attempt in vendor_onboarding_job_probes and platform_probe_expenses before dispatch; replays with the same idempotency_key return durable results without re-sending paid upstream requests. Never infers protocol support from Chat Completions and never downgrades previously verified sibling protocols. When apply_verified is true (default), persists only newly verified protocol flags without invalidating active supplier offers or forcing procurement re-signing.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}}
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["alias", "probe_budget_authorized", "idempotency_key"],
///             "properties": {
///               "alias": {"type": "string", "minLength": 1, "maxLength": 200},
///               "protocols": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 2,
///                 "items": {"type": "string", "enum": ["messages", "responses"]}
///               },
///               "apply_verified": {"type": "boolean", "default": true},
///               "expected_revision": {"type": "integer", "minimum": 1},
///               "probe_budget_authorized": {"type": "boolean"},
///               "probe_budget_currency": {"type":"string","enum":["USD","CNY"],"default":"USD"},
///               "probe_budget_cap_nanos": {"type": "integer", "minimum": 0, "maximum": 50000000},
///               "idempotency_key": {"type": "string", "format": "uuid"}
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Per-protocol live qualification outcomes, recorded platform probe expense accounting, and resulting model capabilities.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "$ref": "#/components/schemas/ProviderModelProtocolQualificationResult"
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Missing probe authorization, exceeded budget cap, or incompatible connection/model."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Provider connection or model alias does not exist."},
///       "409": {"description": "Missing verified procurement pricing or concurrent model revision conflict."}
///     },
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "NativeProtocolQualificationOutcome": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": ["verified", "http_status", "has_native_structure", "has_usage", "settlement_status", "reserved_bound_nanos", "actual_cost_nanos", "detail"],
///       "properties": {
///         "verified": {"type": "boolean"},
///         "streaming_verified": {"type": "boolean"},
///         "http_status": {"type": ["integer", "null"]},
///         "has_native_structure": {"type": "boolean"},
///         "has_usage": {"type": "boolean"},
///         "settlement_status": {"type": "string", "enum": ["settled", "reconciliation_required", "released_not_executed"]},
///         "reserved_bound_nanos": {"type": "integer", "minimum": 0},
///         "actual_cost_nanos": {"type": ["integer", "null"], "minimum": 0},
///         "detail": {"type": ["string", "null"]}
///       }
///     },
///     "ProviderModelProtocolQualificationResult": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": ["job_id", "replayed", "vendor_id", "alias", "upstream_model", "currency", "probe_payer", "probe_budget_cap_nanos", "reserved_bound_nanos", "actual_cost_nanos", "has_uncertain_expense", "applied", "model_revision", "results", "capabilities"],
///       "properties": {
///         "job_id": {"type": "string", "format": "uuid"},
///         "replayed": {"type": "boolean"},
///         "vendor_id": {"type": "string", "format": "uuid"},
///         "alias": {"type": "string"},
///         "upstream_model": {"type": "string"},
///         "currency": {"type": "string", "pattern": "^[A-Z]{3}$"},
///         "probe_payer": {"type": "string", "enum": ["platform", "owner_account"]},
///         "probe_budget_cap_nanos": {"type": "integer", "minimum": 0},
///         "reserved_bound_nanos": {"type": "integer", "minimum": 0},
///         "actual_cost_nanos": {"type": ["integer", "null"], "minimum": 0},
///         "has_uncertain_expense": {"type": "boolean"},
///         "applied": {"type": "boolean"},
///         "model_revision": {"type": "integer", "minimum": 1},
///         "results": {
///           "type": "object",
///           "additionalProperties": false,
///           "properties": {
///             "messages": {"$ref": "#/components/schemas/NativeProtocolQualificationOutcome"},
///             "responses": {"$ref": "#/components/schemas/NativeProtocolQualificationOutcome"}
///           }
///         },
///         "capabilities": {"$ref": "#/components/schemas/VendorCapabilities"}
///       }
///     }
///   }
/// }
/// ```
pub async fn qualify_model_protocols(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<QualifyModelProtocolsInput>,
) -> Result<Json<Value>, ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = match authorization {
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
    };
    if !input.probe_budget_authorized {
        return Err(ApiError::invalid_request(
            "Native protocol verification requires explicit probe_budget_authorized=true for bounded paid probes.",
        ));
    }
    let budget_cap_nanos = input
        .probe_budget_cap_nanos
        .unwrap_or(DEFAULT_PROTOCOL_PROBE_BUDGET_CAP_NANOS);
    if !(0..=MAX_PROTOCOL_PROBE_BUDGET_CAP_NANOS).contains(&budget_cap_nanos) {
        return Err(ApiError::invalid_request(
            "probe_budget_cap_nanos must be between 0 and 50000000",
        ));
    }
    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if !matches!(
        vendor.adapter.as_str(),
        "openai" | "openrouter" | "anthropic"
    ) {
        return Err(ApiError::invalid_request(
            "Native Messages/Responses qualification requires an openai, openrouter, or anthropic connection",
        ));
    }
    if !vendor.has_credential {
        return Err(ApiError::invalid_request(
            "Provider connection has no stored API key",
        ));
    }
    let models = state
        .store
        .vendor_models(id)
        .await
        .map_err(ApiError::from_store)?;
    let target = models
        .into_iter()
        .find(|m| m.alias == input.alias)
        .ok_or_else(ApiError::not_found)?;
    if target.capabilities.get("video_schema").is_some()
        || target
            .capabilities
            .get("supports_embeddings")
            .and_then(Value::as_bool)
            == Some(true)
    {
        return Err(ApiError::invalid_request(
            "Video and embedding models do not support native Messages/Responses qualification",
        ));
    }
    let protocols = input.protocols.unwrap_or_else(|| {
        if vendor.adapter == "anthropic" {
            vec![NativeProtocolKind::Messages]
        } else {
            vec![NativeProtocolKind::Messages, NativeProtocolKind::Responses]
        }
    });
    if protocols.is_empty() {
        return Err(ApiError::invalid_request(
            "Specify at least one native protocol (messages or responses)",
        ));
    }
    if vendor.adapter == "anthropic" && protocols.contains(&NativeProtocolKind::Responses) {
        return Err(ApiError::invalid_request(
            "Responses protocol qualification requires an OpenAI-compatible connection",
        ));
    }
    if let Some((rem, until)) = state
        .store
        .active_upstream_retry_after_wait(id, Some(&target.alias))
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::upstream_retry_after_active(
            u32::try_from(rem).unwrap_or(1),
            &until,
        ));
    }

    let pricing = state
        .store
        .resolve_verified_protocol_probe_pricing(id, &target.alias)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| {
            ApiError::conflict_message(
                "Verified procurement pricing is required before dispatching paid native protocol probes.",
            )
        })?;
    let per_call_bound = protocol_probe_upper_bound_nanos(&pricing).ok_or_else(|| {
        ApiError::invalid_request("Could not compute a bounded probe cost from verified pricing")
    })?;
    let planned_calls = i64::from(protocols.contains(&NativeProtocolKind::Messages)) * 2
        + i64::from(protocols.contains(&NativeProtocolKind::Responses));
    let total_planned_bound = per_call_bound
        .checked_mul(planned_calls)
        .ok_or_else(|| ApiError::invalid_request("Probe upper-bound cost overflowed"))?;
    if total_planned_bound > 0 && input.probe_budget_currency.code() != pricing.currency {
        return Err(ApiError::invalid_request(
            "Verification budget currency does not match the purchase price.",
        ));
    }
    if total_planned_bound > budget_cap_nanos {
        return Err(ApiError::invalid_request_owned(format!(
            "Conservative probe upper bound ({total_planned_bound} nanos {}) exceeds authorized probe_budget_cap_nanos ({budget_cap_nanos})",
            pricing.currency
        )));
    }

    let ciphertext = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| ApiError::invalid_request("Provider connection has no stored API key"))?;
    let api_key = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?
        .open(id, &ciphertext)
        .map_err(|_| ApiError::unavailable())?;

    let personal_owner = state
        .store
        .personal_vendor_organization(id)
        .await
        .map_err(ApiError::from_store)?;
    let probe_payer = if personal_owner.is_some() {
        "owner_account"
    } else {
        "platform"
    };
    let proto_request_fingerprint = {
        use sha2::{Digest, Sha256};
        let mut proto_names: Vec<&str> = protocols
            .iter()
            .map(|p| match p {
                NativeProtocolKind::Messages => "messages",
                NativeProtocolKind::Responses => "responses",
            })
            .collect();
        proto_names.sort_unstable();
        proto_names.dedup();
        let mut hasher = Sha256::new();
        hasher.update(
            json!({
                "vendor_id": id,
                "vendor_revision": vendor.revision,
                "alias": target.alias,
                "upstream_model": target.upstream_model,
                "protocols": proto_names,
                "apply_verified": input.apply_verified,
                "probe_budget_cap_nanos": budget_cap_nanos,
                "probe_payer": probe_payer,
            })
            .to_string()
            .as_bytes(),
        );
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(digest.len() * 2);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    };
    let lease_owner = format!("protocol-qual-{}", Uuid::new_v4());
    let started = state
        .store
        .begin_protocol_qualification_job(niu_storage::BeginProtocolQualificationJobInput {
            vendor_id: id,
            provider_id: pricing.provider_id,
            probe_budget_authorized: true,
            probe_budget_cap_nanos: budget_cap_nanos,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer,
            lease_owner: &lease_owner,
            idempotency_key: input.idempotency_key,
            request_fingerprint: &proto_request_fingerprint,
            actor,
        })
        .await
        .map_err(ApiError::from_store)?;

    let job = match started {
        niu_storage::ProtocolQualificationJobStart::Existing(existing) => {
            if existing.coverage_diff.is_object() && existing.coverage_diff.get("results").is_some()
            {
                let mut cached = existing.coverage_diff.clone();
                if let Some(obj) = cached.as_object_mut() {
                    obj.insert("replayed".to_owned(), Value::Bool(true));
                }
                return Ok(Json(json!({ "data": cached })));
            }
            return Err(ApiError::conflict_message(
                "A native protocol qualification request with this idempotency_key is already in progress or pending reconciliation; inspect probe expenses before using a new key.",
            ));
        }
        niu_storage::ProtocolQualificationJobStart::Created(job) => job,
    };

    let rate_snapshot = json!({
        "source": pricing.source,
        "currency": pricing.currency,
        "prompt_rate": pricing.prompt_rate,
        "completion_rate": pricing.completion_rate,
        "cached_prompt_rate": pricing.cached_prompt_rate,
        "cache_write_prompt_rate": pricing.cache_write_prompt_rate,
        "reasoning_completion_rate": pricing.reasoning_completion_rate,
        "context_tiers": pricing.context_tiers,
        "bound_input_tokens": PROTOCOL_PROBE_MAX_INPUT_TOKENS,
        "bound_output_tokens": PROTOCOL_PROBE_MAX_OUTPUT_TOKENS,
    });
    let base = vendor.api_base.trim_end_matches('/');
    let mut results = serde_json::Map::new();
    let mut updated_caps = target.capabilities.clone();
    let mut changed = false;
    let mut total_reserved_nanos: i64 = 0;
    let mut total_actual_nanos: Option<i64> = Some(0);
    let mut has_uncertain_expense = false;

    if protocols.contains(&NativeProtocolKind::Messages) {
        let messages_endpoint = format!("{base}/messages");
        let buf_slot = protocol_probe_slot_alias(&target.alias, "#protocol:messages");
        let buf = run_budgeted_protocol_probe(
            &state,
            job.id,
            &lease_owner,
            job.claim_generation,
            id,
            vendor.revision,
            pricing.provider_id,
            &buf_slot,
            &target.upstream_model,
            &pricing,
            &rate_snapshot,
            per_call_bound,
            &messages_endpoint,
            &vendor.adapter,
            &api_key,
            json!({
                "model": target.upstream_model,
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "Reply ok." }]
            }),
            true,
            false,
        )
        .await?;
        total_reserved_nanos = total_reserved_nanos.saturating_add(buf.reserved_bound_nanos);
        let mut msg_reserved = buf.reserved_bound_nanos;
        let mut msg_actual = buf.actual_cost_nanos;
        let mut msg_settlement = buf.settlement_status;
        let mut msg_detail = buf.detail.clone();
        let mut streaming_verified = false;
        if buf.settlement_status == "reconciliation_required" {
            has_uncertain_expense = true;
            total_actual_nanos = None;
        } else if let (Some(acc), Some(a)) = (total_actual_nanos, buf.actual_cost_nanos) {
            total_actual_nanos = Some(acc.saturating_add(a));
        }

        if buf.verified {
            let stream_slot = protocol_probe_slot_alias(&target.alias, "#protocol:messages_stream");
            let st = run_budgeted_protocol_probe(
                &state,
                job.id,
                &lease_owner,
                job.claim_generation,
                id,
                vendor.revision,
                pricing.provider_id,
                &stream_slot,
                &target.upstream_model,
                &pricing,
                &rate_snapshot,
                per_call_bound,
                &messages_endpoint,
                &vendor.adapter,
                &api_key,
                json!({
                    "model": target.upstream_model,
                    "max_tokens": 8,
                    "stream": true,
                    "messages": [{ "role": "user", "content": "Reply ok." }]
                }),
                true,
                true,
            )
            .await?;
            total_reserved_nanos = total_reserved_nanos.saturating_add(st.reserved_bound_nanos);
            msg_reserved = msg_reserved.saturating_add(st.reserved_bound_nanos);
            streaming_verified = st.verified;
            if st.settlement_status == "reconciliation_required" {
                has_uncertain_expense = true;
                msg_settlement = "reconciliation_required";
                msg_actual = None;
                total_actual_nanos = None;
            } else {
                if let (Some(a1), Some(a2)) = (msg_actual, st.actual_cost_nanos) {
                    msg_actual = Some(a1.saturating_add(a2));
                }
                if let (Some(acc), Some(a)) = (total_actual_nanos, st.actual_cost_nanos) {
                    total_actual_nanos = Some(acc.saturating_add(a));
                }
            }
            if !streaming_verified && st.detail.is_some() {
                msg_detail = st.detail;
            }
        }

        // Only promote newly verified flags; NEVER downgrade previously verified capabilities.
        if buf.verified
            && let Some(obj) = updated_caps.as_object_mut()
        {
            let prev_streaming = obj
                .get("supports_messages_streaming")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let prev_tools = obj
                .get("supports_messages_tools")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let prev_stream_tools = obj
                .get("supports_messages_streaming_tools")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let tools_ok = obj
                .get("supports_tool_calls")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let next_streaming = prev_streaming || streaming_verified;
            let next_tools = prev_tools || tools_ok;
            let next_stream_tools = prev_stream_tools || (next_streaming && next_tools);
            for (k, v) in [
                ("supports_messages", true),
                ("supports_messages_streaming", next_streaming),
                ("supports_messages_tools", next_tools),
                ("supports_messages_streaming_tools", next_stream_tools),
            ] {
                if obj.get(k).and_then(Value::as_bool) != Some(v) {
                    obj.insert(k.to_owned(), Value::Bool(v));
                    changed = true;
                }
            }
        }
        results.insert(
            "messages".to_owned(),
            json!({
                "verified": buf.verified,
                "streaming_verified": streaming_verified,
                "http_status": buf.http_status,
                "has_native_structure": buf.has_native_structure,
                "has_usage": buf.has_usage,
                "settlement_status": msg_settlement,
                "reserved_bound_nanos": msg_reserved,
                "actual_cost_nanos": msg_actual,
                "detail": msg_detail
            }),
        );
    }

    if protocols.contains(&NativeProtocolKind::Responses) {
        let responses_endpoint = format!("{base}/responses");
        let resp_slot = protocol_probe_slot_alias(&target.alias, "#protocol:responses");
        let outcome = run_budgeted_protocol_probe(
            &state,
            job.id,
            &lease_owner,
            job.claim_generation,
            id,
            vendor.revision,
            pricing.provider_id,
            &resp_slot,
            &target.upstream_model,
            &pricing,
            &rate_snapshot,
            per_call_bound,
            &responses_endpoint,
            &vendor.adapter,
            &api_key,
            json!({
                "model": target.upstream_model,
                "input": "Reply ok.",
                "max_output_tokens": 16,
                "store": false
            }),
            false,
            false,
        )
        .await?;
        total_reserved_nanos = total_reserved_nanos.saturating_add(outcome.reserved_bound_nanos);
        if outcome.settlement_status == "reconciliation_required" {
            has_uncertain_expense = true;
            total_actual_nanos = None;
        } else if let (Some(acc), Some(a)) = (total_actual_nanos, outcome.actual_cost_nanos) {
            total_actual_nanos = Some(acc.saturating_add(a));
        }
        if outcome.verified
            && let Some(obj) = updated_caps.as_object_mut()
            && obj.get("supports_responses").and_then(Value::as_bool) != Some(true)
        {
            obj.insert("supports_responses".to_owned(), Value::Bool(true));
            changed = true;
        }
        results.insert(
            "responses".to_owned(),
            json!({
                "verified": outcome.verified,
                "http_status": outcome.http_status,
                "has_native_structure": outcome.has_native_structure,
                "has_usage": outcome.has_usage,
                "settlement_status": outcome.settlement_status,
                "reserved_bound_nanos": outcome.reserved_bound_nanos,
                "actual_cost_nanos": outcome.actual_cost_nanos,
                "detail": outcome.detail
            }),
        );
    }

    let mut applied = false;
    let mut final_revision = target.revision;
    let mut final_caps = target.capabilities.clone();
    let mut apply_err: Option<ApiError> = None;
    if input.apply_verified && changed {
        match make_model(
            &vendor.adapter,
            &vendor.api_base,
            &target.upstream_model,
            updated_caps.clone(),
            target.pricing.clone(),
        )
        .and_then(|model_cfg| validate_model(&target.alias, model_cfg))
        {
            Ok(()) => {
                match state
                    .store
                    .update_vendor_model_native_protocols(
                        id,
                        &target.alias,
                        updated_caps,
                        input.expected_revision.or(Some(target.revision)),
                    )
                    .await
                {
                    Ok(saved) => {
                        applied = true;
                        final_revision = saved.revision;
                        final_caps = saved.capabilities;
                    }
                    Err(err) => {
                        apply_err = Some(ApiError::from_store(err));
                    }
                }
            }
            Err(err) => {
                apply_err = Some(err);
            }
        }
    }

    let payload = json!({
        "job_id": job.id,
        "replayed": false,
        "vendor_id": id,
        "alias": target.alias,
        "upstream_model": target.upstream_model,
        "currency": pricing.currency,
        "probe_payer": probe_payer,
        "probe_budget_cap_nanos": budget_cap_nanos,
        "reserved_bound_nanos": total_reserved_nanos,
        "actual_cost_nanos": total_actual_nanos,
        "has_uncertain_expense": has_uncertain_expense,
        "applied": applied,
        "model_revision": final_revision,
        "results": Value::Object(results),
        "capabilities": final_caps
    });
    let _ = state
        .store
        .finish_protocol_qualification_job(
            job.id,
            &lease_owner,
            job.claim_generation,
            if has_uncertain_expense || apply_err.is_some() {
                "failed"
            } else {
                "succeeded"
            },
            payload.clone(),
            if has_uncertain_expense {
                Some("probe_execution_uncertain")
            } else if apply_err.is_some() {
                Some("protocol_apply_conflict")
            } else {
                None
            },
            if has_uncertain_expense {
                Some("probe_uncertain")
            } else if apply_err.is_some() {
                Some("unknown")
            } else {
                None
            },
            if has_uncertain_expense {
                Some("One or more native protocol probes ended with uncertain execution/usage")
            } else if apply_err.is_some() {
                Some("Probes settled, but model capabilities could not be saved due to a concurrent update")
            } else {
                None
            },
        )
        .await;
    if let Some(err) = apply_err {
        return Err(err);
    }

    Ok(Json(json!({ "data": payload })))
}

#[cfg(test)]
mod import_model_tests {
    use super::*;

    #[test]
    fn imported_capabilities_follow_explicit_openai_chat_evidence() {
        let advertised = json!({"supported_parameters":["tools", "structured_outputs"]});
        for adapter in ["openai", "openrouter"] {
            let supported = imported_model_capabilities(adapter, "openai/gpt-5", &advertised);
            assert_eq!(supported["supports_tool_calls"], true);
            assert_eq!(supported["supports_streaming_tool_calls"], true);
            assert_eq!(supported["supports_structured_output"], true);
            assert_eq!(supported["supports_responses"], false);
            assert_eq!(supported["catalog"], advertised);
        }
    }

    #[test]
    fn imported_capabilities_default_allow_chat_when_metadata_omits_parameters_and_block_non_chat()
    {
        // Standard OpenAI-compatible /v1/models omits supported_parameters: modern Chat models
        // default-allow tools & structured output instead of returning artificial 501s.
        let no_params = json!({"name":"deepseek-v4.1-flash", "supported_parameters":[]});
        for adapter in ["openai", "openrouter"] {
            let chat = imported_model_capabilities(adapter, "deepseek-v4.1-flash", &no_params);
            assert_eq!(chat["supports_tool_calls"], true, "{adapter}");
            assert_eq!(chat["supports_streaming_tool_calls"], true, "{adapter}");
            assert_eq!(chat["supports_structured_output"], true, "{adapter}");
            assert_eq!(chat["supports_responses"], false, "{adapter}");
        }
        // Non-chat modalities stay disabled.
        for non_chat in [
            "text-embedding-3-large",
            "whisper-1",
            "sora-2-video",
            "flux-pro",
        ] {
            let result = imported_model_capabilities("openai", non_chat, &json!({}));
            for flag in [
                "supports_tool_calls",
                "supports_streaming_tool_calls",
                "supports_structured_output",
                "supports_responses",
            ] {
                assert_eq!(result[flag], false, "{non_chat} {flag}");
            }
        }
        // Partial upstream supported_parameters lists (e.g. Qiniu ["tools"] or
        // ["temperature", "max_tokens"]) must NOT default-deny tools or structured
        // JSON output on OpenAI-compatible Chat models.
        for partial in [
            json!({"supported_parameters":["tools"]}),
            json!({"supported_parameters":["temperature", "max_tokens"]}),
        ] {
            let chat = imported_model_capabilities("openai", "qiniu/deepseek-v4.1-flash", &partial);
            assert_eq!(chat["supports_tool_calls"], true);
            assert_eq!(chat["supports_streaming_tool_calls"], true);
            assert_eq!(chat["supports_structured_output"], true);
        }
        // Native adapters cannot carry Chat capability flags through validation.
        let native = imported_model_capabilities(
            "anthropic",
            "claude-sonnet-5",
            &json!({"supported_parameters":["tools", "structured_outputs", "responses"]}),
        );
        for flag in [
            "supports_tool_calls",
            "supports_streaming_tool_calls",
            "supports_structured_output",
            "supports_responses",
        ] {
            assert_eq!(native[flag], false, "{flag}");
        }
        // Partial supported_parameters (only response_format or responses) still
        // default-allow standard OpenAI Chat tools and structured output;
        // supports_responses remains explicit opt-in.
        let json_object = imported_model_capabilities(
            "openai",
            "gpt-5-mini",
            &json!({"supported_parameters":["response_format"]}),
        );
        assert_eq!(json_object["supports_structured_output"], true);
        assert_eq!(json_object["supports_tool_calls"], true);
        assert_eq!(json_object["supports_responses"], false);
        let responses = imported_model_capabilities(
            "openai",
            "gpt-5",
            &json!({"supported_parameters":["responses"]}),
        );
        assert_eq!(responses["supports_responses"], true);
        assert_eq!(responses["supports_tool_calls"], true);
        assert_eq!(responses["supports_structured_output"], true);
    }

    #[test]
    fn aliases_do_not_repeat_vendor_or_maker_prefixes() {
        for upstream in ["deepseek/deepseek-v3", "qiniu/deepseek-v3", "deepseek-v3"] {
            let planned = plan_imported_model_aliases("qiniu", &[upstream]);
            assert_eq!(
                planned,
                vec![(upstream.to_owned(), "qiniu/deepseek-v3".to_owned())]
            );
        }
        let planned =
            plan_imported_model_aliases("qiniu", &["meituan/longcat-flash-lite", "LongCat-Flash"]);
        assert_eq!(planned[0].1, "qiniu/longcat-flash");
        assert_eq!(planned[1].1, "qiniu/longcat-flash-lite");
    }

    #[test]
    fn alias_planning_resolves_collisions_deterministically() {
        let upstreams = ["openai/gpt-4o", "azure/gpt-4o", "gpt-4o"];
        let forward = plan_imported_model_aliases("openrouter", &upstreams);
        let reverse = plan_imported_model_aliases(
            "openrouter",
            &upstreams.into_iter().rev().collect::<Vec<_>>(),
        );
        assert_eq!(forward, reverse);
        let aliases = forward
            .iter()
            .map(|(_, alias)| alias.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(aliases.len(), upstreams.len());
        assert!(aliases.contains("openrouter/gpt-4o"));
        assert!(
            aliases
                .iter()
                .all(|alias| alias.starts_with("openrouter/") && alias.len() <= 200)
        );
    }

    #[test]
    fn alias_normalization_is_safe_bounded_and_unique_for_long_ids() {
        let long_a = format!("{}/{}", "a".repeat(10), "b".repeat(189));
        let long_b = format!("{}/{}", "c".repeat(10), "b".repeat(189));
        let planned = plan_imported_model_aliases(
            "My Provider!",
            &["Meta/Llama 3: 8B", long_a.as_str(), long_b.as_str()],
        );
        assert!(
            planned
                .iter()
                .any(|(_, alias)| alias == "my-provider/llama-3-8b"),
            "{planned:?}"
        );
        let aliases = planned
            .iter()
            .map(|(_, alias)| alias.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(aliases.len(), 3, "{planned:?}");
        for alias in aliases {
            assert!(alias.len() <= MAX_MODEL_ALIAS_BYTES, "{alias}");
            assert!(alias.is_ascii());
            assert!(alias.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-' | '/')
            }));
        }
        let long_aliases = planned
            .iter()
            .filter(|(upstream, _)| upstream == &long_a || upstream == &long_b)
            .map(|(_, alias)| alias)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(long_aliases.len(), 2);
        // Truncation keeps a stable upstream digest instead of collapsing the
        // two long IDs to the same alias.
        for alias in long_aliases {
            assert_eq!(alias.len(), MAX_MODEL_ALIAS_BYTES, "{alias}");
        }
        assert_eq!(
            plan_imported_model_aliases("!!!", &["/"]),
            vec![(
                "/".to_owned(),
                format!("provider/model-{}", short_alias_hash("/"))
            )]
        );
    }

    #[test]
    fn import_prefix_uses_owning_provider_slug_instead_of_api_key_label() {
        let qiniu_supplier = json!({
            "id": "9cc6b65a-0b19-4f18-8828-89d6038973f0",
            "slug": "qiniu",
            "name": "Qiniu"
        });
        for key_label in [
            "qiniu-personal-qualification",
            "Primary inference",
            "主推理密钥",
        ] {
            let prefix = resolve_import_prefix(Some(&qiniu_supplier), key_label);
            assert_eq!(prefix, "qiniu");
            assert_eq!(
                plan_imported_model_aliases(&prefix, &["deepseek-v3"]),
                vec![("deepseek-v3".to_owned(), "qiniu/deepseek-v3".to_owned())]
            );
        }
        assert_eq!(
            resolve_import_prefix(None, "Standalone Gateway"),
            "standalone-gateway"
        );
    }
}
