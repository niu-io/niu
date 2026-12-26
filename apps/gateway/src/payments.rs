//! Trusted merchant reconciliation. No browser-return URL grants funding.
pub(crate) mod bank;
mod configuration;
pub(crate) mod mock_runtime;
pub(crate) mod readiness;

pub(crate) fn validate_mock_environment() -> Result<(), &'static str> {
    if std::env::var_os("NIU_MOCK_PAYMENT_URL").is_some() {
        if !cfg!(feature = "mock-payments") {
            return Err("Mock payments require --features mock-payments");
        }
        mock_runtime::public_base()?;
    }
    Ok(())
}
use crate::{error::ApiError, state::AppState};
use axum::{
    Form, Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
pub(crate) use configuration::validate_saved_configuration;
pub(crate) use configuration::{read as read_configuration_api, save as save_configuration_api};
use niu_payments::{
    zhifux::{Callback, ExpectedOrder, Merchant, cny_decimal},
    zhifux_transport::{Client, VerifiedOrder},
};
use niu_storage::AdminPermission;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    io::Read,
    path::Path as FilePath,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use uuid::Uuid;

pub(crate) async fn validate_mock_integrations(state: &AppState) -> Result<(), &'static str> {
    if mock_runtime::enabled().await
        && (state.payments.is_some()
            || configuration::runtime(state)
                .await
                .map_err(|_| "Cannot validate test payment isolation")?
                .is_some())
    {
        return Err(
            "Mock payments require an isolated installation without other merchant integrations",
        );
    }
    Ok(())
}

/// Disable automatic merchant queries without changing callbacks or manual reconciliation.
/// Absence preserves the existing enabled behavior; invalid values never disable silently.
pub(crate) fn background_polling_enabled() -> Result<bool, &'static str> {
    match env::var("NIU_PAYMENT_POLLING").as_deref() {
        Err(env::VarError::NotPresent) | Ok("true") => Ok(true),
        Ok("false") => Ok(false),
        _ => Err("NIU_PAYMENT_POLLING must be true or false"),
    }
}

/// Product support inventory, independent of merchant activation or live qualification.
/// ```openapi
/// {
///   "path": "/api/v1/admin/payments/integrations",
///   "method": "get",
///   "operation": {
///     "operationId": "listPaymentIntegrations",
///     "summary": "List supported payment integrations",
///     "description": "Installation credential or an explicit platform-administrator grant required, independent of customer company role. Capability inventory is independent of merchant activation. checkout_enabled and enabled_methods describe locally configured checkout, not merchant approval, funding or verified settlement. Customer checkout additionally requires the matching company currency account. Returns no merchant identity, endpoint or credentials. Refunds means refund initiation; query recovery is limited to the declared scope.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Supported integrations, not enabled customer checkout methods",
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
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "id",
///                       "name",
///                       "configuration",
///                       "checkout",
///                       "signed_notifications",
///                       "query_recovery",
///                       "refunds",
///                       "checkout_enabled",
///                       "enabled_methods"
///                     ],
///                     "properties": {
///                       "id": {
///                         "type": "string",
///                         "enum": [
///                           "stripe"
///                         ]
///                       },
///                       "name": {
///                         "type": "string"
///                       },
///                       "configuration": {
///                         "type": "string",
///                         "enum": [
///                           "administration_api",
///                           "server_environment",
///                           "server_file"
///                         ]
///                       },
///                       "checkout": {
///                         "type": "boolean"
///                       },
///                       "signed_notifications": {
///                         "type": "boolean"
///                       },
///                       "query_recovery": {
///                         "type": "string",
///                         "enum": [
///                           "unsupported",
///                           "bound_session",
///                           "saved_order"
///                         ]
///                       },
///                       "refunds": {
///                         "type": "boolean"
///                       },
///                       "checkout_enabled": {
///                         "type": "boolean",
///                         "description": "A local checkout configuration is enabled; this does not certify merchant activation or actual payment."
///                       },
///                       "enabled_methods": {
///                         "type": "array",
///                         "items": {
///                           "type": "string"
///                         },
///                         "description": "Configured method identifiers; empty when checkout is disabled. No company balance-account eligibility is implied."
///                       }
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
///         "description": "Platform administration authority required"
///       }
///     }
///   }
/// }
/// ```
pub(crate) async fn integrations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let mock_enabled = !mock_runtime::available() || mock_runtime::enabled().await;
    let stripe_checkout = state
        .stripe_payments
        .as_ref()
        .and_then(|runtime| runtime.checkout.as_ref())
        .filter(|_| mock_enabled);
    Ok(Json(json!({"data": [
        {"id":"stripe", "name":if env::var_os("NIU_MOCK_PAYMENT_URL").is_some() { "Mock payments (test only)" } else { "Stripe" }, "configuration":"server_environment",
         "checkout":true, "signed_notifications":true, "query_recovery":"bound_session",
         "refunds":false, "checkout_enabled":stripe_checkout.is_some(),
         "enabled_methods":stripe_checkout.map(|checkout| checkout.methods.as_slice()).unwrap_or_default()}
    ]})))
}

// Not Debug or Serialize: this file contains merchant credentials.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    api_root: String,
    merchant: String,
    secret: String,
    checkout_origins: Vec<String>,
    notify_url: String,
    payment_methods: Vec<String>,
}
fn read_configuration(path: &FilePath) -> Result<Configuration, &'static str> {
    let metadata =
        std::fs::symlink_metadata(path).map_err(|_| "Cannot read private payment configuration")?;
    if !metadata.is_file() {
        return Err("Invalid private payment configuration file");
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .map_err(|_| "Cannot read private payment configuration")?;
    // Check the opened descriptor, so replacing the path cannot bypass limits.
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot read private payment configuration")?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 {
        return Err("Invalid private payment configuration file");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("Payment configuration must be readable only by its owner");
        }
    }
    let mut bytes = Vec::new();
    file.take(16 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read private payment configuration")?;
    if bytes.len() > 16 * 1024 {
        return Err("Invalid private payment configuration file");
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid private payment configuration")
}
pub(crate) struct Runtime {
    callback_merchant: Merchant,
    merchant: String,
    client: Client,
    query_started: Mutex<Option<Instant>>,
    notify_url: String,
    payment_methods: Vec<String>,
}
enum SettleOutcome {
    Probed(Result<(), ApiError>),
    RateLimited(ApiError),
}

impl Runtime {
    pub(crate) async fn recover_next(
        &self,
        state: &AppState,
        after: Option<Uuid>,
    ) -> Result<Option<Uuid>, ApiError> {
        let Some(order) = state
            .store
            .pending_customer_topup("zhifux", &self.merchant, after)
            .await
            .map_err(ApiError::from_store)?
        else {
            return Ok(None);
        };
        // Advance only after an order has actually been probed so rate-limited ticks
        // do not skip unprobed orders in multi-replica deployments.
        match self
            .settle_order(state, order.organization_id, order.id)
            .await
        {
            SettleOutcome::RateLimited(_) => {
                tracing::debug!("Payment reconciliation rate-limited; retaining recovery cursor");
                Ok(after)
            }
            SettleOutcome::Probed(result) => {
                if result.is_err() {
                    tracing::debug!("Saved payment remains unresolved; reconciliation will retry");
                }
                Ok(Some(order.id))
            }
        }
    }

    pub(crate) async fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Some(path) = env::var_os("NIU_ZHIFUX_CONFIG_FILE") else {
            return Ok(None);
        };
        let configuration = read_configuration(FilePath::new(&path))?;
        let callback_merchant =
            Merchant::new(configuration.merchant.clone(), configuration.secret.clone())?;
        let merchant = Merchant::new(configuration.merchant.clone(), configuration.secret)?;
        if configuration.payment_methods.is_empty() || configuration.payment_methods.len() > 16 {
            return Err("Configure between one and sixteen qualified payment methods".into());
        }
        let mut unique = std::collections::HashSet::new();
        for method in &configuration.payment_methods {
            if !unique.insert(method) {
                return Err("Duplicate payment method configuration".into());
            }
            merchant.start_parameters(
                "ConfigurationCheck",
                1_000_000_000,
                method,
                &configuration.notify_url,
            )?;
        }
        let client = Client::new(
            &configuration.api_root,
            merchant,
            &configuration.checkout_origins,
        )
        .await?;
        Ok(Some(Self {
            callback_merchant,
            merchant: configuration.merchant,
            client,
            query_started: Mutex::new(None),
            notify_url: configuration.notify_url,
            payment_methods: configuration.payment_methods,
        }))
    }

    async fn settle(
        &self,
        state: &AppState,
        organization: Uuid,
        order: Uuid,
    ) -> Result<(), ApiError> {
        match self.settle_order(state, organization, order).await {
            SettleOutcome::Probed(result) => result,
            SettleOutcome::RateLimited(error) => Err(error),
        }
    }

    async fn settle_order(
        &self,
        state: &AppState,
        organization: Uuid,
        order: Uuid,
    ) -> SettleOutcome {
        let saved = match state
            .store
            .customer_topup(organization, order)
            .await
            .map_err(ApiError::from_store)
        {
            Ok(Some(saved)) => saved,
            Ok(None) => return SettleOutcome::Probed(Err(ApiError::not_found())),
            Err(error) => return SettleOutcome::Probed(Err(error)),
        };
        if saved.aggregator != "zhifux"
            || saved.merchant != self.merchant
            || saved.currency != "CNY"
        {
            return SettleOutcome::Probed(Err(ApiError::invalid_request(
                "Saved payment requires its original merchant and currency configuration",
            )));
        }
        if cny_decimal(saved.amount_nanos).is_err() {
            return SettleOutcome::Probed(Err(ApiError::invalid_request(
                "Saved payment amount requires reconciliation",
            )));
        }
        // Enforce merchant query spacing without an unbounded waiting queue.
        // The lock covers query and settlement; failures also consume spacing.
        let mut started = match self.query_started.try_lock() {
            Ok(started) => started,
            Err(_) => {
                return SettleOutcome::RateLimited(ApiError::upstream_message(
                    "Payment reconciliation is busy; retry later",
                ));
            }
        };
        if started.is_some_and(|time| time.elapsed() < Duration::from_secs(3)) {
            return SettleOutcome::RateLimited(ApiError::upstream_message(
                "Payment reconciliation is rate limited; retry later",
            ));
        }
        match state
            .store
            .claim_payment_query("zhifux", &self.merchant)
            .await
            .map_err(ApiError::from_store)
        {
            Ok(true) => {
                *started = Some(Instant::now());
            }
            Ok(false) => {
                return SettleOutcome::RateLimited(ApiError::upstream_message(
                    "Payment reconciliation is rate limited; retry later",
                ));
            }
            Err(error) => return SettleOutcome::Probed(Err(error)),
        }
        let number = order.simple().to_string();
        let evidence = match self
            .client
            .query_order(&number, saved.amount_nanos, &saved.payment_method)
            .await
        {
            Ok(evidence) => evidence,
            Err(error) => {
                let api_error = if let niu_payments::zhifux_transport::Error::Rejected { code } =
                    error
                {
                    tracing::warn!(
                        code,
                        "Payment query rejected; saved order remains unresolved"
                    );
                    ApiError::upstream_message(if code == 6003 {
                        "Payment merchant query access is not enabled (code 6003); saved order requires reconciliation"
                    } else {
                        "Payment query was rejected; saved order requires reconciliation"
                    })
                } else {
                    ApiError::upstream_message(
                        "Payment is not independently confirmed; saved order requires reconciliation",
                    )
                };
                return SettleOutcome::Probed(Err(api_error));
            }
        };
        let result = apply_verified_order(&state.store, organization, order, evidence).await;
        if result.is_ok()
            && let Err(error) = state
                .store
                .verify_payment_notified_settlement(
                    order,
                    "zhifux",
                    &readiness::zhifux_configuration_digest(self),
                )
                .await
        {
            return SettleOutcome::Probed(Err(ApiError::from_store(error)));
        }
        SettleOutcome::Probed(result)
    }
}

/// Only independently verified merchant query evidence reaches this path.
async fn apply_verified_order(
    store: &niu_storage::Store,
    organization: Uuid,
    order: Uuid,
    evidence: VerifiedOrder,
) -> Result<(), ApiError> {
    let evidence = match evidence {
        VerifiedOrder::Pending { platform_reference } => {
            store
                .bind_customer_topup_provider(organization, order, &platform_reference)
                .await
                .map_err(ApiError::from_store)?;
            return Err(ApiError::upstream_message("Payment is still pending"));
        }
        VerifiedOrder::Closed { platform_reference } => {
            store
                .bind_customer_topup_provider(organization, order, &platform_reference)
                .await
                .map_err(ApiError::from_store)?;
            store
                .close_verified_customer_topup(organization, order, &platform_reference)
                .await
                .map_err(ApiError::from_store)?;
            return Ok(());
        }
        VerifiedOrder::Paid(payment) => payment,
    };
    store
        .bind_customer_topup_provider(organization, order, &evidence.platform_reference)
        .await
        .map_err(ApiError::from_store)?;
    store
        .settle_verified_customer_topup(
            organization,
            order,
            &evidence.platform_reference,
            evidence.amount_nanos,
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(())
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PaymentGatewaySelection {
    Epay,
    Stripe,
    Zhifux,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateTopup {
    quote_id: Option<Uuid>,
    payment_gateway: Option<PaymentGatewaySelection>,
    currency: Option<String>,
    amount_nanos: String,
    payment_method: String,
    idempotency_key: Uuid,
}

// Extra unsigned vendor fields are deliberately ignored, never funding evidence.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notification {
    merchant_num: String,
    order_no: String,
    amount: String,
    state: String,
    sign: String,
}
async fn accept_notification(
    store: &niu_storage::Store,
    merchant: &Merchant,
    merchant_number: &str,
    input: &Notification,
) -> Result<(), ApiError> {
    if input.order_no.len() != 32 || !input.order_no.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::invalid_request("Invalid payment notification"));
    }
    let order = Uuid::parse_str(&input.order_no)
        .map_err(|_| ApiError::invalid_request("Invalid payment notification"))?;
    let saved = store
        .customer_topup_for_callback("zhifux", merchant_number, order)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if saved.currency != "CNY" {
        return Err(ApiError::invalid_request("Invalid payment notification"));
    }
    let number = order.simple().to_string();
    merchant
        .verify_callback(
            &ExpectedOrder {
                number: &number,
                platform_number: "",
                amount_nanos: saved.amount_nanos,
                pay_type: &saved.payment_method,
            },
            &Callback {
                merchant: &input.merchant_num,
                order: &input.order_no,
                state: &input.state,
                amount: &input.amount,
                signature: &input.sign,
            },
        )
        .map_err(|_| ApiError::invalid_request("Invalid payment notification"))?;
    store
        .record_verified_topup_notification(saved.organization_id, order)
        .await
        .map_err(ApiError::from_store)
}

pub(crate) async fn notify(
    State(state): State<AppState>,
    Form(input): Form<Notification>,
) -> Result<&'static str, ApiError> {
    let runtime = state
        .payments
        .as_ref()
        .ok_or_else(|| ApiError::upstream_message("Payment integration is not configured"))?;
    // A receipt commits before acknowledgment; the worker independently verifies
    // actual payment. This callback never creates a paid ledger entry.
    tokio::time::timeout(Duration::from_secs(2), async {
        accept_notification(
            &state.store,
            &runtime.callback_merchant,
            &runtime.merchant,
            &input,
        )
        .await?;
        let order = Uuid::parse_str(&input.order_no)
            .map_err(|_| ApiError::invalid_request("Invalid payment notification"))?;
        state
            .store
            .record_payment_signed_notification(
                order,
                "zhifux",
                &readiness::zhifux_configuration_digest(runtime),
            )
            .await
            .map_err(ApiError::from_store)
    })
    .await
    .map_err(|_| {
        ApiError::upstream_message("Payment notification processing timed out; retry delivery")
    })??;
    Ok("success")
}

/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/topups",
///   "method": "post",
///   "operation": {
///     "operationId": "createCustomerTopup",
///     "summary": "Create or recover a company prepaid top-up",
///     "description": "Organization-wide owner/admin with write access or installation administrator only. Requires an enabled method and an existing account in the selected integration's currency. New online orders use Stripe and its configured currency and minor-unit precision. Replay the same idempotency key and intent after an uncertain response. Verified payment gates funding. Credits-mode settlement issues the original quoted unit quantity in a separate lot; it does not credit the monetary wallet. The purchase rule is pinned before checkout and later publication cannot change it. Simulated payment provenance is retained with zero verified cash backing.",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "amount_nanos",
///               "payment_method",
///               "idempotency_key"
///             ],
///             "properties": {
///               "currency": {
///                 "type": "string",
///                 "pattern": "^[A-Z]{3}$",
///                 "description": "Optional account currency. Selects a matching enabled integration; omission preserves existing default priority. Never implies conversion."
///               },
///               "payment_gateway": {
///                 "type": "string",
///                 "enum": [
///                   "stripe"
///                 ],
///                 "description": "Optional explicit integration. Never falls through to a different gateway; omission preserves default priority."
///               },
///               "amount_nanos": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$",
///                 "description": "Exact positive account-currency nanounits, at most 9223372036854775807. CNY requires divisibility by 10000000; other currencies require their supported minor-unit precision. Never a JSON number."
///               },
///               "payment_method": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 64,
///                 "pattern": "^[A-Za-z0-9._-]+$",
///                 "description": "Must be enabled for the configured merchant."
///               },
///               "idempotency_key": {
///                 "type": "string",
///                 "format": "uuid"
///               },
///               "quote_id": {
///                 "type": "string",
///                 "format": "uuid",
///                 "description": "Required for a new Credits-mode checkout and forbidden for a new currency-mode checkout. Must be an unexpired unused quote for the same company, amount and currency. Preserve it on retries."
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Saved top-up status; checkout and pending status confer no spending capacity",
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
///                     "id",
///                     "currency",
///                     "amount_nanos",
///                     "payment_method",
///                     "status",
///                     "checkout_url"
///                   ],
///                   "properties": {
///                     "id": {
///                       "type": "string",
///                       "format": "uuid",
///                       "description": "Internal API routing reference; never display as a product label."
///                     },
///                     "currency": {
///                       "type": "string",
///                       "pattern": "^[A-Z]{3}$",
///                       "description": "Immutable saved account currency; no implicit conversion."
///                     },
///                     "amount_nanos": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$"
///                     },
///                     "payment_method": {
///                       "type": "string"
///                     },
///                     "status": {
///                       "type": "string",
///                       "enum": [
///                         "reconciliation_required",
///                         "pending",
///                         "paid",
///                         "closed"
///                       ]
///                     },
///                     "creation_unconfirmed": { "type": "boolean", "description": "A Stripe checkout creation was claimed without a confirmed merchant reference." },
///                     "checkout_url": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "uri",
///                       "description": "Validated HTTPS checkout for pending orders only; null for paid and closed orders."
///                     },
///                     "credits": {
///                       "type": [
///                         "object",
///                         "null"
///                       ],
///                       "additionalProperties": false,
///                       "required": [
///                         "credit_atoms",
///                         "definition_revision",
///                         "rule_revision",
///                         "name",
///                         "display_precision",
///                         "atoms_per_unit"
///                       ],
///                       "properties": {
///                         "credit_atoms": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "definition_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "rule_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "name": {
///                           "type": "string"
///                         },
///                         "display_precision": {
///                           "type": "integer",
///                           "minimum": 0,
///                           "maximum": 9
///                         },
///                         "atoms_per_unit": {
///                           "type": "string",
///                           "const": "1000000000"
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
///       "400": {
///         "description": "Invalid amount or unavailable payment method"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "403": {
///         "description": "Write permission required"
///       },
///       "404": {
///         "description": "Company billing access not granted"
///       },
///       "409": {
///         "description": "Missing currency account or conflicting saved intent"
///       },
///       "422": {
///         "description": "Invalid body schema or unexpected field"
///       },
///       "502": {
///         "description": "Integration unavailable or checkout creation uncertain; preserve the intent and idempotency key"
///       },
///       "503": {
///         "description": "Durable storage unavailable; no successful creation is implied"
///       }
///     },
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
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ]
///   }
/// }
/// ```
pub(crate) async fn create_topup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    Json(input): Json<CreateTopup>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Write)
        .await?;
    if !auth.can_manage_platform() && !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    let member = match auth {
        crate::state::AdminAuthorization::Installation => None,
        crate::state::AdminAuthorization::Operator(member) => Some(member),
    };
    if input.currency.as_ref().is_some_and(|currency| {
        currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase())
    }) {
        return Err(ApiError::invalid_request(
            "Provide a three-letter uppercase currency",
        ));
    }
    if input.amount_nanos.is_empty()
        || !input.amount_nanos.bytes().all(|byte| byte.is_ascii_digit())
        || !input
            .amount_nanos
            .parse::<i64>()
            .is_ok_and(|amount| amount > 0)
    {
        return Err(ApiError::invalid_request(
            "Provide an exact positive top-up amount within the supported integer range",
        ));
    }
    if input.payment_method.is_empty()
        || input.payment_method.len() > 64
        || !input
            .payment_method
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(ApiError::invalid_request(
            "Choose an enabled payment method",
        ));
    }
    if let Some(runtime) = state.stripe_payments.as_ref()
        && input
            .payment_gateway
            .is_none_or(|gateway| gateway == PaymentGatewaySelection::Stripe)
        && let Some(checkout) = runtime.checkout.as_ref()
        && checkout.methods.contains(&input.payment_method)
        && input
            .currency
            .as_deref()
            .is_none_or(|currency| currency.eq_ignore_ascii_case(&checkout.currency))
    {
        return create_stripe_topup(&state, organization, runtime, checkout, input, member).await;
    }
    Err(ApiError::invalid_request(
        "Choose an enabled Stripe payment method and currency",
    ))
}

fn present_mock_checkout(state: &AppState, view: &mut Value) {
    if let Some(checkout) = state
        .stripe_payments
        .as_ref()
        .and_then(|runtime| runtime.checkout.as_ref())
        && let Some(stored) = view["checkout_url"].as_str()
        && let Some(local) = checkout.client.mock_checkout_url(stored)
    {
        let presented = mock_runtime::public_base()
            .ok()
            .flatten()
            .and_then(|base| {
                local
                    .rsplit_once("/checkout/")
                    .map(|(_, token)| format!("{base}/checkout/{token}"))
            })
            .unwrap_or(local);
        view["checkout_url"] = json!(presented);
        view["simulated"] = json!(true);
    }
}

async fn topup_response(
    state: &AppState,
    organization: Uuid,
    order: Uuid,
) -> Result<Json<Value>, ApiError> {
    let mut view = state
        .store
        .customer_topup_view(organization, order)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    // History includes a creation timestamp; preserve the existing detail shape.
    if let Some(fields) = view.as_object_mut() {
        fields.remove("created_at");
    }
    present_mock_checkout(state, &mut view);
    Ok(Json(json!({"data": view})))
}

/// Company-scoped checkout availability; no credentials or upstream calls.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TopupHistoryQuery {
    before: Option<Uuid>,
}
/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/topups",
///   "method": "get",
///   "operation": {
///     "operationId": "listCustomerTopups",
///     "summary": "Recover company checkout history",
///     "description": "Organization-wide owner/admin with read access or installation administrator only. Backend-owned history survives browser changes. At most 100 saved intents per page, ordered by descending creation time and internal routing reference. No upstream calls, merchant credentials or procurement data. Paid/closed entries withhold checkout URLs. Traversal is a live view, not a fixed snapshot; refresh to see newly created orders. Internal IDs are routing/cursor references, never product labels. Storage reads use transaction-local 250 ms lock and 2 s statement limits; pool admission and the complete HTTP deadline are separate. Timeout returns sanitized 503, never empty or partial success. Cursor and history rows share one read-only snapshot.",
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
///         "name": "before",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "next_cursor from the previous company page. Foreign or missing cursors return conflict."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Saved checkout history page",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "data",
///                 "next_cursor"
///               ],
///               "properties": {
///                 "next_cursor": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 },
///                 "data": {
///                   "type": "array",
///                   "maxItems": 100,
///                   "items": {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "id",
///                       "currency",
///                       "amount_nanos",
///                       "payment_method",
///                       "status",
///                       "checkout_url",
///                       "created_at"
///                     ],
///                     "properties": {
///                       "id": {
///                         "type": "string",
///                         "format": "uuid",
///                         "description": "Internal routing/cursor reference; never display as a product label."
///                       },
///                       "currency": {
///                         "type": "string",
///                         "pattern": "^[A-Z]{3}$"
///                       },
///                       "amount_nanos": {
///                         "type": "string",
///                         "pattern": "^[0-9]+$"
///                       },
///                       "payment_method": {
///                         "type": "string"
///                       },
///                       "status": {
///                         "type": "string",
///                         "enum": [
///                           "reconciliation_required",
///                           "pending",
///                           "paid",
///                           "closed"
///                         ]
///                       },
///                       "creation_unconfirmed": { "type": "boolean", "description": "A Stripe checkout creation was claimed without a confirmed merchant reference." },
///                       "checkout_url": {
///                         "type": [
///                           "string",
///                           "null"
///                         ],
///                         "format": "uri"
///                       },
///                       "created_at": {
///                         "type": "string",
///                         "format": "date-time"
///                       },
///                       "credits": {
///                         "type": [
///                           "object",
///                           "null"
///                         ],
///                         "additionalProperties": false,
///                         "required": [
///                           "credit_atoms",
///                           "definition_revision",
///                           "rule_revision",
///                           "name",
///                           "display_precision",
///                           "atoms_per_unit"
///                         ],
///                         "properties": {
///                           "credit_atoms": {
///                             "type": "string",
///                             "pattern": "^[1-9][0-9]*$"
///                           },
///                           "definition_revision": {
///                             "type": "string",
///                             "pattern": "^[1-9][0-9]*$"
///                           },
///                           "rule_revision": {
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
///                           }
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
///       "400": {
///         "description": "Invalid company or cursor syntax"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "404": {
///         "description": "Company billing access not granted"
///       },
///       "409": {
///         "description": "Foreign or missing cursor"
///       },
///       "503": {
///         "description": "Durable storage unavailable"
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ]
///   }
/// }
/// ```
pub(crate) async fn topup_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    Query(query): Query<TopupHistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Read)
        .await?;
    if !auth.can_manage_platform() && !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    let (mut data, next_cursor) = state
        .store
        .customer_topup_history(organization, query.before)
        .await
        .map_err(ApiError::from_store)?;
    for item in &mut data {
        present_mock_checkout(&state, item);
    }
    Ok(Json(json!({"data":data,"next_cursor":next_cursor})))
}

/// Company-scoped checkout availability; no credentials or upstream calls.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct PaymentMethodsQuery {
    currency: Option<String>,
    payment_gateway: Option<PaymentGatewaySelection>,
}
/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/payment-methods",
///   "method": "get",
///   "operation": {
///     "operationId": "getCustomerPaymentMethods",
///     "summary": "Read company checkout availability",
///     "description": "Organization-wide owner/admin with read access or installation administrator only. Returns enabled merchant method codes for the requested currency when configured and an account exists. Omitted currency preserves the configured default. No merchant credentials, account identifiers or upstream queries. Availability does not guarantee collection or grant write permission. No FX or account provisioning is implied.",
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
///         "name": "currency",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         }
///       },
///       {
///         "name": "payment_gateway",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "enum": [
///             "stripe"
///           ]
///         },
///         "description": "Select one configured integration without falling through to another."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Configured checkout methods or explicit unavailable state",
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
///                     "currency",
///                     "payment_gateway",
///                     "available",
///                     "payment_methods",
///                     "unavailable_reason"
///                   ],
///                   "properties": {
///                     "currency": {
///                       "type": "string",
///                       "pattern": "^[A-Z]{3}$"
///                     },
///                     "available": {
///                       "type": "boolean"
///                     },
///                     "payment_methods": {
///                       "type": "array",
///                       "items": {
///                         "type": "string"
///                       },
///                       "description": "Empty when unavailable; exact configured codes otherwise."
///                     },
///                     "payment_gateway": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "enum": [
///                         "stripe",
///                         null
///                       ],
///                       "description": "Selected configured integration for these methods. Forward this value with currency when creating a top-up; null means no matching integration. This is adapter identity, not merchant credentials or a payment-method display label."
///                     },
///                     "unavailable_reason": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "enum": [
///                         "integration_unavailable",
///                         "currency_account_missing",
///                         null
///                       ]
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid company identifier or currency query"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "404": {
///         "description": "Company billing access not granted"
///       },
///       "503": {
///         "description": "Durable account storage unavailable"
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ]
///   }
/// }
/// ```
pub(crate) async fn payment_methods(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(organization): Path<Uuid>,
    axum::extract::Query(mut query): axum::extract::Query<PaymentMethodsQuery>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Read)
        .await?;
    if !auth.can_manage_platform() && !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    if query.currency.as_ref().is_some_and(|currency| {
        currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase())
    }) {
        return Err(ApiError::invalid_request(
            "Provide a three-letter uppercase currency",
        ));
    }
    if query.currency.is_none() {
        query.currency = state
            .store
            .platform_currency()
            .await
            .map_err(ApiError::from_store)?;
    }
    let accounts = state
        .store
        .customer_balance_summary(organization)
        .await
        .map_err(ApiError::from_store)?;
    if let Some(checkout) = state
        .stripe_payments
        .as_ref()
        .and_then(|runtime| runtime.checkout.as_ref())
        .filter(|_| {
            query
                .payment_gateway
                .is_none_or(|gateway| gateway == PaymentGatewaySelection::Stripe)
        })
        .filter(|checkout| {
            query
                .currency
                .as_deref()
                .is_none_or(|currency| currency.eq_ignore_ascii_case(&checkout.currency))
        })
    {
        let currency = checkout.currency.to_ascii_uppercase();
        let mock_enabled = !mock_runtime::available() || mock_runtime::enabled().await;
        let available = mock_enabled
            && accounts
                .iter()
                .any(|account| account["currency"] == currency);
        return Ok(Json(
            json!({"data":{"currency":currency,"payment_gateway":"stripe","available":available,
            "payment_methods":if available { checkout.methods.clone() } else { Vec::new() },
            "unavailable_reason":if !mock_enabled { Some("integration_unavailable") } else if available { None } else { Some("currency_account_missing") }}}),
        ));
    }
    let currency = query.currency.as_deref().unwrap_or("CNY");
    Ok(Json(
        json!({"data":{"currency":currency,"payment_gateway":null,"available":false,
        "payment_methods":[],"unavailable_reason":"integration_unavailable"}}),
    ))
}

/// Company-scoped status recovery reads durable records without upstream calls.
/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/topups/{order}",
///   "method": "get",
///   "operation": {
///     "operationId": "getCustomerTopup",
///     "summary": "Read saved company top-up status",
///     "description": "Organization-wide owner/admin with read access or installation administrator only. Reads durable records without querying the payment service. Paid and closed orders withhold checkout URLs. Internal routing references must not become product labels. No merchant, platform receipt, ledger identity, Provider cost or margin is returned. Storage reads use transaction-local 250 ms lock and 2 s statement limits; pool admission and the complete HTTP deadline are separate. Timeout returns sanitized 503, never empty or partial success.",
///     "responses": {
///       "200": {
///         "description": "Saved top-up status; checkout and pending status confer no spending capacity",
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
///                     "id",
///                     "currency",
///                     "amount_nanos",
///                     "payment_method",
///                     "status",
///                     "checkout_url"
///                   ],
///                   "properties": {
///                     "id": {
///                       "type": "string",
///                       "format": "uuid",
///                       "description": "Internal API routing reference; never display as a product label."
///                     },
///                     "currency": {
///                       "type": "string",
///                       "pattern": "^[A-Z]{3}$",
///                       "description": "Immutable saved account currency; no implicit conversion."
///                     },
///                     "amount_nanos": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$"
///                     },
///                     "payment_method": {
///                       "type": "string"
///                     },
///                     "status": {
///                       "type": "string",
///                       "enum": [
///                         "reconciliation_required",
///                         "pending",
///                         "paid",
///                         "closed"
///                       ]
///                     },
///                     "creation_unconfirmed": { "type": "boolean", "description": "A Stripe checkout creation was claimed without a confirmed merchant reference." },
///                     "checkout_url": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "uri",
///                       "description": "Validated HTTPS checkout for pending orders only; null for paid and closed orders."
///                     },
///                     "credits": {
///                       "type": [
///                         "object",
///                         "null"
///                       ],
///                       "additionalProperties": false,
///                       "required": [
///                         "credit_atoms",
///                         "definition_revision",
///                         "rule_revision",
///                         "name",
///                         "display_precision",
///                         "atoms_per_unit"
///                       ],
///                       "properties": {
///                         "credit_atoms": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "definition_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "rule_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "name": {
///                           "type": "string"
///                         },
///                         "display_precision": {
///                           "type": "integer",
///                           "minimum": 0,
///                           "maximum": 9
///                         },
///                         "atoms_per_unit": {
///                           "type": "string",
///                           "const": "1000000000"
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
///       "400": {
///         "description": "Invalid route identifier"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "404": {
///         "description": "Order missing or company billing access not granted"
///       },
///       "503": {
///         "description": "Durable storage unavailable"
///       }
///     },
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
///         "name": "order",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ]
///   }
/// }
/// ```
pub(crate) async fn topup_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((organization, order)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Read)
        .await?;
    if !auth.can_manage_platform() && !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    topup_response(&state, organization, order).await
}

/// Installation-only recovery endpoint, not a customer self-funding API.
/// Already paid or closed orders return their durable status without querying
/// an upstream merchant; authorization and organization scope still apply.
/// ```openapi
/// {
///   "path": "/api/v1/organizations/{organization}/billing/topups/{order}/reconcile",
///   "method": "post",
///   "operation": {
///     "operationId": "reconcileCustomerTopup",
///     "summary": "Independently reconcile a saved payment",
///     "description": "Installation administrator or organization-wide billing owner/admin. Queries the original configured merchant under bounded query admission. For an unbound Stripe creation claim a platform administrator may supply the Checkout Session identifier from the merchant dashboard in Stripe-Checkout-Session. It is only a lookup hint. The original configuration and an independent merchant response must match before binding. Exact verified paid evidence funds atomically once; verified closed evidence records closure without funding. Never creates a checkout or automatically retries. Already paid or closed orders return their durable status without requiring merchant configuration or an upstream query. A successful response reports durable status, not necessarily paid. EPay query recovery is unsupported (501); signed notifications remain available. Merchant activation and received-cash funding require separate deployment evidence.",
///     "responses": {
///       "200": {
///         "description": "Saved top-up status; checkout and pending status confer no spending capacity",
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
///                     "id",
///                     "currency",
///                     "amount_nanos",
///                     "payment_method",
///                     "status",
///                     "checkout_url"
///                   ],
///                   "properties": {
///                     "id": {
///                       "type": "string",
///                       "format": "uuid",
///                       "description": "Internal API routing reference; never display as a product label."
///                     },
///                     "currency": {
///                       "type": "string",
///                       "pattern": "^[A-Z]{3}$",
///                       "description": "Immutable saved account currency; no implicit conversion."
///                     },
///                     "amount_nanos": {
///                       "type": "string",
///                       "pattern": "^[0-9]+$"
///                     },
///                     "payment_method": {
///                       "type": "string"
///                     },
///                     "status": {
///                       "type": "string",
///                       "enum": [
///                         "reconciliation_required",
///                         "pending",
///                         "paid",
///                         "closed"
///                       ]
///                     },
///                     "creation_unconfirmed": { "type": "boolean", "description": "A Stripe checkout creation was claimed without a confirmed merchant reference." },
///                     "checkout_url": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "format": "uri",
///                       "description": "Validated HTTPS checkout for pending orders only; null for paid and closed orders."
///                     },
///                     "credits": {
///                       "type": [
///                         "object",
///                         "null"
///                       ],
///                       "additionalProperties": false,
///                       "required": [
///                         "credit_atoms",
///                         "definition_revision",
///                         "rule_revision",
///                         "name",
///                         "display_precision",
///                         "atoms_per_unit"
///                       ],
///                       "properties": {
///                         "credit_atoms": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "definition_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "rule_revision": {
///                           "type": "string",
///                           "pattern": "^[1-9][0-9]*$"
///                         },
///                         "name": {
///                           "type": "string"
///                         },
///                         "display_precision": {
///                           "type": "integer",
///                           "minimum": 0,
///                           "maximum": 9
///                         },
///                         "atoms_per_unit": {
///                           "type": "string",
///                           "const": "1000000000"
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
///       "400": {
///         "description": "Invalid route identifier"
///       },
///       "401": {
///         "description": "Authentication required"
///       },
///       "404": {
///         "description": "Saved order missing"
///       },
///       "503": {
///         "description": "Durable storage unavailable"
///       },
///       "403": {
///         "description": "Organization-wide billing write access required"
///       },
///       "409": {
///         "description": "Conflicting immutable identity or terminal evidence"
///       },
///       "501": {
///         "description": "Saved adapter does not support query recovery"
///       },
///       "502": {
///         "description": "Integration unavailable, unresolved payment evidence or query admission busy/rate limited"
///       }
///     },
///     "parameters": [
///       {
///         "name": "Stripe-Checkout-Session",
///         "in": "header",
///         "required": false,
///         "description": "Platform administrator recovery hint for an unbound Stripe order. Never used as evidence of payment.",
///         "schema": { "type": "string", "maxLength": 255 }
///       },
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
///         "name": "order",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ]
///   }
/// }
/// ```
pub(crate) async fn reconcile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((organization, order)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, AdminPermission::Write)
        .await?;
    if !auth.can_manage_platform() && !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    let saved = state
        .store
        .customer_topup(organization, order)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    // Terminal status is durable local evidence. Replaying recovery must not
    // require merchant credentials or reinterpret a later upstream response.
    // Billing authorization and the scoped order lookup above still gate
    // this read; neither branch creates or reverses a funding entry.
    if state
        .store
        .customer_topup_paid(organization, order)
        .await
        .map_err(ApiError::from_store)?
        == Some(true)
        || state
            .store
            .customer_topup_closed(organization, order)
            .await
            .map_err(ApiError::from_store)?
            == Some(true)
    {
        return topup_response(&state, organization, order).await;
    }
    match saved.aggregator.as_str() {
        "stripe" => {
            let hint = headers
                .get("stripe-checkout-session")
                .map(|v| {
                    v.to_str()
                        .map_err(|_| ApiError::invalid_request("Invalid checkout reference"))
                })
                .transpose()?;
            if hint.is_some() && !auth.can_manage_platform() {
                return Err(ApiError::not_found());
            }
            return reconcile_stripe(&state, &saved, hint).await;
        }
        "zhifux" => {}
        "epay" => {
            return Err(ApiError::unsupported_message(
                "EPay order query recovery is not supported; signed notifications remain available",
            ));
        }
        _ => {
            return Err(ApiError::unsupported_message(
                "Order query recovery is not supported for this payment integration",
            ));
        }
    }
    let runtime = state
        .payments
        .as_ref()
        .ok_or_else(|| ApiError::upstream_message("Payment integration is not configured"))?;
    runtime.settle(&state, organization, order).await?;
    topup_response(&state, organization, order).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn native_checkout_signed_notification_and_worker_settlement_qualify_current_configuration(
        pool: sqlx::PgPool,
    ) {
        use axum::{Router, extract::Query, routing::post};
        use md5::{Digest, Md5};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let creations = Arc::new(AtomicUsize::new(0));
        let queries = Arc::new(AtomicUsize::new(0));
        let create_count = creations.clone();
        let query_count = queries.clone();
        let merchant_app=Router::new().route("/startOrder",post(move |Query(input):Query<std::collections::HashMap<String,String>>| {let count=create_count.clone();async move {
            count.fetch_add(1,Ordering::SeqCst);
            Json(json!({"success":true,"code":200,"data":{"id":format!("native{}",input["orderNo"]),"payUrl":"https://checkout.example/payment"}}))
        }})).route("/queryOutOrder",post(move |Query(input):Query<std::collections::HashMap<String,String>>| {let count=query_count.clone();async move {
            count.fetch_add(1,Ordering::SeqCst);
            Json(json!({"success":true,"code":200,"data":{"orderId":format!("native{}",input["orderNo"]),"orderNo":input["orderNo"],"merchantNum":"merchant01","amount":"1.00","tradeMoney":"1.00","payType":"wxpaynative","orderState":"4"}}))
        }}));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server =
            tokio::spawn(async move { axum::serve(listener, merchant_app).await.unwrap() });
        let store = niu_storage::Store::from_pool(pool.clone());
        store.configure_platform_currency("CNY").await.unwrap();
        let company = store
            .create_prepaid_organization("Native integration acceptance", "CNY")
            .await
            .unwrap();
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "native-fixture-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.payments = Some(Arc::new(Runtime {
            callback_merchant: Merchant::new("merchant01".into(), "callback-test-secret".into())
                .unwrap(),
            merchant: "merchant01".into(),
            client: Client::fixture(
                &base,
                Merchant::new("merchant01".into(), "callback-test-secret".into()).unwrap(),
                &["https://checkout.example".into()],
            )
            .unwrap(),
            query_started: Mutex::new(None),
            notify_url: "https://niu.example/payments/zhifux/notify".into(),
            payment_methods: vec!["wxpaynative".into()],
        }));
        let app = crate::web::router(state.clone());
        let path = format!("/api/v1/organizations/{company}/billing/topups");
        let input = json!({"payment_gateway":"zhifux","currency":"CNY","amount_nanos":"1000000000","payment_method":"wxpaynative","idempotency_key":Uuid::new_v4()});
        let response = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header(
                        "authorization",
                        "Bearer native-fixture-installation-token-123456789",
                    )
                    .header("content-type", "application/json")
                    .body(Body::from(input.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let order: Uuid =
            sqlx::query_scalar("SELECT id FROM customer_topup_orders WHERE organization_id=$1")
                .bind(company)
                .fetch_one(&pool)
                .await
                .unwrap();
        let number = order.simple().to_string();
        let signature = format!(
            "{:x}",
            Md5::digest(format!("1merchant01{number}1.00callback-test-secret"))
        );
        let notification =
            format!("merchantNum=merchant01&orderNo={number}&amount=1.00&state=1&sign={signature}");
        let bad = app
            .clone()
            .oneshot(
                Request::post("/payments/zhifux/notify")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(
                        notification.replace("amount=1.00", "amount=2.00"),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        for _ in 0..2 {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/payments/zhifux/notify")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::from(notification.clone()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        assert_eq!(
            queries.load(Ordering::SeqCst),
            0,
            "callback acknowledgment never queries or funds"
        );
        assert!(!readiness::inspect(&state).await.unwrap().ready);
        assert_eq!(
            state
                .payments
                .as_ref()
                .unwrap()
                .recover_next(&state, None)
                .await
                .unwrap(),
            Some(order)
        );
        assert!(readiness::inspect(&state).await.unwrap().ready);
        assert_eq!(creations.load(Ordering::SeqCst), 1);
        assert_eq!(queries.load(Ordering::SeqCst), 1);
        let credits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_balance_entries WHERE kind='funding'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(credits, 1);
        let digest = readiness::zhifux_configuration_digest(state.payments.as_ref().unwrap());
        assert!(
            store
                .payment_callback_verified("zhifux", &digest)
                .await
                .unwrap()
        );
        server.abort();
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn pending_query_pins_identity_before_paid_recovery(pool: sqlx::PgPool) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let company = store
            .create_prepaid_organization("Pending recovery", "CNY")
            .await
            .unwrap();
        let order = store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_000_000_000,
                    aggregator: "zhifux",
                    merchant: "merchant01",
                    payment_method: "wxpaynative",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        assert!(
            apply_verified_order(
                &store,
                company,
                order.id,
                VerifiedOrder::Pending {
                    platform_reference: "originalPlatform".into(),
                }
            )
            .await
            .is_err()
        );
        // Reopening must retain the independently observed pending identity.
        let reopened = niu_storage::Store::from_pool(pool.clone());
        assert_eq!(
            reopened
                .customer_topup_platform_reference(company, order.id)
                .await
                .unwrap()
                .as_deref(),
            Some("originalPlatform")
        );
        for evidence in [
            VerifiedOrder::Paid(niu_payments::zhifux_transport::RecoveredPayment {
                platform_reference: "substitutedPlatform".into(),
                amount_nanos: order.amount_nanos,
            }),
            VerifiedOrder::Closed {
                platform_reference: "substitutedPlatform".into(),
            },
        ] {
            assert!(
                apply_verified_order(&reopened, company, order.id, evidence)
                    .await
                    .is_err()
            );
        }
        let settled: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_topup_settlements WHERE order_id=$1")
                .bind(order.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(settled, 0);
        assert!(
            !reopened
                .customer_topup_closed(company, order.id)
                .await
                .unwrap()
                .unwrap()
        );
        for _ in 0..2 {
            apply_verified_order(
                &reopened,
                company,
                order.id,
                VerifiedOrder::Paid(niu_payments::zhifux_transport::RecoveredPayment {
                    platform_reference: "originalPlatform".into(),
                    amount_nanos: order.amount_nanos,
                }),
            )
            .await
            .unwrap();
        }
        let settled: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_topup_settlements WHERE order_id=$1")
                .bind(order.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(settled, 1);
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn verified_callback_is_durable_idempotent_and_never_funds_unsigned_evidence(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let company = store
            .create_prepaid_organization("Callback receipt", "CNY")
            .await
            .unwrap();
        let source = store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_000_000_000,
                    aggregator: "zhifux",
                    merchant: "merchant01",
                    payment_method: "wxpaynative",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        let order = Uuid::parse_str("00112233445566778899aabbccddeeff").unwrap();
        sqlx::query("INSERT INTO customer_topup_orders(id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key) SELECT $1,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,$2 FROM customer_topup_orders WHERE id=$3").bind(order).bind(Uuid::new_v4()).bind(source.id).execute(&pool).await.unwrap();
        let merchant = Merchant::new("merchant01".into(), "callback-test-secret".into()).unwrap();
        // Independently calculated fixture signature, not the verifier's output.
        let input: Notification = serde_json::from_value(json!({"merchantNum":"merchant01","orderNo":"00112233445566778899aabbccddeeff","amount":"1.00","state":"1","sign":"fe3d4710e4dea917fa175eddbb8f8f57","actualPayAmount":"99999","platformOrderNo":"forgedPlatform","type":"forgedMethod"})).unwrap();
        sqlx::query("CREATE FUNCTION reject_test_notification() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$").execute(&pool).await.unwrap();
        sqlx::query("CREATE TRIGGER reject_test_notification BEFORE INSERT ON customer_topup_notifications FOR EACH ROW EXECUTE FUNCTION reject_test_notification()").execute(&pool).await.unwrap();
        assert!(
            accept_notification(&store, &merchant, "merchant01", &input)
                .await
                .is_err()
        );
        let empty: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_topup_notifications")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(empty, 0);
        sqlx::query("DROP TRIGGER reject_test_notification ON customer_topup_notifications")
            .execute(&pool)
            .await
            .unwrap();
        let (a, b) = tokio::join!(
            accept_notification(&store, &merchant, "merchant01", &input),
            accept_notification(&store, &merchant, "merchant01", &input)
        );
        a.unwrap();
        b.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_topup_notifications WHERE order_id=$1",
        )
        .bind(order)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            store.customer_balance_summary(company).await.unwrap()[0]["balance_nanos"],
            "0"
        );
        assert!(
            store
                .customer_topup_platform_reference(company, order)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store.customer_topup_paid(company, order).await.unwrap(),
            Some(false)
        );
        assert_eq!(
            niu_storage::Store::from_pool(pool.clone())
                .pending_customer_topup("zhifux", "merchant01", None)
                .await
                .unwrap()
                .unwrap()
                .id,
            order
        );
        for (field, value) in [
            ("state", "2"),
            ("amount", "2.00"),
            ("merchantNum", "foreignMerchant"),
            ("sign", "00000000000000000000000000000000"),
        ] {
            let mut body = json!({"merchantNum":"merchant01","orderNo":"00112233445566778899aabbccddeeff","amount":"1.00","state":"1","sign":"fe3d4710e4dea917fa175eddbb8f8f57"});
            body[field] = json!(value);
            let changed: Notification = serde_json::from_value(body).unwrap();
            assert!(
                accept_notification(&store, &merchant, "merchant01", &changed)
                    .await
                    .is_err()
            );
        }
        assert!(
            accept_notification(&store, &merchant, "foreignMerchant", &input)
                .await
                .is_err()
        );
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "callback-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        // Construct transport without sending any request; callback acceptance
        // must not depend on an upstream query or trust unsigned payment data.
        state.payments = Some(std::sync::Arc::new(Runtime {
            callback_merchant: merchant,
            merchant: "merchant01".into(),
            client: Client::new(
                "https://8.8.8.8",
                Merchant::new("merchant01".into(), "callback-test-secret".into()).unwrap(),
                &["https://checkout.example".into()],
            )
            .await
            .unwrap(),
            query_started: Mutex::new(None),
            notify_url: "https://niu.example/payments/zhifux/notify".into(),
            payment_methods: vec!["wxpaynative".into()],
        }));
        let app = crate::web::router(state);
        let usd_company = store
            .create_prepaid_organization("Unsupported checkout currency", "USD")
            .await
            .unwrap();
        for (organization, available, reason) in [
            (company, true, None),
            (usd_company, false, Some("currency_account_missing")),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(format!(
                        "/api/v1/organizations/{organization}/billing/payment-methods"
                    ))
                    .header(
                        "authorization",
                        "Bearer callback-test-installation-token-123456789",
                    )
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["data"]["available"], available);
            assert_eq!(body["data"]["unavailable_reason"], json!(reason));
            assert_eq!(
                body["data"]["payment_methods"],
                if available {
                    json!(["wxpaynative"])
                } else {
                    json!([])
                }
            );
            assert!(!String::from_utf8_lossy(&bytes).contains("merchant01"));
            assert!(!String::from_utf8_lossy(&bytes).contains("callback-test-secret"));
        }
        let valid_form = "merchantNum=merchant01&orderNo=00112233445566778899aabbccddeeff&amount=1.00&state=1&sign=fe3d4710e4dea917fa175eddbb8f8f57&actualPayAmount=99999";
        sqlx::query("CREATE TRIGGER reject_test_notification BEFORE INSERT ON customer_topup_notifications FOR EACH ROW EXECUTE FUNCTION reject_test_notification()").execute(&pool).await.unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post("/payments/zhifux/notify")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(valid_form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_ne!(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .as_ref(),
            b"success"
        );
        sqlx::query("DROP TRIGGER reject_test_notification ON customer_topup_notifications")
            .execute(&pool)
            .await
            .unwrap();

        // A database lock exercises the real handler deadline. No query to the
        // payment service or successful acknowledgment may escape this timeout.
        let mut locked = pool.begin().await.unwrap();
        sqlx::query("LOCK TABLE customer_topup_notifications IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *locked)
            .await
            .unwrap();
        let started = Instant::now();
        let response = app
            .clone()
            .oneshot(
                Request::post("/payments/zhifux/notify")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(valid_form))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_ne!(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .as_ref(),
            b"success"
        );
        locked.rollback().await.unwrap();
        for (method, content_type, body, expected) in [
            (
                "POST",
                "application/x-www-form-urlencoded",
                valid_form.to_owned(),
                StatusCode::OK,
            ),
            (
                "POST",
                "application/x-www-form-urlencoded",
                valid_form.replace("amount=1.00", "amount=2.00"),
                StatusCode::BAD_REQUEST,
            ),
            (
                "POST",
                "application/x-www-form-urlencoded",
                format!("{valid_form}&extra={}", "x".repeat(8192)),
                StatusCode::PAYLOAD_TOO_LARGE,
            ),
            (
                "POST",
                "application/json",
                "{}".into(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                "GET",
                "application/x-www-form-urlencoded",
                String::new(),
                StatusCode::METHOD_NOT_ALLOWED,
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri("/payments/zhifux/notify")
                        .header("content-type", content_type)
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), expected);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            if expected == StatusCode::OK {
                assert_eq!(body.as_ref(), b"success");
            } else {
                assert!(!String::from_utf8_lossy(&body).contains("callback-test-secret"));
            }
        }
        assert_eq!(
            store.customer_balance_summary(company).await.unwrap()[0]["balance_nanos"],
            "0"
        );
        assert!(
            sqlx::query("DELETE FROM customer_topup_notifications WHERE order_id=$1")
                .bind(order)
                .execute(&pool)
                .await
                .is_err()
        );
    }

    #[test]
    #[cfg(unix)]
    fn private_configuration_is_bounded_and_errors_never_echo_credentials() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory =
            std::env::temp_dir().join(format!("niu-payment-config-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("merchant.json");
        let valid = json!({"api_root":"https://merchant.example","merchant":"merchant01","secret":"configuration-test-secret","checkout_origins":["https://checkout.example"],"notify_url":"https://niu.example/payments/zhifux/notify","payment_methods":["wxpaynative"]});
        std::fs::write(&path, valid.to_string()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            read_configuration(&path)
                .unwrap_or_else(|_| panic!("valid fixture rejected"))
                .merchant,
            "merchant01"
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_configuration(&path).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = directory.join("linked.json");
        symlink(&path, &link).unwrap();
        assert!(read_configuration(&link).is_err());
        let mut unknown = valid.clone();
        unknown["unrecognized"] = json!("configuration-test-secret");
        for invalid in [
            unknown.to_string(),
            "configuration-test-secret malformed JSON".into(),
            "x".repeat(16 * 1024 + 1),
        ] {
            std::fs::write(&path, invalid).unwrap();
            let error = read_configuration(&path).err().unwrap();
            assert!(!error.contains("configuration-test-secret"));
            assert!(!error.contains(directory.to_str().unwrap()));
        }
        assert!(read_configuration(&directory).is_err());
        assert!(read_configuration(&directory.join("missing.json")).is_err());
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&directory).unwrap();
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn reconciliation_authorization_and_durable_customer_status(pool: sqlx::PgPool) {
        let state = AppState::new(
            toml::from_str("[models]").unwrap(),
            niu_storage::Store::from_pool(pool),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "payment-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        let company = state
            .store
            .create_prepaid_organization("Payment authorization", "CNY")
            .await
            .unwrap();
        let order = state
            .store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_000_000_000,
                    aggregator: "zhifux",
                    merchant: "merchant01",
                    payment_method: "wxpaynative",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        let owner = state
            .store
            .create_operator(
                niu_storage::OperatorScope {
                    organization_id: company,
                    project_id: None,
                },
                "Company owner",
                niu_storage::OperatorRole::Owner,
                3600,
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let app = crate::web::router(state.clone());
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/api/v1/organizations/{company}/billing/topups"))
                    .header("authorization", format!("Bearer {}", owner.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["data"].as_array().unwrap().len(), 1);
        assert_eq!(body["data"][0]["status"], "reconciliation_required");
        assert!(body["data"][0]["created_at"].as_str().is_some());
        assert!(body["next_cursor"].is_null());
        let response = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/api/v1/organizations/{}/billing/topups",
                    Uuid::new_v4()
                ))
                .header("authorization", format!("Bearer {}", owner.token))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let methods_path = format!("/api/v1/organizations/{company}/billing/payment-methods");
        let response = app
            .clone()
            .oneshot(
                Request::get(&methods_path)
                    .header("authorization", format!("Bearer {}", owner.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(
            body["data"],
            json!({"currency":"CNY","payment_gateway":null,"available":false,"payment_methods":[],"unavailable_reason":"integration_unavailable"})
        );
        for (organization, token, expected) in [
            (company, None, StatusCode::UNAUTHORIZED),
            (
                Uuid::new_v4(),
                Some(owner.token.as_str()),
                StatusCode::NOT_FOUND,
            ),
        ] {
            let mut request = Request::get(format!(
                "/api/v1/organizations/{organization}/billing/payment-methods"
            ));
            if let Some(token) = token {
                request = request.header("authorization", format!("Bearer {token}"));
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), expected);
        }
        let path = format!(
            "/api/v1/organizations/{company}/billing/topups/{}/reconcile",
            order.id
        );
        for (token, expected) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some(owner.token.as_str()), StatusCode::BAD_GATEWAY),
            (
                Some("payment-test-installation-token-123456789"),
                StatusCode::BAD_GATEWAY,
            ),
        ] {
            let mut request = Request::post(&path);
            if let Some(token) = token {
                request = request.header("authorization", format!("Bearer {token}"));
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), expected);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(!String::from_utf8_lossy(&body).contains("merchant01"));
        }
        assert_eq!(
            state.store.customer_balance_summary(company).await.unwrap()[0]["balance_nanos"],
            "0"
        );
        let status_path = format!(
            "/api/v1/organizations/{company}/billing/topups/{}",
            order.id
        );
        for (expected_status, checkout) in [
            ("reconciliation_required", None),
            ("pending", Some("https://checkout.example/pay?order=saved")),
            ("paid", None),
        ] {
            if expected_status == "pending" {
                state
                    .store
                    .bind_customer_topup_checkout(
                        company,
                        order.id,
                        "fixturePlatform",
                        checkout.unwrap(),
                    )
                    .await
                    .unwrap();
            }
            if expected_status == "paid" {
                state
                    .store
                    .settle_verified_customer_topup(
                        company,
                        order.id,
                        "fixturePlatform",
                        1_000_000_000,
                    )
                    .await
                    .unwrap();
            }
            let response = app
                .clone()
                .oneshot(
                    Request::get(&status_path)
                        .header("authorization", format!("Bearer {}", owner.token))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["data"]["status"], expected_status);
            assert_eq!(body["data"]["amount_nanos"], "1000000000");
            assert_eq!(body["data"]["checkout_url"], json!(checkout));
            for confidential in [
                "merchant01",
                "fixturePlatform",
                "account_id",
                "entry_id",
                "aggregator",
                "supplier",
            ] {
                assert!(!String::from_utf8_lossy(&bytes).contains(confidential));
            }
        }
        let closed = state
            .store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_000_000_000,
                    aggregator: "zhifux",
                    merchant: "merchant01",
                    payment_method: "wxpaynative",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        state
            .store
            .bind_customer_topup_checkout(
                company,
                closed.id,
                "closedPlatform",
                "https://checkout.example/pay?order=closed",
            )
            .await
            .unwrap();
        state
            .store
            .close_verified_customer_topup(company, closed.id, "closedPlatform")
            .await
            .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/api/v1/organizations/{company}/billing/topups/{}",
                    closed.id
                ))
                .header("authorization", format!("Bearer {}", owner.token))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["data"]["status"], "closed");
        assert!(body["data"]["checkout_url"].is_null());
        assert!(!String::from_utf8_lossy(&bytes).contains("closedPlatform"));
        let foreign = state
            .store
            .create_prepaid_organization("Foreign payment company", "CNY")
            .await
            .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/api/v1/organizations/{foreign}/billing/topups/{}",
                    order.id
                ))
                .header("authorization", format!("Bearer {}", owner.token))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = app.oneshot(Request::post(format!("/api/v1/organizations/{company}/billing/topups")).header("authorization",format!("Bearer {}", owner.token)).header("content-type","application/json").body(Body::from(json!({"amount_nanos":"1000000000","payment_method":"wxpaynative","idempotency_key":Uuid::new_v4()}).to_string())).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(
            state.store.customer_balance_summary(company).await.unwrap()[0]["balance_nanos"],
            "1000000000"
        );
        assert_eq!(
            state
                .store
                .customer_topup_platform_reference(company, order.id)
                .await
                .unwrap()
                .as_deref(),
            Some("fixturePlatform")
        );
    }
}

// Trusted server configuration; never Debug or Serialize.
pub(crate) struct StripeRuntime {
    merchant: String,
    endpoint_secret: String,
    live_mode: bool,
    checkout: Option<StripeCheckout>,
}
struct StripeCheckout {
    client: niu_payments::stripe_transport::Client,
    currency: String,
    success_url: String,
    cancel_url: String,
    methods: Vec<String>,
}
impl StripeRuntime {
    pub(crate) fn from_env(platform_currency: Option<&str>) -> Result<Option<Self>, &'static str> {
        if env::var_os("NIU_MOCK_PAYMENT_URL").is_some() {
            return mock_runtime::from_env(platform_currency).map(Some);
        }
        let Some(merchant) = env::var_os("NIU_STRIPE_MERCHANT") else {
            return Ok(None);
        };
        let merchant = merchant
            .into_string()
            .map_err(|_| "Invalid Stripe merchant configuration")?;
        let endpoint_secret =
            env::var("NIU_STRIPE_WEBHOOK_SECRET").map_err(|_| "Missing Stripe webhook secret")?;
        let live_mode = match env::var("NIU_STRIPE_MODE").as_deref() {
            Ok("live") => true,
            Ok("test") => false,
            _ => return Err("Stripe mode must be explicit"),
        };
        if merchant.is_empty()
            || merchant.len() > 64
            || !merchant.bytes().all(|b| b.is_ascii_alphanumeric())
            || !endpoint_secret.starts_with("whsec_")
            || endpoint_secret.len() <= 6
            || endpoint_secret.len() > 512
        {
            return Err("Invalid Stripe payment configuration");
        }
        let checkout = match env::var("NIU_STRIPE_API_KEY") {
            Ok(key) => {
                let currency =
                    env::var("NIU_STRIPE_CURRENCY").map_err(|_| "Missing Stripe currency")?;
                let success_url =
                    env::var("NIU_STRIPE_SUCCESS_URL").map_err(|_| "Missing Stripe return URL")?;
                let cancel_url =
                    env::var("NIU_STRIPE_CANCEL_URL").map_err(|_| "Missing Stripe return URL")?;
                let methods: Vec<String> = env::var("NIU_STRIPE_PAYMENT_METHODS")
                    .map_err(|_| "Missing Stripe payment methods")?
                    .split(',')
                    .map(str::to_owned)
                    .collect();
                if methods.is_empty() || methods.len() > 3 {
                    return Err("Invalid Stripe payment methods");
                }
                let mut unique = std::collections::BTreeSet::new();
                for method in &methods {
                    if !unique.insert(method) {
                        return Err("Duplicate Stripe payment method");
                    }
                    niu_payments::stripe::checkout_parameters(
                        "00112233445566778899aabbccddeeff",
                        &currency,
                        1_000_000_000,
                        method,
                        &success_url,
                        &cancel_url,
                    )
                    .map_err(|_| "Invalid Stripe checkout configuration")?;
                }
                Some(StripeCheckout {
                    client: niu_payments::stripe_transport::Client::new(key, live_mode)
                        .map_err(|_| "Invalid Stripe API configuration")?,
                    currency,
                    success_url,
                    cancel_url,
                    methods,
                })
            }
            Err(env::VarError::NotPresent) => None,
            Err(_) => return Err("Invalid Stripe API configuration"),
        };
        Ok(Some(Self {
            merchant,
            endpoint_secret,
            live_mode,
            checkout,
        }))
    }
}

/// Signed callback for an existing Stripe checkout; never a customer funding command.
/// ```openapi
/// {
///   "path": "/payments/stripe/notify",
///   "method": "post",
///   "operation": {
///     "operationId": "receiveStripePaymentNotification",
///     "summary": "Receive a signed Stripe checkout notification",
///     "description": "Server-to-server callback; no installation or workspace bearer token is required. Verifies the signature over the original request bytes before parsing JSON, then requires an existing merchant-bound order. An unbound creation claim also requires an independent merchant query with the original configuration before saving the session. Paid evidence must match the saved session, amount, currency and configured live mode. Settlement is idempotent. Creating a checkout or visiting its return URL does not credit a balance. Unsupported or unrelated events are rejected rather than silently acknowledged. Maximum request body: 262144 bytes.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "stripe-signature",
///         "in": "header",
///         "required": true,
///         "description": "Stripe timestamp and v1 signature of the unmodified request body.",
///         "schema": {
///           "type": "string"
///         }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "description": "Original signed Stripe event JSON; proxies must preserve its bytes.",
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": true
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Verified settlement accepted, including an already settled replay; empty response body."
///       },
///       "400": {
///         "description": "Missing or invalid signature, malformed notification, unknown or unbound order, or mismatched paid evidence."
///       },
///       "409": {
///         "description": "Stored order conflicts with settlement."
///       },
///       "413": {
///         "description": "Request body exceeds 262144 bytes."
///       },
///       "502": {
///         "description": "Stripe is not configured or the payment clock is unavailable."
///       },
///       "503": {
///         "description": "Durable storage is unavailable."
///       }
///     }
///   }
/// }
/// ```
pub(crate) async fn stripe_notify(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<axum::http::StatusCode, ApiError> {
    let runtime = state
        .stripe_payments
        .as_ref()
        .ok_or_else(|| ApiError::upstream_message("Stripe payments are not configured"))?;
    let signature = headers
        .get("stripe-signature")
        .and_then(|h| h.to_str().ok())
        .ok_or_else(|| ApiError::invalid_request("Invalid Stripe notification"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ApiError::upstream_message("Payment clock unavailable"))?
        .as_secs();
    niu_payments::stripe::verify_webhook(&body, signature, &runtime.endpoint_secret, now)
        .map_err(|_| ApiError::invalid_request("Invalid Stripe notification"))?;
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::invalid_request("Invalid Stripe notification"))?;
    // Handle signed Stripe refund events (`refund.created`, `refund.updated`,
    // `refund.failed`) strictly by:
    // 1. Checking ALREADY-VERIFIED refund proofs by `(gateway, merchant, event_id)` OR
    //    `(gateway, merchant, external_refund_id)` FIRST (without excluding terminal or
    //    unfrozen reversals), re-verifying against the bound real transaction and outcome:
    //    consistent replay -> 2xx OK; any semantic or transaction divergence -> isolated
    //    409 Conflict (NEVER falling through onto a sibling partial reversal!).
    // 2. Only when neither `event_id` nor `external_refund_id` has been recorded, resolving
    //    an unambiguous active non-terminal reversal via the independently persisted real
    //    original `payment_intent` binding (never trusting caller-writable metadata).
    if matches!(
        event.get("type").and_then(Value::as_str),
        Some("refund.created" | "refund.updated" | "refund.failed")
    ) {
        if mock_runtime::available() {
            return Err(ApiError::invalid_request(
                "Simulated payment runtime cannot verify external cash refunds",
            ));
        }
        let webhook_event_id = event
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| ApiError::invalid_request("Stripe refund missing event id"))?;
        let webhook_refund_id = event
            .pointer("/data/object/id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| ApiError::invalid_request("Stripe refund missing refund id"))?;
        let webhook_pi = event
            .pointer("/data/object/payment_intent")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ApiError::invalid_request("Stripe refund missing original payment_intent")
            })?;
        let webhook_currency = event
            .pointer("/data/object/currency")
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_uppercase())
            .ok_or_else(|| ApiError::invalid_request("Stripe refund missing currency"))?;
        let webhook_amount_nanos = event
            .pointer("/data/object/amount")
            .and_then(Value::as_i64)
            .and_then(|minor| minor.checked_mul(10_000_000))
            .filter(|&v| v > 0)
            .ok_or_else(|| ApiError::invalid_request("Stripe refund missing amount"))?;

        // Step 1: Check already-recorded proofs BEFORE filtering active reversals.
        let recorded = state
            .store
            .find_recorded_refund_proofs(
                "stripe",
                &runtime.merchant,
                webhook_event_id,
                webhook_refund_id,
            )
            .await
            .map_err(ApiError::from_store)?;
        if recorded.len() > 1 {
            return Err(
                ApiError::from_store(niu_storage::StoreError::Conflict).with_message(
                    "Conflicting Stripe refund event or refund identifier replay isolated",
                ),
            );
        }
        if let Some(proof) = recorded.into_iter().next() {
            let expected_currency = proof.currency.to_ascii_lowercase();
            let verified = niu_payments::stripe::verify_refund_event(
                &body,
                signature,
                &runtime.endpoint_secret,
                now,
                &niu_payments::stripe::ExpectedRefund {
                    payment_intent: &proof.original_transaction_ref,
                    charge_id: proof.provider_charge_id.as_deref(),
                    currency: &expected_currency,
                    amount_nanos: proof.amount_nanos,
                    live_mode: runtime.live_mode,
                },
            )
            .map_err(|_| {
                ApiError::from_store(niu_storage::StoreError::Conflict).with_message(
                    "Stripe refund replay does not match recorded original transaction binding",
                )
            })?;
            let same_event_consistent =
                verified.event_id != proof.event_id || verified.event_type == proof.event_type;
            let outcome_consistent = match verified.outcome {
                niu_payments::stripe::VerifiedRefundOutcome::Succeeded => {
                    proof.outcome == "succeeded"
                }
                niu_payments::stripe::VerifiedRefundOutcome::Failed { .. } => {
                    proof.outcome == "failed"
                }
                niu_payments::stripe::VerifiedRefundOutcome::Pending => false,
            };
            if verified.refund_id != proof.external_refund_id
                || verified.payment_intent != proof.original_transaction_ref
                || proof.livemode != runtime.live_mode
                || !same_event_consistent
                || !outcome_consistent
            {
                return Err(
                    ApiError::from_store(niu_storage::StoreError::Conflict).with_message(
                        "Conflicting semantics for already-verified Stripe refund isolated",
                    ),
                );
            }
            // Consistent replay (same event_id or another event_id for the same
            // external_refund_id with exact matching transaction and outcome): 2xx OK.
            return Ok(axum::http::StatusCode::OK);
        }

        // STEP 2: No prior proof exists for this event_id or external_refund_id.
        let optional_reversal_id = event
            .pointer("/data/object/metadata/reversal_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let Some(target) = state
            .store
            .purchase_reversal_verification_target_by_payment_intent(
                "stripe",
                &runtime.merchant,
                webhook_pi,
                &webhook_currency,
                webhook_amount_nanos,
                optional_reversal_id,
            )
            .await
            .map_err(ApiError::from_store)?
        else {
            // No verified original payment_intent binding matches this refund (or
            // legacy order lacks payment_intent binding): reject without falsely
            // confirming any pending reversal.
            return Err(ApiError::invalid_request(
                "Stripe refund does not match a verified original payment binding",
            ));
        };
        let expected_currency = target.payment_currency.to_ascii_lowercase();
        let verified = niu_payments::stripe::verify_refund_event(
            &body,
            signature,
            &runtime.endpoint_secret,
            now,
            &niu_payments::stripe::ExpectedRefund {
                payment_intent: &target.provider_payment_intent,
                charge_id: target.provider_charge_id.as_deref(),
                currency: &expected_currency,
                amount_nanos: target.refund_payment_nanos,
                live_mode: runtime.live_mode,
            },
        )
        .map_err(|_| ApiError::invalid_request("Invalid Stripe refund evidence"))?;
        let sig_hash: [u8; 32] = {
            use sha2::Digest;
            sha2::Sha256::digest(signature.as_bytes()).into()
        };
        let payload_hash: [u8; 32] = {
            use sha2::Digest;
            sha2::Sha256::digest(&body).into()
        };
        match verified.outcome {
            niu_payments::stripe::VerifiedRefundOutcome::Pending => {
                // Keep frozen until a definite succeeded or failed event arrives.
                return Ok(axum::http::StatusCode::OK);
            }
            niu_payments::stripe::VerifiedRefundOutcome::Succeeded => {
                state
                    .store
                    .record_verified_external_refund_proof(
                        target.organization_id,
                        target.order_id,
                        target.reversal_id,
                        niu_storage::VerifiedExternalRefundProofInput {
                            gateway: "stripe",
                            merchant: &runtime.merchant,
                            original_transaction_ref: &verified.payment_intent,
                            external_refund_id: &verified.refund_id,
                            event_id: &verified.event_id,
                            event_type: &verified.event_type,
                            currency: &webhook_currency,
                            amount_nanos: verified.amount_nanos,
                            succeeded: true,
                            failure_reason: None,
                            signature_sha256: &sig_hash,
                            payload_sha256: &payload_hash,
                            livemode: runtime.live_mode,
                            simulated: false,
                        },
                    )
                    .await
                    .map_err(ApiError::from_store)?;
            }
            niu_payments::stripe::VerifiedRefundOutcome::Failed { failure_reason } => {
                state
                    .store
                    .record_verified_external_refund_proof(
                        target.organization_id,
                        target.order_id,
                        target.reversal_id,
                        niu_storage::VerifiedExternalRefundProofInput {
                            gateway: "stripe",
                            merchant: &runtime.merchant,
                            original_transaction_ref: &verified.payment_intent,
                            external_refund_id: &verified.refund_id,
                            event_id: &verified.event_id,
                            event_type: &verified.event_type,
                            currency: &webhook_currency,
                            amount_nanos: verified.amount_nanos,
                            succeeded: false,
                            failure_reason: Some(&failure_reason),
                            signature_sha256: &sig_hash,
                            payload_sha256: &payload_hash,
                            livemode: runtime.live_mode,
                            simulated: false,
                        },
                    )
                    .await
                    .map_err(ApiError::from_store)?;
            }
        }
        return Ok(axum::http::StatusCode::OK);
    }
    let reference = event
        .pointer("/data/object/client_reference_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| ApiError::invalid_request("Invalid Stripe notification"))?;
    let order = state
        .store
        .customer_topup_for_callback("stripe", &runtime.merchant, reference)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| ApiError::invalid_request("Unknown Stripe order"))?;
    let bound = state
        .store
        .customer_topup_platform_reference(order.organization_id, order.id)
        .await
        .map_err(ApiError::from_store)?;
    let session = bound
        .as_deref()
        .or_else(|| event.pointer("/data/object/id").and_then(Value::as_str))
        .ok_or_else(|| ApiError::invalid_request("Missing Stripe checkout identity"))?
        .to_owned();
    let currency = order.currency.to_ascii_lowercase();
    let expected = niu_payments::stripe::ExpectedCheckout {
        session_id: &session,
        order_reference: &order.id.simple().to_string(),
        currency: &currency,
        amount_nanos: order.amount_nanos,
        live_mode: runtime.live_mode,
    };
    // Unpaid events trigger an independent merchant query, never a funding or
    // closure decision from browser-return data or notification status alone.
    if matches!(
        event.get("type").and_then(Value::as_str),
        Some("checkout.session.expired" | "checkout.session.async_payment_failed")
    ) {
        if event.get("object").and_then(Value::as_str) != Some("event")
            || event.get("account").is_some_and(|value| !value.is_null())
            || event.get("livemode").and_then(Value::as_bool) != Some(runtime.live_mode)
            || event.pointer("/data/object/id").and_then(Value::as_str) != Some(session.as_str())
        {
            return Err(ApiError::invalid_request(
                "Invalid Stripe notification identity",
            ));
        }
        // A stale unpaid event must not reinterpret an already settled order.
        if state
            .store
            .customer_topup_paid(order.organization_id, order.id)
            .await
            .map_err(ApiError::from_store)?
            != Some(true)
            && state
                .store
                .customer_topup_closed(order.organization_id, order.id)
                .await
                .map_err(ApiError::from_store)?
                != Some(true)
        {
            let _ = reconcile_stripe(&state, &order, Some(&session)).await?;
        }
        return Ok(axum::http::StatusCode::OK);
    }
    let paid = niu_payments::stripe::verify_paid_checkout(
        &body,
        signature,
        &runtime.endpoint_secret,
        now,
        &expected,
    )
    .map_err(|_| ApiError::invalid_request("Invalid Stripe payment evidence"))?;
    if bound.is_none() {
        let verified = query_stripe_checkout(&state, &order, &session, true).await?;
        match verified {
            niu_payments::stripe_transport::RetrievedCheckout::Paid {
                amount_nanos,
                payment_intent,
            } if amount_nanos == paid.amount_nanos()
                && payment_intent.as_deref() == paid.payment_intent() => {}
            _ => {
                return Err(ApiError::upstream_message(
                    "Merchant payment confirmation pending",
                ));
            }
        }
        state
            .store
            .bind_customer_topup_provider(order.organization_id, order.id, &session)
            .await
            .map_err(ApiError::from_store)?;
    }
    let event_id = event
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(paid.session_id());
    let event_type = event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("checkout.session.completed");
    let sig_hash: [u8; 32] = {
        use sha2::Digest;
        sha2::Sha256::digest(signature.as_bytes()).into()
    };
    let payload_hash: [u8; 32] = {
        use sha2::Digest;
        sha2::Sha256::digest(&body).into()
    };
    state
        .store
        .record_verified_topup_notification(order.organization_id, order.id)
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .record_payment_notification_proof(
            order.id,
            if mock_runtime::available() {
                "mock"
            } else {
                "stripe"
            },
            &runtime.merchant,
            event_id,
            event_type,
            &sig_hash,
            &payload_hash,
            runtime.live_mode,
            mock_runtime::available(),
        )
        .await
        .map_err(ApiError::from_store)?;
    if !mock_runtime::available()
        && let Some(pi) = paid.payment_intent()
    {
        state
            .store
            .record_payment_order_external_transaction(
                order.id,
                "stripe",
                &runtime.merchant,
                pi,
                None,
            )
            .await
            .map_err(ApiError::from_store)?;
    }
    state
        .store
        .settle_verified_customer_topup(
            order.organization_id,
            order.id,
            paid.session_id(),
            paid.amount_nanos(),
        )
        .await
        .map_err(ApiError::from_store)?;
    if !mock_runtime::available()
        && let Some(currency) = state
            .store
            .platform_currency()
            .await
            .map_err(ApiError::from_store)?
        && let Some(digest) = readiness::stripe_configuration_digest(runtime, &currency)
    {
        state
            .store
            .record_payment_signed_notification(order.id, "stripe", &digest)
            .await
            .map_err(ApiError::from_store)?;
        state
            .store
            .verify_payment_callback(order.id, "stripe", &digest)
            .await
            .map_err(ApiError::from_store)?;
    }
    Ok(axum::http::StatusCode::OK)
}

#[cfg(test)]
mod stripe_tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    use tower::ServiceExt;
    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_callback_settles_only_bound_paid_intent_and_replays_once(pool: sqlx::PgPool) {
        let store = niu_storage::Store::from_pool(pool.clone());
        store.configure_platform_currency("USD").await.unwrap();
        let company = store
            .create_prepaid_organization("Stripe callback fixture", "USD")
            .await
            .unwrap();
        let order = store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "USD",
                    amount_nanos: 2_000_000_000,
                    aggregator: "stripe",
                    merchant: "fixtureMerchant",
                    payment_method: "card",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "stripe-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
            merchant: "fixtureMerchant".into(),
            endpoint_secret: "whsec_fixture_only".into(),
            live_mode: false,
            checkout: Some(StripeCheckout {
                client: niu_payments::stripe_transport::Client::new(
                    "sk_test_fixture_only".into(),
                    false,
                )
                .unwrap(),
                currency: "usd".into(),
                success_url: "https://niu.example/settings/billing".into(),
                cancel_url: "https://niu.example/settings/billing".into(),
                methods: vec!["card".into()],
            }),
        }));
        let qualified_runtime = state.stripe_payments.clone();
        let digest =
            readiness::stripe_configuration_digest(qualified_runtime.as_ref().unwrap(), "USD")
                .unwrap();
        assert!(
            store
                .claim_customer_topup_creation(company, order.id)
                .await
                .unwrap()
        );
        store
            .bind_payment_checkout_verification(order.id, "stripe", &digest)
            .await
            .unwrap();
        store
            .bind_customer_topup_checkout(
                company,
                order.id,
                "cs_test_fixture",
                "https://checkout.stripe.com/c/pay/cs_test_fixture#saved",
            )
            .await
            .unwrap();
        let app = crate::web::router(state.clone());
        let replay = app.clone().oneshot(Request::post(format!("/api/v1/organizations/{company}/billing/topups"))
            .header("authorization", "Bearer stripe-test-installation-token-123456789").header("content-type", "application/json")
            .body(Body::from(json!({"amount_nanos":"2000000000","payment_method":"card","idempotency_key":order.idempotency_key}).to_string())).unwrap()).await.unwrap();
        assert_eq!(replay.status(), StatusCode::OK);
        let fixture = json!({"id":"evt_fixture", "object":"event", "type":"checkout.session.completed", "livemode":false, "data":{"object":{
            "id":"cs_test_fixture", "object":"checkout.session", "client_reference_id":order.id.simple().to_string(), "amount_total":200, "currency":"usd", "livemode":false,
            "mode":"payment", "status":"complete", "payment_status":"paid"
        }}});
        let request = |event: &Value, valid: bool| {
            let body = serde_json::to_vec(event).unwrap();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let mut mac = Hmac::<Sha256>::new_from_slice(b"whsec_fixture_only").unwrap();
            mac.update(format!("{now}.").as_bytes());
            mac.update(&body);
            let hex: String = mac
                .finalize()
                .into_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            Request::post("/payments/stripe/notify")
                .header(
                    "stripe-signature",
                    format!("t={now},v1={}", if valid { hex } else { "0".repeat(64) }),
                )
                .body(Body::from(body))
                .unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(&fixture, false))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let mut unpaid = fixture.clone();
        unpaid["data"]["object"]["payment_status"] = json!("unpaid");
        assert_eq!(
            app.clone()
                .oneshot(request(&unpaid, true))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        state.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
            merchant: "otherMerchant".into(),
            endpoint_secret: "whsec_fixture_only".into(),
            live_mode: false,
            checkout: None,
        }));
        assert_eq!(
            crate::web::router(state)
                .oneshot(request(&fixture, true))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            store.customer_topup_paid(company, order.id).await.unwrap(),
            Some(false)
        );
        sqlx::query("CREATE FUNCTION reject_stripe_settlement() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected failure'; END $$").execute(&pool).await.unwrap();
        sqlx::query("CREATE TRIGGER reject_stripe_settlement BEFORE INSERT ON customer_topup_settlements FOR EACH ROW EXECUTE FUNCTION reject_stripe_settlement()").execute(&pool).await.unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(&fixture, true))
                .await
                .unwrap()
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        let failed_count: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1 AND kind='funding'").bind(company).fetch_one(&pool).await.unwrap();
        assert_eq!(failed_count, 0);
        assert!(
            !store
                .payment_callback_verified("stripe", &digest)
                .await
                .unwrap()
        );
        assert_eq!(
            store.customer_topup_paid(company, order.id).await.unwrap(),
            Some(false)
        );
        sqlx::query("DROP TRIGGER reject_stripe_settlement ON customer_topup_settlements")
            .execute(&pool)
            .await
            .unwrap();
        drop(app);
        let reopened = niu_storage::Store::from_pool(pool.clone());
        let mut recovered = AppState::new(
            toml::from_str("[models]").unwrap(),
            reopened,
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "stripe-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        recovered.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
            merchant: "fixtureMerchant".into(),
            endpoint_secret: "whsec_fixture_only".into(),
            live_mode: false,
            checkout: None,
        }));
        let app = crate::web::router(recovered.clone());
        let (a, b) = tokio::join!(
            app.clone().oneshot(request(&fixture, true)),
            app.clone().oneshot(request(&fixture, true))
        );
        assert_eq!(a.unwrap().status(), StatusCode::OK);
        assert_eq!(b.unwrap().status(), StatusCode::OK);
        assert_eq!(
            store.customer_topup_paid(company, order.id).await.unwrap(),
            Some(true)
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1 AND kind='funding'").bind(company).fetch_one(&pool).await.unwrap();
        assert_eq!(count, 1);
        assert!(
            !store
                .payment_callback_verified("stripe", &digest)
                .await
                .unwrap(),
            "disabled checkout must settle without qualifying current configuration"
        );
        recovered.stripe_payments = qualified_runtime;
        let response = crate::web::router(recovered)
            .oneshot(request(&fixture, true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            store
                .payment_callback_verified("stripe", &digest)
                .await
                .unwrap()
        );
    }

    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_refund_webhook_replays_and_isolates_semantics_across_partial_reversals(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        store.configure_platform_currency("USD").await.unwrap();
        let company = store
            .create_prepaid_organization("Stripe Refund Replay Corp", "USD")
            .await
            .unwrap();
        store
            .publish_customer_unit_definition(
                niu_storage::CustomerUnitDefinitionInput {
                    name: "Niu Credits",
                    display_precision: 2,
                    expected_revision: 0,
                    idempotency_key: Uuid::new_v4(),
                },
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        store
            .publish_customer_unit_purchase_rule(
                niu_storage::CustomerUnitPurchaseRuleInput {
                    definition_revision: 1,
                    payment_currency: "USD",
                    conversion: niu_metered_cost::CreditConversion::new(2, 1).unwrap(),
                    expected_revision: 1,
                    idempotency_key: Uuid::new_v4(),
                },
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let preview = store
            .prepare_customer_unit_mode(
                "credits",
                2,
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let preview_id = Uuid::parse_str(preview["id"].as_str().unwrap()).unwrap();
        store
            .publish_customer_unit_mode(
                preview_id,
                2,
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();

        let merchant = "liveMerchant01";
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "stripe-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
            merchant: merchant.into(),
            endpoint_secret: "whsec_live_test_secret".into(),
            live_mode: true,
            checkout: None,
        }));
        let app = crate::web::router(state);

        let sign_webhook = |event: &Value| {
            let body = serde_json::to_vec(event).unwrap();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let mut mac = Hmac::<Sha256>::new_from_slice(b"whsec_live_test_secret").unwrap();
            mac.update(format!("{now}.").as_bytes());
            mac.update(&body);
            let hex: String = mac
                .finalize()
                .into_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            Request::post("/payments/stripe/notify")
                .header("stripe-signature", format!("t={now},v1={hex}"))
                .body(Body::from(body))
                .unwrap()
        };

        // Helper: create a $20 cash-backed live order with verified payment_intent.
        let create_live_order = |session_id: &'static str, pi: &'static str| {
            let store = store.clone();
            async move {
                let quote = store
                    .prepare_customer_unit_quote(
                        company,
                        niu_storage::CustomerUnitQuoteInput {
                            rule_revision: 2,
                            payment_nanos: 20_000_000_000,
                            idempotency_key: Uuid::new_v4(),
                        },
                        niu_storage::OperatorAuditActor::Installation,
                    )
                    .await
                    .unwrap();
                let quote_id = Uuid::parse_str(quote["id"].as_str().unwrap()).unwrap();
                let order = store
                    .create_authorized_customer_topup_with_quote(
                        company,
                        &niu_storage::TopupInput {
                            currency: "USD",
                            amount_nanos: 20_000_000_000,
                            aggregator: "stripe",
                            merchant,
                            payment_method: "card",
                            idempotency_key: Uuid::new_v4(),
                        },
                        None,
                        None,
                        Some(quote_id),
                    )
                    .await
                    .unwrap();
                store
                    .bind_customer_topup_provider(company, order.id, session_id)
                    .await
                    .unwrap();
                store
                    .settle_verified_customer_topup(company, order.id, session_id, 20_000_000_000)
                    .await
                    .unwrap();
                store
                    .record_payment_order_external_transaction(
                        order.id, "stripe", merchant, pi, None,
                    )
                    .await
                    .unwrap();
                order.id
            }
        };

        // Scenario 1: Two identical-amount ($10) partial reversals on ONE $20 order.
        let order_a = create_live_order("cs_live_r103_a", "pi_live_r103_a").await;
        let rev_a1 = store
            .reverse_customer_unit_purchase(
                company,
                order_a,
                20_000_000_000, // 20 credits = $10
                "Partial refund 1",
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap()
            .unwrap();
        let rev_a1_id = Uuid::parse_str(rev_a1["id"].as_str().unwrap()).unwrap();
        let rev_a2 = store
            .reverse_customer_unit_purchase(
                company,
                order_a,
                20_000_000_000, // 20 credits = $10
                "Partial refund 2",
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap()
            .unwrap();
        let rev_a2_id = Uuid::parse_str(rev_a2["id"].as_str().unwrap()).unwrap();

        // Confirm rev_a1 via refund.created (succeeded).
        let evt_a1_created = json!({
            "id": "evt_a1_created",
            "object": "event",
            "type": "refund.created",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_a1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "succeeded",
                    "payment_intent": "pi_live_r103_a",
                    "metadata": { "reversal_id": rev_a1_id.to_string() }
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_a1_created))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Replay exact same event_id (even without metadata!) -> 200 OK; rev_a2 stays awaiting!
        let evt_a1_replay_no_meta = json!({
            "id": "evt_a1_created",
            "object": "event",
            "type": "refund.created",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_a1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "succeeded",
                    "payment_intent": "pi_live_r103_a"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_a1_replay_no_meta))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Different event_id for SAME external_refund_id (refund.updated succeeded) -> 200 OK;
        // NO unique-key collision and rev_a2 MUST NOT be confirmed!
        let evt_a1_updated_same_refund = json!({
            "id": "evt_a1_updated_2",
            "object": "event",
            "type": "refund.updated",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_a1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "succeeded",
                    "payment_intent": "pi_live_r103_a"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_a1_updated_same_refund))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Conflicting semantic event (failed) for SAME re_a1_001 -> isolated 409; rev_a2 untouched!
        let evt_a1_conflict_fail = json!({
            "id": "evt_a1_conflict_fail",
            "object": "event",
            "type": "refund.failed",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_a1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "failed",
                    "failure_reason": "lost_or_stolen_card",
                    "payment_intent": "pi_live_r103_a"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_a1_conflict_fail))
                .await
                .unwrap()
                .status(),
            StatusCode::CONFLICT
        );

        // Verify rev_a2 is STILL awaiting_external_refund!
        let status_a2: String = sqlx::query_scalar(
            "SELECT status FROM customer_unit_purchase_refund_events WHERE reversal_id = $1 ORDER BY sequence DESC LIMIT 1",
        )
        .bind(rev_a2_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status_a2, "awaiting_external_refund");

        // Scenario 2: Failed & explicitly unfrozen reversal rev_b1 + sibling same-amount rev_b2.
        let order_b = create_live_order("cs_live_r103_b", "pi_live_r103_b").await;
        let rev_b1 = store
            .reverse_customer_unit_purchase(
                company,
                order_b,
                20_000_000_000,
                "Partial B1",
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap()
            .unwrap();
        let rev_b1_id = Uuid::parse_str(rev_b1["id"].as_str().unwrap()).unwrap();
        let rev_b2 = store
            .reverse_customer_unit_purchase(
                company,
                order_b,
                20_000_000_000,
                "Partial B2",
                Uuid::new_v4(),
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap()
            .unwrap();
        let rev_b2_id = Uuid::parse_str(rev_b2["id"].as_str().unwrap()).unwrap();

        let evt_b1_failed = json!({
            "id": "evt_b1_failed",
            "object": "event",
            "type": "refund.failed",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_b1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "failed",
                    "failure_reason": "expired_or_canceled_card",
                    "payment_intent": "pi_live_r103_b",
                    "metadata": { "reversal_id": rev_b1_id.to_string() }
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_b1_failed))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Unfreeze rev_b1 (now terminal external_refund_failed_unfrozen).
        store
            .unfreeze_failed_customer_unit_purchase_refund(
                company,
                order_b,
                rev_b1_id,
                niu_storage::UnfreezeFailedPurchaseRefundInput {
                    reason: "Card closed; unfreeze B1",
                    expected_revision: 2,
                    idempotency_key: Uuid::new_v4(),
                },
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap()
            .unwrap();

        // Replaying evt_b1_failed (or another failed event for re_b1_001) after unfreeze ->
        // 200 OK idempotently, NEVER touching sibling rev_b2!
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_b1_failed))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let evt_b1_failed_upd = json!({
            "id": "evt_b1_failed_upd",
            "object": "event",
            "type": "refund.updated",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_b1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "failed",
                    "failure_reason": "expired_or_canceled_card",
                    "payment_intent": "pi_live_r103_b"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_b1_failed_upd))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );

        // Late conflicting succeeded event for re_b1_001 -> isolated 409, NEVER routes to rev_b2!
        let evt_b1_late_succeeded = json!({
            "id": "evt_b1_late_ok",
            "object": "event",
            "type": "refund.updated",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_b1_001",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "succeeded",
                    "payment_intent": "pi_live_r103_b"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_b1_late_succeeded))
                .await
                .unwrap()
                .status(),
            StatusCode::CONFLICT
        );

        let status_b2_before: String = sqlx::query_scalar(
            "SELECT status FROM customer_unit_purchase_refund_events WHERE reversal_id = $1 ORDER BY sequence DESC LIMIT 1",
        )
        .bind(rev_b2_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status_b2_before, "awaiting_external_refund");

        // Distinct brand-new refund re_b2_002 confirms rev_b2 cleanly!
        let evt_b2_new_refund = json!({
            "id": "evt_b2_created_ok",
            "object": "event",
            "type": "refund.created",
            "livemode": true,
            "data": {
                "object": {
                    "id": "re_b2_002",
                    "object": "refund",
                    "amount": 1000,
                    "currency": "usd",
                    "status": "succeeded",
                    "payment_intent": "pi_live_r103_b"
                }
            }
        });
        assert_eq!(
            app.clone()
                .oneshot(sign_webhook(&evt_b2_new_refund))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let status_b2_after: String = sqlx::query_scalar(
            "SELECT status FROM customer_unit_purchase_refund_events WHERE reversal_id = $1 ORDER BY sequence DESC LIMIT 1",
        )
        .bind(rev_b2_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(status_b2_after, "confirmed_external_refund");
    }
}

async fn create_stripe_topup(
    state: &AppState,
    organization: Uuid,
    runtime: &StripeRuntime,
    checkout: &StripeCheckout,
    input: CreateTopup,
    member: Option<niu_storage::OperatorPrincipal>,
) -> Result<Json<Value>, ApiError> {
    if input.amount_nanos.is_empty() || !input.amount_nanos.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::invalid_request(
            "Provide an exact positive top-up amount",
        ));
    }
    let amount = input
        .amount_nanos
        .parse::<i64>()
        .map_err(|_| ApiError::invalid_request("Invalid top-up amount"))?;
    niu_payments::stripe::checkout_parameters(
        "00112233445566778899aabbccddeeff",
        &checkout.currency,
        amount,
        &input.payment_method,
        &checkout.success_url,
        &checkout.cancel_url,
    )
    .map_err(|_| ApiError::invalid_request("Top-ups require positive whole minor units"))?;
    let order = state
        .store
        .create_authorized_customer_topup_with_quote(
            organization,
            &niu_storage::TopupInput {
                currency: &checkout.currency.to_ascii_uppercase(),
                amount_nanos: amount,
                aggregator: "stripe",
                merchant: &runtime.merchant,
                payment_method: &input.payment_method,
                idempotency_key: input.idempotency_key,
            },
            None,
            member,
            input.quote_id,
        )
        .await
        .map_err(ApiError::from_store)?;
    if state
        .store
        .customer_topup_closed(organization, order.id)
        .await
        .map_err(ApiError::from_store)?
        == Some(true)
        || state
            .store
            .customer_topup_paid(organization, order.id)
            .await
            .map_err(ApiError::from_store)?
            == Some(true)
    {
        return topup_response(state, organization, order.id).await;
    }
    if state
        .store
        .customer_topup_checkout(organization, order.id)
        .await
        .map_err(ApiError::from_store)?
        .is_none()
        && state
            .store
            .claim_customer_topup_creation(organization, order.id)
            .await
            .map_err(ApiError::from_store)?
    {
        if !mock_runtime::available()
            && let Some(currency) = state
                .store
                .platform_currency()
                .await
                .map_err(ApiError::from_store)?
            && let Some(digest) = readiness::stripe_configuration_digest(runtime, &currency)
        {
            state
                .store
                .bind_payment_checkout_verification(order.id, "stripe", &digest)
                .await
                .map_err(ApiError::from_store)?;
        }
        let created = checkout.client.create_checkout(&order.id.simple().to_string(), &checkout.currency, amount, &input.payment_method, &checkout.success_url, &checkout.cancel_url).await
            .map_err(|_| ApiError::upstream_message("Checkout creation is uncertain; recover the saved top-up instead of creating another order"))?;
        state
            .store
            .bind_customer_topup_checkout(
                organization,
                order.id,
                &created.session_id,
                &created.checkout_url,
            )
            .await
            .map_err(ApiError::from_store)?;
    }
    topup_response(state, organization, order.id).await
}

async fn query_stripe_checkout(
    state: &AppState,
    order: &niu_storage::TopupOrder,
    session: &str,
    unbound: bool,
) -> Result<niu_payments::stripe_transport::RetrievedCheckout, ApiError> {
    let runtime = state
        .stripe_payments
        .as_ref()
        .ok_or_else(|| ApiError::upstream_message("Stripe payments are not configured"))?;
    let checkout = runtime
        .checkout
        .as_ref()
        .ok_or_else(|| ApiError::upstream_message("Stripe recovery API is not configured"))?;
    if order.merchant != runtime.merchant {
        return Err(ApiError::invalid_request(
            "Saved payment requires its original merchant configuration",
        ));
    }
    if unbound {
        let digest =
            readiness::stripe_configuration_digest(runtime, &order.currency).ok_or_else(|| {
                ApiError::upstream_message("Original merchant configuration required")
            })?;
        if !state
            .store
            .stripe_creation_matches(order.organization_id, order.id, &digest)
            .await
            .map_err(ApiError::from_store)?
        {
            return Err(ApiError::invalid_request(
                "Unverified checkout creation or merchant configuration changed",
            ));
        }
    }
    if !state
        .store
        .claim_payment_query("stripe", &runtime.merchant)
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::upstream_message(
            "Payment reconciliation is busy; retry later",
        ));
    }
    let reference = order.id.simple().to_string();
    let currency = order.currency.to_ascii_lowercase();
    let expected = niu_payments::stripe::ExpectedCheckout {
        session_id: session,
        order_reference: &reference,
        currency: &currency,
        amount_nanos: order.amount_nanos,
        live_mode: runtime.live_mode,
    };
    checkout
        .client
        .retrieve_checkout(&expected)
        .await
        .map_err(|_| ApiError::upstream_message("Stripe payment could not be verified"))
}

async fn reconcile_stripe(
    state: &AppState,
    order: &niu_storage::TopupOrder,
    hint: Option<&str>,
) -> Result<Json<Value>, ApiError> {
    let bound = state
        .store
        .customer_topup_platform_reference(order.organization_id, order.id)
        .await
        .map_err(ApiError::from_store)?;
    if let (Some(id), Some(supplied)) = (bound.as_deref(), hint)
        && id != supplied
    {
        return Err(ApiError::invalid_request(
            "Checkout reference conflicts with saved order",
        ));
    }
    let session = bound.as_deref().or(hint).ok_or_else(|| {
        ApiError::invalid_request("Unbound Stripe checkout requires merchant reconciliation")
    })?;
    let verified = query_stripe_checkout(state, order, session, bound.is_none()).await?;
    if bound.is_none() {
        state
            .store
            .bind_customer_topup_provider(order.organization_id, order.id, session)
            .await
            .map_err(ApiError::from_store)?;
    }
    match verified {
        niu_payments::stripe_transport::RetrievedCheckout::Paid {
            amount_nanos,
            payment_intent,
        } => {
            if !mock_runtime::available()
                && let Some(ref pi) = payment_intent
            {
                state
                    .store
                    .record_payment_order_external_transaction(
                        order.id,
                        "stripe",
                        &order.merchant,
                        pi,
                        None,
                    )
                    .await
                    .map_err(ApiError::from_store)?;
            }
            state
                .store
                .settle_verified_customer_topup(
                    order.organization_id,
                    order.id,
                    session,
                    amount_nanos,
                )
                .await
                .map_err(ApiError::from_store)?;
        }
        niu_payments::stripe_transport::RetrievedCheckout::Expired => {
            state
                .store
                .close_verified_customer_topup(order.organization_id, order.id, session)
                .await
                .map_err(ApiError::from_store)?;
        }
        niu_payments::stripe_transport::RetrievedCheckout::Pending { checkout_url } => {
            if let Some(url) = checkout_url {
                state
                    .store
                    .bind_customer_topup_checkout(order.organization_id, order.id, session, &url)
                    .await
                    .map_err(ApiError::from_store)?;
            }
        }
    }
    topup_response(state, order.organization_id, order.id).await
}

#[cfg(test)]
mod stripe_recovery_tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode},
        routing::get,
    };
    use tower::ServiceExt;
    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_checkout_creation_replay_and_lifecycle_are_durable(pool: sqlx::PgPool) {
        exercise_stripe_checkout_lifecycle(pool, false).await;
    }
    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_checkout_captures_current_configuration_before_creation(pool: sqlx::PgPool) {
        exercise_stripe_checkout_lifecycle(pool, true).await;
    }
    async fn exercise_stripe_checkout_lifecycle(pool: sqlx::PgPool, configured_currency: bool) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let company = store
            .create_prepaid_organization("Stripe recovery fixture", "USD")
            .await
            .unwrap();
        sqlx::query("INSERT INTO customer_balance_accounts(id,organization_id,currency) VALUES($1,$2,'CNY')").bind(Uuid::new_v4()).bind(company).execute(&pool).await.unwrap();
        if configured_currency {
            store.configure_platform_currency("USD").await.unwrap();
        }
        let mut rows = Vec::new();
        let mut responses = std::collections::HashMap::new();
        for (index, status) in ["paid", "pending", "expired"].into_iter().enumerate() {
            let merchant = format!("fixtureMerchant{index}");
            let order = store
                .create_customer_topup(
                    company,
                    &niu_storage::TopupInput {
                        currency: "USD",
                        amount_nanos: 2_000_000_000,
                        aggregator: "stripe",
                        merchant: &merchant,
                        payment_method: "alipay",
                        idempotency_key: Uuid::new_v4(),
                    },
                )
                .await
                .unwrap();
            let session = format!("cs_test_fixture{index}");
            responses.insert(session.clone(), json!({"id":session,"object":"checkout.session","client_reference_id":order.id.simple().to_string(),"amount_total":200,"currency":"usd","livemode":false,"mode":"payment","status":match status {"paid"=>"complete","expired"=>"expired",_=>"open"},"payment_status":if status=="paid" {"paid"} else {"unpaid"},"url":if status=="pending" {Some(format!("https://checkout.stripe.com/c/pay/{session}#saved"))} else {None}}));
            rows.push((order, merchant, status));
        }
        #[derive(Clone)]
        struct Fixture {
            responses: std::sync::Arc<std::collections::HashMap<String, Value>>,
            creations: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        }
        let creations = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fixture = Router::new()
            .route(
                "/v1/checkout/sessions/{session}",
                get(
                    |State(fixture): State<Fixture>,
                     Path(session): Path<String>,
                     headers: HeaderMap| async move {
                        assert!(headers.get("authorization").is_some());
                        Json(fixture.responses.get(&session).unwrap().clone())
                    },
                ),
            )
            .route(
                "/v1/checkout/sessions",
                axum::routing::post(
                    |State(fixture): State<Fixture>, headers: HeaderMap, body: String| async move {
                        assert!(headers.get("authorization").is_some());
                        let fields: std::collections::HashMap<_, _> =
                            url::form_urlencoded::parse(body.as_bytes())
                                .into_owned()
                                .collect();
                        let reference = fields.get("client_reference_id").unwrap();
                        assert_eq!(headers["idempotency-key"], format!("niu-topup-{reference}"));
                        assert_eq!(fields["line_items[0][price_data][unit_amount]"], "200");
                        fixture
                            .creations
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let mut response = fixture
                            .responses
                            .values()
                            .find(|value| value["client_reference_id"] == *reference)
                            .unwrap()
                            .clone();
                        response["status"] = json!("open");
                        response["payment_status"] = json!("unpaid");
                        response["url"] = json!(format!(
                            "https://checkout.stripe.com/c/pay/{}#saved",
                            response["id"].as_str().unwrap()
                        ));
                        Json(response)
                    },
                ),
            )
            .with_state(Fixture {
                responses: std::sync::Arc::new(responses),
                creations: creations.clone(),
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, fixture).await.unwrap();
        });
        for (order, merchant, status) in rows {
            let mut state = AppState::new(
                toml::from_str("[models]").unwrap(),
                store.clone(),
                crate::state::TokenSet::parse(
                    "NIU_ADMIN_TOKENS",
                    "stripe-recovery-installation-token-123456789".into(),
                )
                .unwrap(),
                std::collections::HashMap::new(),
            );
            state.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
                merchant,
                endpoint_secret: "whsec_fixture_only".into(),
                live_mode: false,
                checkout: Some(StripeCheckout {
                    client: niu_payments::stripe_transport::Client::fixture(
                        "sk_test_fixture_only".into(),
                        false,
                        &format!("http://{address}"),
                    )
                    .unwrap(),
                    currency: "usd".into(),
                    success_url: "https://niu.example".into(),
                    cancel_url: "https://niu.example".into(),
                    methods: vec!["alipay".into()],
                }),
            }));
            state.epay_payments = Some(std::sync::Arc::new(EPayRuntime {
                merchant: "1234".into(),
                verifier: niu_payments::epay::Merchant::new(
                    "1234".into(),
                    "fixture-key-0123456789".into(),
                )
                .unwrap(),
                checkout: Some(EPayCheckout {
                    endpoint: "https://checkout.example".into(),
                    notify: "https://niu.example/payments/epay/notify".into(),
                    return_url: "https://niu.example/settings/billing".into(),
                    methods: vec!["alipay".into()],
                }),
            }));
            let digest = readiness::stripe_configuration_digest(
                state.stripe_payments.as_ref().unwrap(),
                "USD",
            )
            .unwrap();
            let app = crate::web::router(state);
            for (gateway, currency) in [("epay", "CNY"), ("stripe", "USD")]
                .into_iter()
                .filter(|(gateway, _)| !configured_currency || *gateway == "stripe")
            {
                let response = app.clone().oneshot(Request::get(format!("/api/v1/organizations/{company}/billing/payment-methods?payment_gateway={gateway}&currency={currency}"))
                    .header("authorization", "Bearer stripe-recovery-installation-token-123456789").body(Body::empty()).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let value: Value = serde_json::from_slice(
                    &axum::body::to_bytes(response.into_body(), 4096)
                        .await
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(value["data"]["currency"], currency);
                assert_eq!(value["data"]["payment_gateway"], gateway);
                assert_eq!(value["data"]["available"], true);
                assert_eq!(value["data"]["payment_methods"], json!(["alipay"]));
            }
            let epay_key = Uuid::new_v4();
            for _ in 0..if configured_currency { 0 } else { 2 } {
                let response = app.clone().oneshot(Request::post(format!("/api/v1/organizations/{company}/billing/topups"))
                    .header("authorization", "Bearer stripe-recovery-installation-token-123456789").header("content-type", "application/json")
                    .body(Body::from(json!({"payment_gateway":"epay","currency":"CNY","amount_nanos":"1230000000","payment_method":"alipay","idempotency_key":epay_key}).to_string())).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
            }
            for _ in 0..2 {
                let response = app.clone().oneshot(Request::post(format!("/api/v1/organizations/{company}/billing/topups"))
                    .header("authorization","Bearer stripe-recovery-installation-token-123456789")
                    .header("content-type","application/json")
                    .body(Body::from(json!({"amount_nanos":"2000000000","payment_gateway":"stripe","currency":"USD","payment_method":"alipay","idempotency_key":order.idempotency_key}).to_string())).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
            }
            let captured: Option<Vec<u8>> = sqlx::query_scalar("SELECT configuration_digest FROM payment_checkout_verification WHERE order_id=$1 AND gateway='stripe'").bind(order.id).fetch_optional(&pool).await.unwrap();
            assert_eq!(captured, configured_currency.then(|| digest.to_vec()));
            assert!(
                !store
                    .payment_callback_verified("stripe", &digest)
                    .await
                    .unwrap()
            );
            assert!(
                store
                    .customer_topup_checkout(company, order.id)
                    .await
                    .unwrap()
                    .is_some()
            );
            assert_eq!(
                store.customer_topup_paid(company, order.id).await.unwrap(),
                Some(false)
            );
            let response = app
                .oneshot(
                    Request::post(format!(
                        "/api/v1/organizations/{company}/billing/topups/{}/reconcile",
                        order.id
                    ))
                    .header(
                        "authorization",
                        "Bearer stripe-recovery-installation-token-123456789",
                    )
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                store.customer_topup_paid(company, order.id).await.unwrap(),
                Some(status == "paid")
            );
            assert_eq!(
                store
                    .customer_topup_closed(company, order.id)
                    .await
                    .unwrap(),
                Some(status == "expired")
            );
            assert!(
                !store
                    .payment_callback_verified("stripe", &digest)
                    .await
                    .unwrap(),
                "server reconciliation alone does not prove callback delivery"
            );
            if status == "pending" {
                assert!(
                    store
                        .customer_topup_checkout(company, order.id)
                        .await
                        .unwrap()
                        .unwrap()
                        .contains("#saved")
                );
            }
        }
        let funding:i64=sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1 AND kind='funding'").bind(company).fetch_one(&pool).await.unwrap();
        assert_eq!(funding, 1);
        assert_eq!(creations.load(std::sync::atomic::Ordering::SeqCst), 3);
        let epay_orders: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_topup_orders WHERE organization_id=$1 AND aggregator='epay' AND currency='CNY'").bind(company).fetch_one(&pool).await.unwrap();
        assert_eq!(epay_orders, if configured_currency { 0 } else { 3 });
        let cny_credits: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1 AND currency='CNY' AND kind='funding'").bind(company).fetch_one(&pool).await.unwrap();
        assert_eq!(cny_credits, 0);
        server.abort();
    }
}

// Optional checkout plus signed callbacks for classic EPay.
pub(crate) struct EPayRuntime {
    merchant: String,
    verifier: niu_payments::epay::Merchant,
    checkout: Option<EPayCheckout>,
}
struct EPayCheckout {
    endpoint: String,
    notify: String,
    return_url: String,
    methods: Vec<String>,
}
impl EPayRuntime {
    pub(crate) fn from_env() -> Result<Option<Self>, &'static str> {
        Self::from_configuration(|name| match env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => Err("Invalid EPay merchant configuration"),
        })
    }
    pub(crate) fn from_configuration(
        read: impl Fn(&str) -> Result<Option<String>, &'static str>,
    ) -> Result<Option<Self>, &'static str> {
        let pid = read("NIU_EPAY_PID")?;
        let key = read("NIU_EPAY_KEY")?;
        match (pid, key) {
            (None, None) => {
                for name in [
                    "NIU_EPAY_ENDPOINT",
                    "NIU_EPAY_NOTIFY_URL",
                    "NIU_EPAY_RETURN_URL",
                    "NIU_EPAY_METHODS",
                ] {
                    if read(name)?.is_some() {
                        return Err("EPay checkout requires merchant ID and key");
                    }
                }
                Ok(None)
            }
            (Some(pid), Some(key)) => {
                let verifier = niu_payments::epay::Merchant::new(pid.clone(), key)
                    .map_err(|_| "Invalid EPay merchant configuration")?;
                let checkout = match (
                    read("NIU_EPAY_ENDPOINT")?,
                    read("NIU_EPAY_NOTIFY_URL")?,
                    read("NIU_EPAY_RETURN_URL")?,
                    read("NIU_EPAY_METHODS")?,
                ) {
                    (None, None, None, None) => None,
                    (Some(endpoint), Some(notify), Some(return_url), Some(methods)) => {
                        let methods: Vec<String> = methods
                            .split(',')
                            .map(str::trim)
                            .map(str::to_owned)
                            .collect();
                        if methods.is_empty()
                            || methods
                                .iter()
                                .any(|m| !matches!(m.as_str(), "alipay" | "wxpay"))
                        {
                            return Err("Invalid EPay payment methods");
                        }
                        // Probe the full persisted URL bound, including the
                        // actual UUID width and largest representable CNY amount.
                        // Otherwise a configuration can pass but strand an order
                        // when its later checkout cannot fit durable storage.
                        for method in &methods {
                            verifier
                                .checkout(
                                    &endpoint,
                                    &notify,
                                    &return_url,
                                    &niu_payments::epay::ExpectedOrder {
                                        number: "00000000000000000000000000000000",
                                        payment_method: method,
                                        amount_nanos: i64::MAX / 10_000_000 * 10_000_000,
                                    },
                                )
                                .map_err(|_| "Invalid EPay checkout configuration")?;
                        }
                        Some(EPayCheckout {
                            endpoint,
                            notify,
                            return_url,
                            methods,
                        })
                    }
                    _ => {
                        return Err(
                            "EPay checkout requires endpoint, notification, return URL and methods",
                        );
                    }
                };
                Ok(Some(Self {
                    merchant: pid,
                    verifier,
                    checkout,
                }))
            }
            _ => Err("EPay requires both merchant ID and key"),
        }
    }
}
/// ```openapi
/// {
///   "path": "/payments/epay/notify",
///   "method": "post",
///   "operation": {
///     "operationId": "receiveEPayFormNotification",
///     "summary": "Receive a signed classic EPay form notification",
///     "security": [],
///     "description": "Same verified funding contract as GET. Form bodies are limited to 8192 bytes. Rejects duplicate and unknown fields before verification. Post-body processing has a two-second deadline. Acknowledgment follows durable funding; replay never creates a second credit.",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/x-www-form-urlencoded": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "pid",
///               "out_trade_no",
///               "trade_no",
///               "type",
///               "money",
///               "trade_status",
///               "sign",
///               "sign_type"
///             ],
///             "properties": {
///               "pid": {
///                 "type": "string",
///                 "pattern": "^[0-9]{1,32}$"
///               },
///               "out_trade_no": {
///                 "type": "string",
///                 "pattern": "^[0-9a-f]{32}$"
///               },
///               "trade_no": {
///                 "type": "string",
///                 "pattern": "^[A-Za-z0-9_-]{1,128}$"
///               },
///               "type": {
///                 "type": "string"
///               },
///               "money": {
///                 "type": "string",
///                 "description": "Exact decimal CNY matching the saved intent."
///               },
///               "trade_status": {
///                 "type": "string",
///                 "const": "TRADE_SUCCESS"
///               },
///               "sign": {
///                 "type": "string",
///                 "pattern": "^[0-9a-f]{32}$"
///               },
///               "sign_type": {
///                 "type": "string",
///                 "const": "MD5"
///               },
///               "name": {
///                 "type": "string",
///                 "maxLength": 1024
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Verified payment committed or replayed; exactly one saved-order credit",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string",
///               "const": "success"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid form content type, notification or signed saved-order evidence"
///       },
///       "409": {
///         "description": "Payment identity conflicts with an existing binding or another order"
///       },
///       "413": {
///         "description": "Form exceeds 8192 bytes"
///       },
///       "502": {
///         "description": "Integration unavailable or processing deadline exceeded; retry delivery"
///       },
///       "503": {
///         "description": "Durable storage unavailable; retry notification"
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(crate) async fn epay_notify_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<([(&'static str, &'static str); 1], &'static str), ApiError> {
    if headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_none_or(|value| value.split(';').next() != Some("application/x-www-form-urlencoded"))
    {
        return Err(ApiError::invalid_request("Invalid EPay notification"));
    }
    epay_notify(&state, &body).await
}
/// ```openapi
/// {
///   "path": "/payments/epay/notify",
///   "method": "get",
///   "operation": {
///     "operationId": "receiveEPayQueryNotification",
///     "summary": "Receive a signed classic EPay query notification",
///     "security": [],
///     "description": "Bounded to 8192 query bytes. Duplicate or unknown fields are rejected. Verifies the configured merchant and exact saved CNY order, method and amount before binding payment identity and funding exactly once. A browser return is never payment evidence. Post-input processing has a two-second deadline; timeout requires delivery retry. Merchant compatibility and live collection remain unqualified.",
///     "parameters": [
///       {
///         "name": "pid",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[0-9]{1,32}$"
///         }
///       },
///       {
///         "name": "out_trade_no",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[0-9a-f]{32}$"
///         }
///       },
///       {
///         "name": "trade_no",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[A-Za-z0-9_-]{1,128}$"
///         }
///       },
///       {
///         "name": "type",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string"
///         }
///       },
///       {
///         "name": "money",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "description": "Exact decimal CNY matching the saved intent."
///         }
///       },
///       {
///         "name": "trade_status",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "const": "TRADE_SUCCESS"
///         }
///       },
///       {
///         "name": "sign",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "pattern": "^[0-9a-f]{32}$"
///         }
///       },
///       {
///         "name": "sign_type",
///         "in": "query",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "const": "MD5"
///         }
///       },
///       {
///         "name": "name",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "maxLength": 1024
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Verified payment committed or replayed; exactly one saved-order credit",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "text/plain": {
///             "schema": {
///               "type": "string",
///               "const": "success"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid notification, signature or saved-order evidence"
///       },
///       "409": {
///         "description": "Payment identity conflicts with an existing binding or another order"
///       },
///       "502": {
///         "description": "Integration unavailable or processing deadline exceeded; retry delivery"
///       },
///       "503": {
///         "description": "Durable storage unavailable; retry notification"
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(crate) async fn epay_notify_get(
    State(state): State<AppState>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<([(&'static str, &'static str); 1], &'static str), ApiError> {
    epay_notify(&state, query.as_deref().unwrap_or_default().as_bytes()).await
}
async fn epay_notify(
    state: &AppState,
    body: &[u8],
) -> Result<([(&'static str, &'static str); 1], &'static str), ApiError> {
    tokio::time::timeout(Duration::from_secs(2), epay_notify_inner(state, body))
        .await
        .map_err(|_| {
            ApiError::upstream_message("EPay notification processing timed out; retry delivery")
        })?
}
async fn epay_notify_inner(
    state: &AppState,
    body: &[u8],
) -> Result<([(&'static str, &'static str); 1], &'static str), ApiError> {
    let runtime = configuration::notification_runtime(state)
        .await?
        .ok_or_else(|| ApiError::upstream_message("EPay payments are not configured"))?;
    if body.is_empty() || body.len() > 8192 {
        return Err(ApiError::invalid_request("Invalid EPay notification"));
    }
    let references: Vec<_> = url::form_urlencoded::parse(body)
        .filter(|(key, _)| key == "out_trade_no")
        .collect();
    if references.len() != 1 {
        return Err(ApiError::invalid_request("Invalid EPay notification"));
    }
    let reference = Uuid::parse_str(&references[0].1)
        .map_err(|_| ApiError::invalid_request("Invalid EPay notification"))?;
    let order = state
        .store
        .customer_topup_for_callback("epay", &runtime.merchant, reference)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| ApiError::invalid_request("Invalid EPay notification"))?;
    if order.currency != "CNY" {
        return Err(ApiError::invalid_request("Invalid EPay notification"));
    }
    let expected = niu_payments::epay::ExpectedOrder {
        number: &order.id.simple().to_string(),
        payment_method: &order.payment_method,
        amount_nanos: order.amount_nanos,
    };
    let paid = runtime
        .verifier
        .verify_paid(body, &expected)
        .map_err(|_| ApiError::invalid_request("Invalid EPay payment evidence"))?;
    // The first verified callback establishes the immutable provider identity.
    // Retry after a funding failure can only use that same signed identity.
    state
        .store
        .bind_customer_topup_provider(order.organization_id, order.id, paid.platform_reference())
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .settle_verified_customer_topup(
            order.organization_id,
            order.id,
            paid.platform_reference(),
            order.amount_nanos,
        )
        .await
        .map_err(ApiError::from_store)?;
    if let Some(digest) = readiness::epay_configuration_digest(&runtime) {
        state
            .store
            .verify_payment_callback(order.id, "epay", &digest)
            .await
            .map_err(ApiError::from_store)?;
    }
    Ok(([("cache-control", "no-store")], "success"))
}

#[cfg(test)]
mod epay_tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use md5::{Digest, Md5};
    use tower::ServiceExt;
    #[test]
    fn epay_configuration_requires_credentials_and_complete_checkout() {
        let parse = |values: &[(&str, &str)]| {
            EPayRuntime::from_configuration(|name| {
                Ok(values
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned()))
            })
        };
        assert!(parse(&[]).unwrap().is_none());
        assert!(parse(&[("NIU_EPAY_ENDPOINT", "https://checkout.example")]).is_err());
        assert!(parse(&[("NIU_EPAY_PID", "1234")]).is_err());
        let credentials = [
            ("NIU_EPAY_PID", "1234"),
            ("NIU_EPAY_KEY", "fixture-key-0123456789"),
        ];
        assert!(parse(&credentials).unwrap().unwrap().checkout.is_none());
        let mut configured = credentials.to_vec();
        configured.push(("NIU_EPAY_ENDPOINT", "https://checkout.example"));
        assert!(parse(&configured).is_err());
        configured.extend([
            (
                "NIU_EPAY_NOTIFY_URL",
                "https://niu.example/payments/epay/notify",
            ),
            (
                "NIU_EPAY_RETURN_URL",
                "https://niu.example/settings/billing",
            ),
            ("NIU_EPAY_METHODS", "alipay,wxpay"),
        ]);
        assert!(parse(&configured).unwrap().unwrap().checkout.is_some());
        configured[2].1 = "http://checkout.example";
        assert!(parse(&configured).is_err());
    }
    fn state(pool: sqlx::PgPool) -> AppState {
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            niu_storage::Store::from_pool(pool),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "epay-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.epay_payments = Some(std::sync::Arc::new(EPayRuntime {
            merchant: "1234".into(),
            checkout: None,
            verifier: niu_payments::epay::Merchant::new(
                "1234".into(),
                "fixture-key-0123456789".into(),
            )
            .unwrap(),
        }));
        state
    }
    fn callback(order: Uuid, money: &str) -> String {
        let reference = order.simple().to_string();
        let unsigned = format!(
            "money={money}&out_trade_no={reference}&pid=1234&trade_no=provider123&trade_status=TRADE_SUCCESS&type=alipay"
        );
        let signature = format!(
            "{:x}",
            Md5::digest(format!("{unsigned}fixture-key-0123456789").as_bytes())
        );
        format!("{unsigned}&sign={signature}&sign_type=MD5")
    }
    async fn post(app: &axum::Router, body: &str) -> StatusCode {
        app.clone()
            .oneshot(
                Request::post("/payments/epay/notify")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }
    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn epay_checkout_api_saves_one_unfunded_order(pool: sqlx::PgPool) {
        let mut initial = state(pool.clone());
        let runtime = std::sync::Arc::get_mut(initial.epay_payments.as_mut().unwrap()).unwrap();
        runtime.checkout = Some(EPayCheckout {
            endpoint: "https://checkout.example".into(),
            notify: "https://niu.example/payments/epay/notify".into(),
            return_url: "https://niu.example/settings/billing".into(),
            methods: vec!["alipay".into()],
        });
        let company = initial
            .store
            .create_prepaid_organization("EPay initiation", "CNY")
            .await
            .unwrap();
        let app = crate::web::router(initial.clone());
        let key = Uuid::new_v4();
        let owner = initial
            .store
            .create_operator(
                niu_storage::OperatorScope {
                    organization_id: company,
                    project_id: None,
                },
                "Company funding owner",
                niu_storage::OperatorRole::Owner,
                3600,
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let foreign = initial
            .store
            .create_prepaid_organization("Foreign funding", "CNY")
            .await
            .unwrap();
        let path = format!("/api/v1/organizations/{company}/billing/topups");
        for (gateway, expected) in [
            ("stripe", StatusCode::BAD_REQUEST),
            ("unknown", StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let response = app.clone().oneshot(Request::post(&path).header("authorization", format!("Bearer {}", owner.token)).header("content-type", "application/json").body(Body::from(json!({"payment_gateway":gateway,"currency":"CNY","amount_nanos":"1230000000","payment_method":"alipay","idempotency_key":Uuid::new_v4()}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), expected);
        }
        for currency in ["USD", "cny"] {
            let response = app.clone().oneshot(Request::post(&path).header("authorization", format!("Bearer {}", owner.token)).header("content-type", "application/json").body(Body::from(json!({"currency":currency,"amount_nanos":"1230000000","payment_method":"alipay","idempotency_key":Uuid::new_v4()}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
        for (currency, available) in [("CNY", true), ("USD", false)] {
            let response = app.clone().oneshot(Request::get(format!("/api/v1/organizations/{company}/billing/payment-methods?currency={currency}"))
                .header("authorization", format!("Bearer {}", owner.token)).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let payload: Value = serde_json::from_slice(
                &axum::body::to_bytes(response.into_body(), 4096)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(payload["data"]["currency"], currency);
            assert_eq!(payload["data"]["available"], available);
            if !available {
                assert_eq!(payload["data"]["payment_methods"], json!([]));
            }
        }
        for (token, route, amount, request_key, expected) in [
            (
                "invalid-token",
                path.clone(),
                "1230000000",
                Uuid::new_v4(),
                StatusCode::UNAUTHORIZED,
            ),
            (
                owner.token.as_str(),
                format!("/api/v1/organizations/{foreign}/billing/topups"),
                "1230000000",
                Uuid::new_v4(),
                StatusCode::NOT_FOUND,
            ),
            (
                owner.token.as_str(),
                path.clone(),
                "0",
                Uuid::new_v4(),
                StatusCode::BAD_REQUEST,
            ),
            (
                owner.token.as_str(),
                path.clone(),
                "1230000001",
                Uuid::new_v4(),
                StatusCode::BAD_REQUEST,
            ),
        ] {
            let response = app.clone().oneshot(Request::post(route).header("authorization", format!("Bearer {token}")).header("content-type", "application/json").body(Body::from(json!({"amount_nanos":amount,"payment_method":"alipay","idempotency_key":request_key}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), expected);
        }
        for _ in 0..2 {
            let response = app.clone().oneshot(Request::post(format!("/api/v1/organizations/{company}/billing/topups"))
                .header("authorization", format!("Bearer {}", owner.token))
                .header("content-type", "application/json")
                .body(Body::from(json!({"payment_gateway":"epay","currency":"CNY","amount_nanos":"1230000000","payment_method":"alipay","idempotency_key":key}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        let changed = app.clone().oneshot(Request::post(&path).header("authorization", format!("Bearer {}", owner.token)).header("content-type", "application/json").body(Body::from(json!({"amount_nanos":"1240000000","payment_method":"alipay","idempotency_key":key}).to_string())).unwrap()).await.unwrap();
        assert_eq!(changed.status(), StatusCode::CONFLICT);
        let (history, _) = initial
            .store
            .customer_topup_history(company, None)
            .await
            .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["status"], "pending");
        let checkout = url::Url::parse(history[0]["checkout_url"].as_str().unwrap()).unwrap();
        assert_eq!(checkout.host_str(), Some("checkout.example"));
        assert_eq!(checkout.path(), "/submit.php");
        let fields: std::collections::HashMap<_, _> = checkout.query_pairs().into_owned().collect();
        assert_eq!(fields["money"], "1.23");
        assert_eq!(fields["pid"], "1234");
        let credits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_balance_entries WHERE kind='funding'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(credits, 0);
        let bindings: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_topup_provider_orders")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(bindings, 0);
        initial
            .store
            .configure_platform_currency("CNY")
            .await
            .unwrap();
        let digest =
            readiness::epay_configuration_digest(initial.epay_payments.as_ref().unwrap()).unwrap();
        assert!(
            !readiness::inspect(&initial).await.unwrap().ready,
            "saved checkout alone is not operational proof"
        );
        let order: Uuid = fields["out_trade_no"].parse().unwrap();
        assert_eq!(
            post(&app, &callback(order, "1.24")).await,
            StatusCode::BAD_REQUEST
        );
        assert!(
            !initial
                .store
                .payment_callback_verified("epay", &digest)
                .await
                .unwrap()
        );
        assert_eq!(post(&app, &callback(order, "1.23")).await, StatusCode::OK);
        assert!(readiness::inspect(&initial).await.unwrap().ready);
        assert_eq!(post(&app, &callback(order, "1.23")).await, StatusCode::OK);
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM payment_callback_verification WHERE order_id=$1",
        )
        .bind(order)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(receipts, 1, "replayed callbacks cannot mint fresh receipts");
        let mut changed = state(pool.clone());
        std::sync::Arc::get_mut(changed.epay_payments.as_mut().unwrap())
            .unwrap()
            .checkout = Some(EPayCheckout {
            endpoint: "https://checkout.example".into(),
            notify: "https://niu.example/payments/epay/notify".into(),
            return_url: "https://niu.example/changed-return".into(),
            methods: vec!["alipay".into()],
        });
        assert!(!readiness::inspect(&changed).await.unwrap().ready);
        assert_eq!(
            post(
                &crate::web::router(changed.clone()),
                &callback(order, "1.23")
            )
            .await,
            StatusCode::OK
        );
        assert!(
            !readiness::inspect(&changed).await.unwrap().ready,
            "old checkout replay cannot qualify changed configuration"
        );
    }
    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn epay_disabling_checkout_preserves_signed_settlement_for_existing_orders(
        pool: sqlx::PgPool,
    ) {
        let mut initial = state(pool.clone());
        initial.vendor_cipher = Some(std::sync::Arc::new(
            crate::vendors::crypto::CredentialCipher::new("isolated-epay-encryption-key-123456789")
                .unwrap(),
        ));
        initial
            .store
            .configure_platform_currency("CNY")
            .await
            .unwrap();
        let company = initial
            .store
            .create_prepaid_organization("Disabled checkout recovery", "CNY")
            .await
            .unwrap();
        let app = crate::web::router(initial.clone());
        let auth = "Bearer epay-test-installation-token-123456789";
        let mut settings = json!({"expected_revision":"0","enabled":true,"merchant_id":"1234","key":"fixture-key-0123456789","endpoint":"https://checkout.example","notify_url":"https://niu.example/payments/epay/notify","return_url":"https://niu.example/settings/billing","methods":["alipay"]});
        let response = app
            .clone()
            .oneshot(
                Request::put("/api/v1/admin/payments/epay")
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(settings.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let path = format!("/api/v1/organizations/{company}/billing/topups");
        let input = json!({"payment_gateway":"epay","currency":"CNY","amount_nanos":"1230000000","payment_method":"alipay","idempotency_key":Uuid::new_v4()});
        let response = app
            .clone()
            .oneshot(
                Request::post(&path)
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(input.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let order: Uuid =
            sqlx::query_scalar("SELECT id FROM customer_topup_orders WHERE organization_id=$1")
                .bind(company)
                .fetch_one(&pool)
                .await
                .unwrap();
        let mut rotated = settings.clone();
        rotated["expected_revision"] = json!("1");
        rotated["key"] = json!("replacement-key-0123456789");
        let response = app
            .clone()
            .oneshot(
                Request::put("/api/v1/admin/payments/epay")
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(rotated.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::CONFLICT,
            "pending orders retain original signing credentials"
        );
        settings["expected_revision"] = json!("1");
        settings["enabled"] = json!(false);
        settings["key"] = json!("");
        let response = app
            .clone()
            .oneshot(
                Request::put("/api/v1/admin/payments/epay")
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(settings.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!readiness::inspect(&initial).await.unwrap().ready);
        let mut input = input;
        input["idempotency_key"] = json!(Uuid::new_v4());
        let response = app
            .clone()
            .oneshot(
                Request::post(&path)
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(input.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "disabled integration must not admit checkout"
        );
        for _ in 0..2 {
            assert_eq!(post(&app, &callback(order, "1.23")).await, StatusCode::OK);
        }
        let credits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_balance_entries WHERE kind='funding'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(credits, 1);
        assert!(
            !readiness::inspect(&initial).await.unwrap().ready,
            "settlement does not re-enable disabled checkout"
        );
    }

    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn epay_callbacks_bind_verified_identity_and_credit_once_after_failure(
        pool: sqlx::PgPool,
    ) {
        let initial = state(pool.clone());
        let company = initial
            .store
            .create_prepaid_organization("EPay callback fixture", "CNY")
            .await
            .unwrap();
        let order = initial
            .store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_230_000_000,
                    aggregator: "epay",
                    merchant: "1234",
                    payment_method: "alipay",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        let app = crate::web::router(initial.clone());
        // Even correctly signed evidence cannot cross the saved adapter or merchant.
        for (aggregator, merchant) in [("zhifux", "1234"), ("epay", "5678")] {
            let foreign = initial
                .store
                .create_customer_topup(
                    company,
                    &niu_storage::TopupInput {
                        currency: "CNY",
                        amount_nanos: 1_230_000_000,
                        aggregator,
                        merchant,
                        payment_method: "alipay",
                        idempotency_key: Uuid::new_v4(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                post(&app, &callback(foreign.id, "1.23")).await,
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(
            post(&app, &callback(order.id, "1.24")).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            post(&app, &format!("{}&pid=1234", callback(order.id, "1.23"))).await,
            StatusCode::BAD_REQUEST
        );
        let bindings: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_topup_provider_orders")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(bindings, 0);
        let mut lock = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
            .bind(company)
            .execute(&mut *lock)
            .await
            .unwrap();
        let timed_out = tokio::time::timeout(
            Duration::from_secs(4),
            post(&app, &callback(order.id, "1.23")),
        )
        .await
        .unwrap();
        assert!(
            matches!(
                timed_out,
                StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE
            ),
            "either the handler deadline or bounded storage wait may expire first; neither acknowledges payment: {timed_out}"
        );
        lock.rollback().await.unwrap();
        let bindings: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_topup_provider_orders")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(bindings, 0);
        sqlx::query("CREATE FUNCTION reject_epay_credit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected funding failure'; END $$").execute(&pool).await.unwrap();
        sqlx::query("CREATE TRIGGER reject_epay_credit BEFORE INSERT ON customer_balance_entries FOR EACH ROW EXECUTE FUNCTION reject_epay_credit()").execute(&pool).await.unwrap();
        let signed = callback(order.id, "1.23");
        assert_eq!(post(&app, &signed).await, StatusCode::SERVICE_UNAVAILABLE);
        let credited: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_topup_settlements")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(credited, 0);
        sqlx::query("DROP TRIGGER reject_epay_credit ON customer_balance_entries")
            .execute(&pool)
            .await
            .unwrap();
        let rebuilt = crate::web::router(state(pool.clone()));
        let (first, second) = tokio::join!(post(&rebuilt, &signed), post(&rebuilt, &signed));
        assert_eq!((first, second), (StatusCode::OK, StatusCode::OK));
        let response = rebuilt
            .clone()
            .oneshot(
                Request::get(format!("/payments/epay/notify?{signed}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap(),
            "success"
        );
        let entries:(i64,i64)=sqlx::query_as("SELECT count(*),sum(amount_nanos)::bigint FROM customer_balance_entries WHERE kind='funding'").fetch_one(&pool).await.unwrap();
        assert_eq!(entries, (1, 1_230_000_000));
        let references:i64=sqlx::query_scalar("SELECT count(*) FROM customer_topup_provider_orders WHERE platform_reference='provider123'").fetch_one(&pool).await.unwrap();
        assert_eq!(references, 1);
        let another = initial
            .store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "CNY",
                    amount_nanos: 1_230_000_000,
                    aggregator: "epay",
                    merchant: "1234",
                    payment_method: "alipay",
                    idempotency_key: Uuid::new_v4(),
                },
            )
            .await
            .unwrap();
        // The same provider payment is not a second credit, even with a valid
        // signature and a different saved merchant order.
        assert_eq!(
            post(&rebuilt, &callback(another.id, "1.23")).await,
            StatusCode::CONFLICT
        );
        assert!(
            initial
                .store
                .customer_topup_platform_reference(company, another.id)
                .await
                .unwrap()
                .is_none()
        );
        let entries: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_balance_entries WHERE kind='funding'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(entries, 1);
    }

    #[sqlx::test(migrator = "niu_storage::MIGRATOR")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_wechat_pay_topup_accepted_by_gateway_validation_and_postgres(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        store.configure_platform_currency("USD").await.unwrap();
        let company = store
            .create_prepaid_organization("Stripe WeChat Pay Org", "USD")
            .await
            .unwrap();
        let idempotency_key = Uuid::new_v4();
        let order = store
            .create_customer_topup(
                company,
                &niu_storage::TopupInput {
                    currency: "USD",
                    amount_nanos: 2_000_000_000,
                    aggregator: "stripe",
                    merchant: "fixtureMerchant",
                    payment_method: "wechat_pay",
                    idempotency_key,
                },
            )
            .await
            .unwrap();
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "stripe-test-installation-token-123456789".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.stripe_payments = Some(std::sync::Arc::new(StripeRuntime {
            merchant: "fixtureMerchant".into(),
            endpoint_secret: "whsec_fixture_only".into(),
            live_mode: false,
            checkout: Some(StripeCheckout {
                client: niu_payments::stripe_transport::Client::new(
                    "sk_test_fixture_only".into(),
                    false,
                )
                .unwrap(),
                currency: "usd".into(),
                success_url: "https://niu.example/settings/billing".into(),
                cancel_url: "https://niu.example/settings/billing".into(),
                methods: vec!["card".into(), "alipay".into(), "wechat_pay".into()],
            }),
        }));
        store
            .bind_customer_topup_checkout(
                company,
                order.id,
                "cs_test_wechat_fixture",
                "https://checkout.stripe.com/c/pay/cs_test_wechat_fixture#saved",
            )
            .await
            .unwrap();
        let app = crate::web::router(state);
        let response = app
            .oneshot(
                Request::post(format!("/api/v1/organizations/{company}/billing/topups"))
                    .header(
                        "authorization",
                        "Bearer stripe-test-installation-token-123456789",
                    )
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "amount_nanos": "2000000000",
                            "payment_method": "wechat_pay",
                            "idempotency_key": idempotency_key
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let payload: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 16384)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(payload["data"]["payment_method"], "wechat_pay");
    }
}
