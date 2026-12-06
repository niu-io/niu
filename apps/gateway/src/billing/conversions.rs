//! Administrator cross-currency customer balance conversions.
//!
//! Atomically debits spendable positive balance in a legacy currency account and
//! credits the converted amount into the target currency account (e.g. migrating
//! legacy USD balances into CNY after switching platform_currency).
use super::{ApiError, AppState, HeaderMap, Json, Path, Query, State, Uuid, Value};
use niu_storage::{CustomerBalanceConversionInput, OperatorAuditActor};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversionInput {
    source_currency: String,
    target_currency: String,
    #[serde(default)]
    source_amount_nanos: Option<String>,
    exchange_rate: String,
    reason: String,
    idempotency_key: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListConversionsQuery {
    #[serde(default)]
    limit: Option<i64>,
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/conversions",
///   "method": "post",
///   "operation": {
///     "operationId": "convertCustomerBalance",
///     "summary": "Convert spendable legacy customer balance into another currency",
///     "description": "Explicit platform administration required. Atomically debits genuinely available positive posted balance (never borrowing credit limits or touching active reservations) from source_currency and credits the exact integer-converted amount into target_currency using paired immutable adjustment ledger entries. Exact retries with the same organization-scoped idempotency_key and matching payload return the original receipt; differing reuse returns 409 Conflict.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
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
///             "additionalProperties": false,
///             "required": [
///               "source_currency",
///               "target_currency",
///               "exchange_rate",
///               "reason",
///               "idempotency_key"
///             ],
///             "properties": {
///               "source_currency": {
///                 "type": "string",
///                 "pattern": "^[A-Z]{3}$"
///               },
///               "target_currency": {
///                 "type": "string",
///                 "pattern": "^[A-Z]{3}$"
///               },
///               "source_amount_nanos": {
///                 "type": ["string", "null"],
///                 "pattern": "^[1-9][0-9]{0,18}$",
///                 "description": "Optional exact positive nanounits to debit from source_currency. Omit to convert the entire positive spendable posted balance."
///               },
///               "exchange_rate": {
///                 "type": "string",
///                 "pattern": "^[0-9]{1,12}(\\.[0-9]{1,9})?$",
///                 "description": "Exact decimal target-per-source multiplier (for example '7.0' or '7.25'). Computed with exact integer arithmetic."
///               },
///               "reason": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 500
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
///         "description": "Immutable balance conversion receipt"
///       },
///       "400": {
///         "description": "Invalid currency, amount, exchange rate, or reason"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "402": {
///         "description": "Insufficient spendable source currency balance"
///       },
///       "403": {
///         "description": "Explicit platform administration required"
///       },
///       "409": {
///         "description": "Unknown organization or conflicting idempotency key"
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn convert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    Json(input): Json<ConversionInput>,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let actor = match auth {
        crate::state::AdminAuthorization::Installation => OperatorAuditActor::Installation,
        crate::state::AdminAuthorization::Operator(operator) => {
            OperatorAuditActor::Operator(operator.id)
        }
    };
    let source_amount_nanos = match input.source_amount_nanos.as_deref() {
        None => None,
        Some(raw) => {
            let amount = super::exact_nonnegative_integer(raw)?;
            if amount == 0 || raw.starts_with('0') {
                return Err(ApiError::invalid_request(
                    "Use a positive exact amount without leading zeroes",
                ));
            }
            Some(amount)
        }
    };
    let receipt = state
        .store
        .convert_customer_balance(
            organization,
            CustomerBalanceConversionInput {
                source_currency: &input.source_currency,
                target_currency: &input.target_currency,
                source_amount_nanos,
                exchange_rate: &input.exchange_rate,
                reason: &input.reason,
                idempotency_key: input.idempotency_key,
            },
            actor,
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(serde_json::json!({ "data": receipt })))
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/conversions",
///   "method": "get",
///   "operation": {
///     "operationId": "listCustomerBalanceConversions",
///     "summary": "List cross-currency customer balance conversions",
///     "description": "Requires platform administration or scoped customer billing read authority. Lists immutable balance conversion receipts for the organization newest first.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "organization",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       },
///       {
///         "name": "limit",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 100
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "List of balance conversion receipts"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "404": {
///         "description": "Organization missing or outside authorized scope"
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    Query(query): Query<ListConversionsQuery>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    if !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    let rows = state
        .store
        .list_customer_balance_conversions(organization, query.limit.unwrap_or(50))
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(serde_json::json!({ "data": rows })))
}
