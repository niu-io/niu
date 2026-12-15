use super::*;
use serde::Serialize;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Details {
    beneficiary: String,
    bank: String,
    account: String,
    currency: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    revision: String,
    details: Value,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/payments/bank",
///   "method": "get",
///   "operation": {
///     "operationId": "getPlatformBankPaymentDetails",
///     "summary": "Read platform bank wire transfer details",
///     "description": "Platform administration required. Returns the current revision and optional bank transfer instructions configured for manual customer top-ups.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Current bank transfer configuration",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": { "$ref": "#/components/schemas/PlatformBankPaymentDetailsState" }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" }
///     }
///   },
///   "schemas": {
///     "PlatformBankPaymentDetails": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": ["beneficiary", "bank", "account", "currency"],
///       "properties": {
///         "beneficiary": { "type": "string", "minLength": 1, "maxLength": 200 },
///         "bank": { "type": "string", "minLength": 1, "maxLength": 200 },
///         "account": { "type": "string", "minLength": 1, "maxLength": 200 },
///         "currency": { "type": "string", "pattern": "^[A-Z]{3}$" }
///       }
///     },
///     "PlatformBankPaymentDetailsState": {
///       "type": "object",
///       "required": ["revision", "details"],
///       "properties": {
///         "revision": { "type": "string", "pattern": "^[0-9]+$" },
///         "details": {
///           "oneOf": [
///             { "$ref": "#/components/schemas/PlatformBankPaymentDetails" },
///             { "type": "null" }
///           ]
///         }
///       }
///     },
///     "PlatformBankPaymentDetailsInput": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": ["revision", "details"],
///       "properties": {
///         "revision": { "type": "string", "pattern": "^[0-9]+$" },
///         "details": {
///           "oneOf": [
///             { "$ref": "#/components/schemas/PlatformBankPaymentDetails" },
///             { "type": "null" }
///           ]
///         }
///       }
///     },
///     "CustomerBankPaymentDetails": {
///       "type": "object",
///       "required": ["beneficiary", "bank", "account", "currency", "memo"],
///       "properties": {
///         "beneficiary": { "type": "string" },
///         "bank": { "type": "string" },
///         "account": { "type": "string" },
///         "currency": { "type": "string", "pattern": "^[A-Z]{3}$" },
///         "memo": { "type": "string" }
///       }
///     }
///   }
/// }
/// ```
pub async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let data = state
        .store
        .platform_bank_details()
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/payments/bank",
///   "method": "put",
///   "operation": {
///     "operationId": "savePlatformBankPaymentDetails",
///     "summary": "Save or clear platform bank wire transfer details",
///     "description": "Platform administration with write permission required. Guarded by optimistic revision. Pass details: null to clear configured bank instructions. Never records customer funding.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": { "$ref": "#/components/schemas/PlatformBankPaymentDetailsInput" }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Saved bank transfer configuration",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": { "$ref": "#/components/schemas/PlatformBankPaymentDetailsState" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid revision or incomplete bank details" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "409": { "description": "Revision conflict" }
///     }
///   }
/// }
/// ```
pub async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Update>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Write)
        .await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let revision = input
        .revision
        .parse::<i64>()
        .map_err(|_| ApiError::invalid_request("Invalid bank details revision"))?;
    let details = if input.details.is_null() {
        None
    } else {
        let d: Details = serde_json::from_value(input.details)
            .map_err(|_| ApiError::invalid_request("Provide complete bank details"))?;
        if [&d.beneficiary, &d.bank, &d.account].into_iter().any(|s| {
            s.trim().is_empty() || s.trim() != s || s.len() > 200 || s.chars().any(char::is_control)
        }) || d.currency.len() != 3
            || !d.currency.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Err(ApiError::invalid_request(
                "Provide complete bank details and a three-letter currency",
            ));
        }
        Some(json!(d))
    };
    let data = state
        .store
        .save_bank_details(revision, details)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":data})))
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/bank",
///   "method": "get",
///   "operation": {
///     "operationId": "getCustomerBankPaymentDetails",
///     "summary": "Read customer-scoped bank transfer instructions with organization memo",
///     "description": "Authorized billing reader for the organization required. Returns null when bank transfer details are not configured.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "organization",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Customer bank transfer instructions or null",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "oneOf": [
///                     { "$ref": "#/components/schemas/CustomerBankPaymentDetails" },
///                     { "type": "null" }
///                   ]
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "404": { "description": "Organization unavailable in authorized scope" }
///     }
///   }
/// }
/// ```
pub async fn customer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Read)
        .await?;
    if !auth.permits_billing_account(org) {
        return Err(ApiError::not_found());
    }
    let data = state
        .store
        .customer_bank_details(org)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"data":data})))
}
