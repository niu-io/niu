//! Platform financial account discovery; never reused by customer routes.
use super::{ApiError, AppState, HeaderMap, Json, Path, Query, State, Uuid, Value};
use axum::http::StatusCode;
use niu_storage::{CustomerOwnerOnboarding, CustomerPricingItemInput, OperatorAuditActor};
use serde::Deserialize;
use serde_json::json;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountPage {
    after: Option<Uuid>,
    limit: Option<i64>,
    q: Option<String>,
    kind: Option<String>,
    readiness: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCustomerPricingRequest {
    items: Vec<CustomerPricingItemInput>,
}

async fn actor(state: &AppState, headers: &HeaderMap) -> Result<OperatorAuditActor, ApiError> {
    Ok(match state.authorize_platform_headers(headers).await? {
        crate::state::AdminAuthorization::Installation => OperatorAuditActor::Installation,
        crate::state::AdminAuthorization::Operator(member) => {
            OperatorAuditActor::Operator(member.id)
        }
    })
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers",
///   "method": "get",
///   "operation": {
///     "operationId": "listPlatformCustomerAccounts",
///     "summary": "Discover named customer accounts and Credits summaries for platform financial administration",
///     "description": "Explicit platform administration only, independent of ordinary company membership. Named companies, their current currency balance summaries, and a standard-unit Credits summary when issued lots exist; companies without accounts have an empty accounts array. The Credits summary exposes no atoms, lots or provenance. It is a display summary, not a spendable-capacity guarantee; the organization unit-balance endpoint remains authoritative for exact lot and expiry detail. No payment references, transactions, customer request content, Provider costs or credentials. Shares customer balance arithmetic: available equals posted balance plus approved credit minus outstanding request liability. Approval is not a cash receipt. UUID references are routing-only, never display labels. Company UUID keyset order; limit defaults to 50, maximum 100 companies. Pass next_after unchanged as after; missing cursor returns 409. Each page has one bounded read snapshot, separate pages do not share it; concurrent inserts before the cursor require refreshing. No funds, accounts or policies are created. Cache-Control no-store.",
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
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
///           "maximum": 100,
///           "default": 50
///         }
///       },
///       {
///         "name": "q",
///         "in": "query",
///         "description": "Optional case-insensitive substring filter matching customer name, slug, or active member name/email (up to 120 characters).",
///         "schema": {
///           "type": "string",
///           "maxLength": 120
///         }
///       },
///       {
///         "name": "kind",
///         "in": "query",
///         "description": "Optional customer account kind filter: personal or organization.",
///         "schema": {
///           "type": "string",
///           "enum": ["personal", "organization"]
///         }
///       },
///       {
///         "name": "readiness",
///         "in": "query",
///         "description": "Optional customer service readiness filter: ready or blocked.",
///         "schema": {
///           "type": "string",
///           "enum": ["ready", "blocked"]
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Named company account page",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_after"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": [
///                       "organization_id",
///                       "organization_name",
///                       "accounts",
///                       "credits"
///                     ],
///                     "properties": {
///                       "organization_id": {
///                         "type": "string",
///                         "format": "uuid"
///                       },
///                       "slug": { "type": "string", "description": "Stable customer URL slug." },
///                       "organization_name": {
///                         "type": "string"
///                       },
///                       "accounts": {
///                         "type": "array",
///                         "items": {
///                           "type": "object",
///                           "required": [
///                             "currency",
///                             "balance_nanos",
///                             "reserved_nanos",
///                             "outstanding_nanos",
///                             "available_nanos",
///                             "credit_limit_nanos",
///                             "unlimited_credit",
///                             "policy_revision",
///                             "warning_threshold_nanos",
///                             "low_balance",
///                             "posted_credit_exhausted"
///                           ],
///                           "properties": {
///                             "currency": {
///                               "type": "string"
///                             },
///                             "balance_nanos": {
///                               "type": "string"
///                             },
///                             "reserved_nanos": {
///                               "type": "string"
///                             },
///                             "outstanding_nanos": {
///                               "type": "string"
///                             },
///                             "available_nanos": {
///                               "type": "string"
///                             },
///                             "credit_limit_nanos": {
///                               "type": "string"
///                             },
///                             "unlimited_credit": {
///                               "type": "boolean"
///                             },
///                             "policy_revision": {
///                               "type": "string"
///                             },
///                             "warning_threshold_nanos": {
///                               "type": [
///                                 "string",
///                                 "null"
///                               ]
///                             },
///                             "low_balance": {
///                               "type": "boolean"
///                             },
///                             "posted_credit_exhausted": {
///                               "type": "boolean"
///                             }
///                           }
///                         }
///                       },
///                       "credits": {
///                         "type": [
///                           "object",
///                           "null"
///                         ],
///                         "description": "Largest positive standard-unit Credits balance summary; the current definition breaks equal-amount ties. Null when the company has no issued Credits lots. Exact decimal string in standard units; no atoms, lots or provenance. additional_units counts other unit definitions with a positive balance.",
///                         "additionalProperties": false,
///                         "required": [
///                           "name",
///                           "display_precision",
///                           "available",
///                           "additional_units"
///                         ],
///                         "properties": {
///                           "name": {
///                             "type": "string"
///                           },
///                           "display_precision": {
///                             "type": "integer",
///                             "minimum": 0,
///                             "maximum": 9
///                           },
///                           "available": {
///                             "type": "string",
///                             "pattern": "^-?[0-9]+(?:\\.[0-9]+)?$"
///                           },
///                           "additional_units": {
///                             "type": "integer",
///                             "minimum": 0
///                           }
///                         }
///                       },
///                       "service_readiness": {
///                         "type": "object",
///                         "description": "Live inference service readiness for this customer account, matching the payment readiness admission predicate.",
///                         "required": [
///                           "ready",
///                           "reason",
///                           "has_funding_arrangement",
///                           "online_checkout_ready"
///                         ],
///                         "properties": {
///                           "ready": { "type": "boolean" },
///                           "reason": {
///                             "type": ["string", "null"],
///                             "enum": ["currency_required", "payment_setup_required", null]
///                           },
///                           "has_funding_arrangement": { "type": "boolean" },
///                           "online_checkout_ready": { "type": "boolean" }
///                         }
///                       }
///                     }
///                   }
///                 },
///                 "next_after": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 },
///                 "readiness_summary": {
///                   "type": "object",
///                   "description": "Installation-wide customer readiness summary across all customer accounts.",
///                   "required": [
///                     "operating_mode",
///                     "currency_configured",
///                     "online_checkout_ready",
///                     "blocked_customer_count"
///                   ],
///                   "properties": {
///                     "operating_mode": {
///                       "type": "string",
///                       "enum": ["internal", "resale"]
///                     },
///                     "currency_configured": { "type": "boolean" },
///                     "online_checkout_ready": { "type": "boolean" },
///                     "blocked_customer_count": { "type": "integer", "minimum": 0 }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid query or page size"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Platform administration required"
///       },
///       "409": {
///         "description": "Missing company cursor"
///       }
///     }
///   }
/// }
/// ```
fn customer_service_readiness_json(
    operating_mode: crate::state::OperatingMode,
    online_checkout_ready: bool,
    base_reason: Option<&str>,
    has_funding_arrangement: bool,
) -> Value {
    let ready = operating_mode == crate::state::OperatingMode::Internal
        || online_checkout_ready
        || has_funding_arrangement;
    let reason = if ready {
        Value::Null
    } else {
        Value::String(base_reason.unwrap_or("payment_setup_required").to_owned())
    };
    json!({
        "ready": ready,
        "reason": reason,
        "has_funding_arrangement": has_funding_arrangement,
        "online_checkout_ready": online_checkout_ready,
    })
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<AccountPage>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let query = page
        .q
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if query.is_some_and(|value| value.chars().count() > 120) {
        return Err(ApiError::invalid_request(
            "Search query must be at most 120 characters",
        ));
    }
    let kind = page
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(value) = kind
        && !matches!(value, "personal" | "organization")
    {
        return Err(ApiError::invalid_request(
            "kind must be personal or organization",
        ));
    }
    let readiness_filter = page
        .readiness
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(value) = readiness_filter
        && !matches!(value, "ready" | "blocked")
    {
        return Err(ApiError::invalid_request(
            "readiness must be ready or blocked",
        ));
    }
    let base_readiness = crate::payments::readiness::inspect(&state).await?;
    let currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?;
    let operating_mode = state.operating_mode;
    let online_checkout_ready = base_readiness.ready;
    let blocked_customer_count =
        if operating_mode == crate::state::OperatingMode::Internal || online_checkout_ready {
            0
        } else {
            state
                .store
                .count_organizations_without_funding_arrangement(currency.as_deref())
                .await
                .map_err(ApiError::from_store)?
        };
    let readiness_summary = json!({
        "operating_mode": match operating_mode {
            crate::state::OperatingMode::Internal => "internal",
            crate::state::OperatingMode::Resale => "resale",
        },
        "currency_configured": currency.is_some(),
        "online_checkout_ready": online_checkout_ready,
        "blocked_customer_count": blocked_customer_count,
    });

    // Short-circuit impossible readiness filter states without scanning organizations.
    let (empty_shortcut, funding_filter) = match readiness_filter {
        Some("blocked")
            if operating_mode == crate::state::OperatingMode::Internal || online_checkout_ready =>
        {
            (true, None)
        }
        Some("blocked") => match currency.as_deref() {
            Some(c) => (false, Some((false, c))),
            None => (false, None),
        },
        Some("ready")
            if operating_mode == crate::state::OperatingMode::Internal || online_checkout_ready =>
        {
            (false, None)
        }
        Some("ready") => match currency.as_deref() {
            Some(c) => (false, Some((true, c))),
            None => (true, None),
        },
        _ => (false, None),
    };

    if empty_shortcut {
        return Ok(Json(json!({
            "data": [],
            "next_after": Value::Null,
            "readiness_summary": readiness_summary,
        })));
    }

    let mut result = state
        .store
        .platform_customer_accounts(
            page.after,
            page.limit.unwrap_or(50),
            query,
            kind,
            funding_filter,
        )
        .await
        .map_err(ApiError::from_store)?;
    if let Some(items) = result.get_mut("data").and_then(Value::as_array_mut) {
        let ids: Vec<Uuid> = items
            .iter()
            .filter_map(|item| item.get("organization_id").and_then(Value::as_str))
            .filter_map(|raw| Uuid::parse_str(raw).ok())
            .collect();
        let funded = if let Some(currency) = currency.as_deref() {
            state
                .store
                .organizations_with_funding_arrangement(&ids, currency)
                .await
                .map_err(ApiError::from_store)?
        } else {
            std::collections::BTreeSet::new()
        };
        for item in items.iter_mut() {
            let org_id = item
                .get("organization_id")
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok());
            let has_funding = org_id.is_some_and(|id| funded.contains(&id));
            if let Some(map) = item.as_object_mut() {
                map.insert(
                    "service_readiness".to_owned(),
                    customer_service_readiness_json(
                        operating_mode,
                        online_checkout_ready,
                        base_readiness.reason,
                        has_funding,
                    ),
                );
            }
        }
    }
    if let Some(root) = result.as_object_mut() {
        root.insert("readiness_summary".to_owned(), readiness_summary);
    }
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardCustomerOwnerInput {
    #[serde(default)]
    name: Option<String>,
    email: String,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardCustomerInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    account_kind: Option<String>,
    #[serde(default = "default_true")]
    create_default_workspace: bool,
    #[serde(default)]
    owner: Option<OnboardCustomerOwnerInput>,
    #[serde(default)]
    trial_credit_nanos: Option<String>,
}

fn default_true() -> bool {
    true
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers",
///   "method": "post",
///   "operation": {
///     "operationId": "onboardPlatformCustomer",
///     "summary": "Atomically onboard a customer account, Default workspace, optional owner sign-in, and optional trial credit",
///     "description": "Explicit platform administration required. Commits the customer organization (or personal customer account), its currency balance account, optional Default workspace, optional owner sign-in credential (8 to 1024 bytes), and optional noncash trial credit grant in a single PostgreSQL transaction. Any validation or duplicate-email error rolls back completely without leaving partial organizations, workspaces, or operators. Supports Idempotency-Key for safe network retries.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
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
///             "properties": {
///               "name": { "type": "string", "minLength": 1, "maxLength": 200 },
///               "account_kind": { "type": "string", "enum": ["personal", "organization"], "default": "organization" },
///               "create_default_workspace": { "type": "boolean", "default": true },
///               "owner": {
///                 "type": ["object", "null"],
///                 "additionalProperties": false,
///                 "required": ["email"],
///                 "properties": {
///                   "name": { "type": ["string", "null"], "maxLength": 200 },
///                   "email": { "type": "string", "maxLength": 254 },
///                   "password": { "type": ["string", "null"], "minLength": 8, "maxLength": 1024, "writeOnly": true, "description": "Optional explicit initial password. Omit to mint a one-time self-set-password setup link so administrators never handle plaintext credentials." }
///                 }
///               },
///               "trial_credit_nanos": {
///                 "type": ["string", "null"],
///                 "pattern": "^[1-9][0-9]{0,18}$"
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Customer onboarded atomically (or identical idempotent replay returned)"
///       },
///       "400": { "description": "Invalid customer name, email, password, or trial credit amount" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "409": { "description": "Owner email is already registered or Idempotency-Key reused with different input" }
///     }
///   }
/// }
/// ```
pub async fn onboard_customer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OnboardCustomerInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = actor(&state, &headers).await?;
    let creation_key = crate::admin::creation_idempotency_key(&headers)?;
    let account_kind = match input.account_kind.as_deref() {
        None | Some("organization") => "organization",
        Some("personal") => "personal",
        Some(_) => {
            return Err(ApiError::invalid_request(
                "account_kind must be personal or organization",
            ));
        }
    };
    let currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());

    let trial_credit_nanos = match input.trial_credit_nanos.as_deref() {
        None | Some("") => None,
        Some(raw) => {
            if raw.starts_with('0') {
                return Err(ApiError::invalid_request(
                    "trial_credit_nanos must be a positive exact integer without leading zeroes",
                ));
            }
            let nanos = super::exact_nonnegative_integer(raw)?;
            if nanos <= 0 {
                return Err(ApiError::invalid_request(
                    "trial_credit_nanos must be positive",
                ));
            }
            Some(nanos)
        }
    };

    let explicit_name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let prepared_owner = match input.owner {
        Some(owner_in) => {
            let trimmed_email = owner_in.email.trim();
            if !niu_storage::is_valid_email_address(trimmed_email) {
                return Err(ApiError::invalid_request("Enter a valid email address"));
            }
            let email_prefix = trimmed_email
                .split('@')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(trimmed_email);
            let owner_name = owner_in
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(explicit_name)
                .unwrap_or(email_prefix)
                .to_owned();
            let explicit_password = owner_in.password.filter(|p| !p.is_empty());
            let issue_password_setup_link = explicit_password.is_none();
            let raw_password = explicit_password.unwrap_or_else(|| {
                // High-entropy unusable placeholder — never returned or logged; the owner
                // chooses their real password via the single-use setup link.
                format!(
                    "NiuSetup!{}{}",
                    Uuid::new_v4().simple(),
                    Uuid::new_v4().simple()
                )
            });
            let password_hash = crate::admin::passwords::hash_member_password_for_admin(
                &state,
                &headers,
                raw_password,
            )
            .await?;
            Some((
                owner_name,
                trimmed_email.to_owned(),
                password_hash,
                issue_password_setup_link,
            ))
        }
        None => None,
    };

    let customer_name = explicit_name
        .map(str::to_owned)
        .or_else(|| {
            prepared_owner
                .as_ref()
                .map(|(owner_name, _, _, _)| owner_name.clone())
        })
        .ok_or_else(|| ApiError::invalid_request("Customer name is required"))?;

    let created = state
        .store
        .onboard_platform_customer(
            &customer_name,
            account_kind,
            &currency,
            input.create_default_workspace,
            prepared_owner.as_ref().map(
                |(name, email, password_hash, issue_password_setup_link)| CustomerOwnerOnboarding {
                    name,
                    email,
                    password_hash,
                    issue_password_setup_link: *issue_password_setup_link,
                },
            ),
            trial_credit_nanos,
            creation_key.as_deref(),
            actor,
        )
        .await
        .map_err(ApiError::from_store)?;

    let mut email_sent = false;
    if let (Some(setup_path), Some(recipient_email), Some(mailer), Some(auth)) = (
        created.password_setup_path.as_deref(),
        created.owner_email.as_deref(),
        state.email.as_deref(),
        state.password_auth.as_deref(),
    ) {
        let setup_url = format!("{}{}", auth.origin(), setup_path);
        let brand = crate::admin::passwords::brand_display_name(&state).await;
        email_sent = mailer
            .send_password_reset(recipient_email, &setup_url, &brand)
            .await
            .is_ok();
    }

    let mut payload =
        serde_json::to_value(&created).map_err(|_| ApiError::storage_unavailable())?;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("password_setup_email_sent".to_owned(), json!(email_sent));
    }

    Ok((StatusCode::CREATED, Json(json!({ "data": payload }))))
}

#[derive(Deserialize)]
pub struct CustomerEmailAvailabilityQuery {
    email: String,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/availability",
///   "method": "get",
///   "operation": {
///     "operationId": "checkCustomerEmailAvailability",
///     "summary": "Check whether a customer owner email is available before onboarding",
///     "description": "Explicit platform administration required. Checks whether the supplied email address is already bound to an existing sign-in account so administrators receive immediate feedback before submitting atomic customer onboarding. Final uniqueness remains enforced atomically inside POST /api/v1/admin/customers.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "email", "in": "query", "required": true, "schema": { "type": "string", "maxLength": 254 } }
///     ],
///     "responses": {
///       "200": { "description": "Availability status" },
///       "400": { "description": "Invalid email format" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" }
///     }
///   }
/// }
/// ```
pub async fn check_customer_email_availability(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CustomerEmailAvailabilityQuery>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let trimmed = query.email.trim();
    if !niu_storage::is_valid_email_address(trimmed) {
        return Err(ApiError::invalid_request("Enter a valid email address"));
    }
    let available = state
        .store
        .customer_email_available(trimmed)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({
        "data": {
            "email": trimmed.to_ascii_lowercase(),
            "available": available
        }
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerStatusInput {
    active: bool,
    #[serde(default)]
    reason: Option<String>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/{customer}/status",
///   "method": "put",
///   "operation": {
///     "operationId": "setPlatformCustomerStatus",
///     "summary": "Suspend or reactivate a customer organization while preserving financial history",
///     "description": "Explicit platform administration required. Suspending a customer immediately blocks new inference dispatches across all its API keys while allowing in-flight attempts to settle and keeping all financial ledgers, balances, and request history read-only and non-deletable.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "customer", "in": "path", "required": true, "schema": { "type": "string" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["active"],
///             "properties": {
///               "active": { "type": "boolean" },
///               "reason": { "type": ["string", "null"], "maxLength": 500 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": { "description": "Updated customer lifecycle status and in-flight settlement counts" },
///       "400": { "description": "Invalid reason" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Customer not found" }
///     }
///   }
/// }
/// ```
pub async fn set_customer_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(customer): Path<String>,
    Json(input): Json<CustomerStatusInput>,
) -> Result<Json<Value>, ApiError> {
    let actor = actor(&state, &headers).await?;
    let updated = state
        .store
        .set_organization_active(&customer, input.active, input.reason.as_deref(), actor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": updated })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/{customer}",
///   "method": "get",
///   "operation": {
///     "operationId": "getPlatformCustomer",
///     "summary": "Read one customer company's overview, balances, workspaces, members, and recent billing activity",
///     "description": "Explicit platform administration required. Returns one named customer company with its currency accounts, Credits summary, owner/members, workspaces, active custom price count, and recent customer-facing balance entries in a single bounded read snapshot. Returns 404 when the organization does not exist.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "customer",
///         "in": "path",
///         "required": true,
///         "description": "Stable customer slug or legacy organization UUID.",
///         "schema": { "type": "string" }
///       }
///     ],
///     "responses": {
///       "200": { "description": "Customer company summary" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Customer not found" }
///     }
///   }
/// }
/// ```
pub async fn get_customer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(customer): Path<String>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let mut data = state
        .store
        .platform_customer_account(customer)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let base_readiness = crate::payments::readiness::inspect(&state).await?;
    let currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?;
    let org_id = data
        .get("organization_id")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let has_funding = match (org_id, currency.as_deref()) {
        (Some(id), Some(currency)) => state
            .store
            .customer_has_funding_arrangement(id, currency)
            .await
            .map_err(ApiError::from_store)?,
        _ => false,
    };
    if let Some(map) = data.as_object_mut() {
        map.insert(
            "service_readiness".to_owned(),
            customer_service_readiness_json(
                state.operating_mode,
                base_readiness.ready,
                base_readiness.reason,
                has_funding,
            ),
        );
    }
    Ok(Json(json!({ "data": data })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/{customer}/pricing",
///   "method": "get",
///   "operation": {
///     "operationId": "listPlatformCustomerPricing",
///     "summary": "List platform standard prices paired with one customer's active customer-specific prices",
///     "description": "Explicit platform administration required. Returns every published platform standard price along with this customer's active or scheduled customer-specific selling schedule in one bounded read snapshot. Never exposes supplier procurement prices or other customers' schedules.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "customer",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": { "description": "Customer pricing overview" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Customer not found" }
///     }
///   }
/// }
/// ```
pub async fn get_customer_pricing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(customer): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let data = state
        .store
        .platform_customer_pricing(customer)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": data })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/{customer}/pricing",
///   "method": "put",
///   "operation": {
///     "operationId": "setPlatformCustomerPricing",
///     "summary": "Atomically set or reset customer-specific model prices",
///     "description": "Explicit platform administration required. Atomically retires prior active/scheduled customer-specific rules on each targeted standard price and publishes the explicit replacement selling schedule (never exceeding platform standard price). Passing schedule as null resets the model to platform standard pricing.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "customer",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": { "description": "Updated customer pricing summary" },
///       "400": { "description": "Invalid selling schedule" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Customer or standard price not found" }
///     }
///   }
/// }
/// ```
pub async fn set_customer_pricing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(customer): Path<Uuid>,
    Json(body): Json<SetCustomerPricingRequest>,
) -> Result<Json<Value>, ApiError> {
    let actor = actor(&state, &headers).await?;
    let data = state
        .store
        .set_platform_customer_pricing(customer, body.items, actor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": data })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/customers/{customer}/pricing/{price}",
///   "method": "delete",
///   "operation": {
///     "operationId": "resetPlatformCustomerModelPricing",
///     "summary": "Reset one model's customer-specific price back to platform standard pricing",
///     "description": "Explicit platform administration required. Retires active or scheduled customer-specific selling schedules for the specified customer and standard price, returning future requests to platform standard pricing without altering historical request charges.",
///     "x-niu-implementation": "implemented",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "customer",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       },
///       {
///         "name": "price",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": { "description": "Customer model pricing reset" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Customer or standard price not found" }
///     }
///   }
/// }
/// ```
pub async fn reset_customer_model_pricing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((customer, price)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let actor = actor(&state, &headers).await?;
    let data = state
        .store
        .reset_platform_customer_model_pricing(customer, price, actor)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": data })))
}
