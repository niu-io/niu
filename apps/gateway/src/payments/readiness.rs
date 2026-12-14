//! Payment setup or authorized company funding prerequisite (issue #101).
//! Configuration readiness is not a claim of merchant settlement verification.
use crate::{
    error::ApiError,
    state::{AdminAuthorization, AppState},
};
use axum::{
    Json, RequestExt,
    body::Body,
    extract::{MatchedPath, Path, Query, State},
    http::Request,
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize)]
pub(crate) struct Readiness {
    pub ready: bool,
    pub reason: Option<&'static str>,
}

/// Bind stored Stripe evidence to all effective checkout and callback settings.
/// Never serialize this digest or the source settings to customer responses.
pub(super) fn stripe_configuration_digest(
    runtime: &super::StripeRuntime,
    currency: &str,
) -> Option<[u8; 32]> {
    let checkout = runtime.checkout.as_ref()?;
    let context = serde_json::to_vec(&(
        "stripe-installation-v1",
        &runtime.merchant,
        &runtime.endpoint_secret,
        runtime.live_mode,
        currency,
        &checkout.currency,
        &checkout.success_url,
        &checkout.cancel_url,
        &checkout.methods,
    ))
    .ok()?;
    Some(checkout.client.configuration_digest(&context))
}

pub(super) fn epay_configuration_digest(runtime: &super::EPayRuntime) -> Option<[u8; 32]> {
    let checkout = runtime.checkout.as_ref()?;
    let context = serde_json::to_vec(&(
        "epay-installation-v1",
        &runtime.merchant,
        "CNY",
        &checkout.endpoint,
        &checkout.notify,
        &checkout.return_url,
        &checkout.methods,
    ))
    .ok()?;
    Some(runtime.verifier.configuration_digest(&context))
}

pub(super) fn zhifux_configuration_digest(runtime: &super::Runtime) -> [u8; 32] {
    let context = serde_json::to_vec(&(
        "zhifux-installation-v1",
        &runtime.merchant,
        "CNY",
        &runtime.notify_url,
        &runtime.payment_methods,
    ))
    .unwrap_or_else(|_| b"zhifux-configuration-unavailable".to_vec());
    runtime.client.configuration_digest(&context)
}

#[derive(Serialize)]
pub(crate) struct GatewayVerification {
    pub gateway: &'static str,
    pub checkout_enabled: bool,
    pub currency_supported: bool,
    pub account_verified: Option<bool>,
    pub callback_verified: bool,
    pub ready: bool,
}
#[derive(Serialize)]
pub(crate) struct Verification {
    pub currency_configured: bool,
    pub gateways: Vec<GatewayVerification>,
}

/// Same authoritative evidence powers admission and the administrator recovery view.
/// One statement returns installation currency, merchant configuration and
/// configuration-bound evidence; digests still come from the live runtime, so
/// a cache can never keep a revoked or expired gateway positive.
pub(crate) async fn verification(state: &AppState) -> Result<Verification, ApiError> {
    let facts = state
        .store
        .payment_readiness_facts()
        .await
        .map_err(ApiError::from_store)?;
    verification_from_facts(state, facts).await
}

async fn verification_from_facts(
    state: &AppState,
    facts: niu_storage::PaymentReadinessFacts,
) -> Result<Verification, ApiError> {
    let currency = facts.currency.clone();
    let mut gateways = Vec::new();
    let checkout = state
        .stripe_payments
        .as_ref()
        .and_then(|r| r.checkout.as_ref());
    let checkout_enabled = checkout.is_some_and(|c| !c.methods.is_empty());
    let currency_supported = checkout.is_some_and(|c| {
        currency
            .as_ref()
            .is_some_and(|currency| c.currency.eq_ignore_ascii_case(currency))
    });
    let mock = super::mock_runtime::available();
    let (account_verified, callback_verified) = if !mock {
        if let Some(digest) = state.stripe_payments.as_ref().and_then(|r| {
            currency
                .as_ref()
                .and_then(|c| stripe_configuration_digest(r, c))
        }) {
            (
                Some(facts.verification_valid("stripe", "account", &digest)),
                facts.callback_verified("stripe", &digest),
            )
        } else {
            (Some(false), false)
        }
    } else {
        (None, false)
    };
    let ready = checkout_enabled
        && currency_supported
        && if mock {
            super::mock_runtime::ready().await
        } else {
            account_verified == Some(true) && callback_verified
        };
    gateways.push(GatewayVerification {
        gateway: "stripe",
        checkout_enabled,
        currency_supported,
        account_verified,
        callback_verified,
        ready,
    });
    Ok(Verification {
        currency_configured: currency.is_some(),
        gateways,
    })
}

pub(crate) async fn inspect(state: &AppState) -> Result<Readiness, ApiError> {
    let verification = verification(state).await?;
    let ready = verification.gateways.iter().any(|gateway| gateway.ready);
    Ok(Readiness {
        ready,
        reason: if ready {
            None
        } else if !verification.currency_configured {
            Some("currency_required")
        } else {
            Some("payment_setup_required")
        },
    })
}

async fn organization_has_funding(
    state: &AppState,
    organization: Option<uuid::Uuid>,
) -> Result<bool, ApiError> {
    if let Some(organization) = organization
        && let Some(currency) = state
            .store
            .platform_currency()
            .await
            .map_err(ApiError::from_store)?
        && state
            .store
            .customer_has_funding_arrangement(organization, &currency)
            .await
            .map_err(ApiError::from_store)?
    {
        return Ok(true);
    }
    Ok(false)
}

/// Owner-funded models or company funding are alternatives to merchant setup, never a cross-tenant
/// installation bypass. Callers must resolve and authorize the company first.
pub(crate) async fn inspect_organization(
    state: &AppState,
    organization: Option<uuid::Uuid>,
) -> Result<Readiness, ApiError> {
    if state.operating_mode == crate::state::OperatingMode::Internal
        || organization_has_funding(state, organization).await?
    {
        return Ok(Readiness {
            ready: true,
            reason: None,
        });
    }
    inspect(state).await
}

#[derive(Deserialize)]
pub(crate) struct ReadinessQuery {
    organization: Option<uuid::Uuid>,
}

/// ```openapi
/// {"path":"/api/v1/payments/readiness","method":"get","operation":{"operationId":"getPaymentReadiness","summary":"Read deployment service and payment readiness","x-niu-implementation":"implemented","security":[{},{"bearerAuth":[]}],"description":"Anonymous reads describe installation payment configuration only. Internal-use deployments do not require payment setup; this never authorizes shared commercial inference. Authenticated reads may select an authorized company using organization; member sessions default to their own company. An explicit funded, granted or approved-credit arrangement in the platform currency permits that company to use self-hosted workspace inference without a merchant. Empty accounts and another company’s funds never qualify. This setup decision is separate from per-request balance reservation; spending credits does not hide history or settings. Authentication, administration, directory lookup, non-spending workspace configuration (API keys, guardrails, limits, routing, evaluations, events, billing/rate reads), model discovery, saved history and funding recovery stay available while model invocation and paid dispatch remain gated. No amounts, merchant credentials or identities are returned.","responses":{"200":{"description":"Current prerequisite state","content":{"application/json":{"schema":{"type":"object","required":["data"],"properties":{"data":{"type":"object","required":["ready","reason"],"properties":{"ready":{"type":"boolean"},"reason":{"type":["string","null"],"enum":["currency_required","payment_setup_required",null]}}}}}}}},"500":{"description":"Readiness could not be established; clients must not assume readiness."},"401":{"description":"Requested authenticated scope has no valid session"},"403":{"description":"Company outside authorized scope"}},"parameters":[{"name":"organization","in":"query","required":false,"schema":{"type":"string","format":"uuid"},"description":"Authenticated company scope; installation credentials may select a company, members may only select their own."}]}}
/// ```
pub(crate) async fn read(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(query): Query<ReadinessQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let organization = if query.organization.is_some()
        || headers.contains_key("authorization")
        || headers.contains_key("cookie")
    {
        let authorization = state
            .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
            .await?;
        authorized_organization(authorization, query.organization)?
    } else {
        None
    };
    Ok(Json(
        json!({"data":inspect_organization(&state, organization).await?}),
    ))
}

fn authorized_organization(
    authorization: AdminAuthorization,
    requested: Option<uuid::Uuid>,
) -> Result<Option<uuid::Uuid>, ApiError> {
    if let Some(organization) = requested {
        if !authorization.permits_organization(organization) {
            return Err(ApiError::forbidden());
        }
        return Ok(Some(organization));
    }
    Ok(match authorization {
        AdminAuthorization::Installation => None,
        AdminAuthorization::Operator(member) => Some(member.scope.organization_id),
    })
}

// Match registered route templates rather than user-supplied path spellings.
/// ```openapi
/// {"path":"/api/v1/admin/payments/stripe/verification","method":"get","operation":{"operationId":"getStripeVerification","summary":"Read Stripe verification evidence","x-niu-implementation":"implemented","description":"Installation administrator only. Reads evidence bound to current effective Stripe configuration and currency. Account and callback verification are separate; no merchant identity or credentials are returned. Does not contact Stripe.","security":[{"bearerAuth":[]}],"responses":{"200":{"description":"Current configuration-bound verification","content":{"application/json":{"schema":{"type":"object","properties":{"data":{"type":"object","properties":{"account_verified":{"type":"boolean"},"callback_verified":{"type":"boolean"}}}}}}}},"403":{"description":"Installation administrator required"},"400":{"description":"Real Stripe checkout is not configured"}}}}
/// ```
pub(crate) async fn stripe_verification(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    authorize_verification(&state, &headers, niu_storage::AdminPermission::Read).await?;
    let (_, digest) = current_stripe_verification(&state).await?;
    let account = state
        .store
        .payment_verification_valid("stripe", &digest, "account")
        .await
        .map_err(ApiError::from_store)?;
    let callback = state
        .store
        .payment_callback_verified("stripe", &digest)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(
        json!({"data":{"account_verified":account,"callback_verified":callback}}),
    ))
}
/// ```openapi
/// {"path":"/api/v1/admin/payments/stripe/verification","method":"post","operation":{"operationId":"verifyStripeAccount","summary":"Check the configured Stripe account","x-niu-implementation":"implemented","description":"Installation administrator write permission required. Performs a bounded read-only Stripe account check and persists evidence for the current configuration for ten minutes. Does not create checkout, charge money, or assert callback verification. Transient check failure preserves prior evidence only until its original expiry; credential rejection or disabled charges revokes it immediately. Mock mode is excluded. Merchant errors are sanitized.","security":[{"bearerAuth":[]}],"responses":{"200":{"description":"Account check result","content":{"application/json":{"schema":{"type":"object","properties":{"data":{"type":"object","properties":{"result":{"type":"string","enum":["account_enabled","account_disabled","credentials_rejected","check_unavailable"]}}}}}}}},"403":{"description":"Installation administrator required"},"400":{"description":"Real Stripe checkout is not configured"}}}}
/// ```
pub(crate) async fn verify_stripe_account(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    authorize_verification(&state, &headers, niu_storage::AdminPermission::Write).await?;
    Ok(Json(
        json!({"data":{"result":check_stripe_account(&state).await?}}),
    ))
}

async fn check_stripe_account(state: &AppState) -> Result<&'static str, ApiError> {
    let (runtime, digest) = current_stripe_verification(state).await?;
    let check = state
        .store
        .begin_payment_verification("stripe", &digest, "account")
        .await
        .map_err(ApiError::from_store)?;
    let Some(checkout) = runtime.checkout.as_ref() else {
        return Err(ApiError::upstream_message(
            "Payment checkout is not configured",
        ));
    };
    let result = match checkout.client.account_status().await {
        Ok(account) if account.charges_enabled => "account_enabled",
        Ok(_) => "account_disabled",
        Err(niu_payments::stripe_transport::AccountCheckError::Rejected) => "credentials_rejected",
        Err(niu_payments::stripe_transport::AccountCheckError::Unavailable) => "check_unavailable",
    };
    if result == "check_unavailable" {
        state
            .store
            .payment_verification_unavailable(check)
            .await
            .map_err(ApiError::from_store)?;
    } else {
        state
            .store
            .finish_payment_verification(check, (result == "account_enabled").then_some(600))
            .await
            .map_err(ApiError::from_store)?;
    }
    Ok(result)
}

/// Keep account evidence fresh outside customer requests. A transient outage gets
/// only the remainder of the original ten-minute validity; it never extends it.
pub(crate) fn spawn_account_checks(
    state: &AppState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> Option<tokio::task::JoinHandle<()>> {
    if super::mock_runtime::available()
        || state
            .stripe_payments
            .as_ref()
            .and_then(|runtime| runtime.checkout.as_ref())
            .is_none()
    {
        return None;
    }
    let state = state.clone();
    Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {},
                _ = shutdown.changed() => break,
            }
            if *shutdown.borrow() {
                break;
            }
            if check_stripe_account(&state).await.is_err() {
                tracing::warn!("Stripe account evidence could not be refreshed");
            }
        }
    }))
}
async fn authorize_verification(
    state: &AppState,
    headers: &axum::http::HeaderMap,
    permission: niu_storage::AdminPermission,
) -> Result<(), ApiError> {
    if !state
        .authorize_admin_headers(headers, permission)
        .await?
        .can_manage_platform()
    {
        return Err(ApiError::forbidden());
    }
    Ok(())
}
async fn current_stripe_verification(
    state: &AppState,
) -> Result<(&super::StripeRuntime, [u8; 32]), ApiError> {
    if super::mock_runtime::available() {
        return Err(ApiError::invalid_request(
            "Use the mock payment gateway controls in test mode",
        ));
    }
    let runtime = state.stripe_payments.as_ref().ok_or_else(|| {
        ApiError::invalid_request("Configure Stripe checkout before verification")
    })?;
    let currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| ApiError::invalid_request("Configure the platform currency first"))?;
    let digest = stripe_configuration_digest(runtime, &currency).ok_or_else(|| {
        ApiError::invalid_request("Configure Stripe checkout before verification")
    })?;
    Ok((runtime, digest))
}

// Account funding, authentication and administration remain available for recovery.
fn customer_feature(path: &str) -> bool {
    if matches!(
        path,
        "/api/v1/public/currency"
            | "/api/v1/public/branding"
            | "/v1/key"
            | "/v1/auth/key"
            | "/v1/models"
            | "/v1/models/{*id}"
            | "/v1beta/models"
            | "/v1/credits"
            | "/v1/generations"
            | "/v1/generations/{id}"
            | "/v1/generation"
            | "/v1/video/models"
            | "/v1/media/capabilities"
    ) {
        return false;
    }
    // A short-lived source capability is not a spending feature. The Provider
    // must be able to fetch it even while the installation is not ready; the
    // handler still enforces token expiry, binding and delivery limits.
    if path.starts_with("/v1/media/sources/") {
        return false;
    }
    // These resource operations never invoke models or reserve customer funds.
    // Their handlers still enforce the credential's scope and management grants.
    if [
        "/v1/routing",
        "/v1/evaluations",
        "/v1/events",
        "/api/v1/workspaces/{workspace}/routing",
        "/api/v1/workspaces/{workspace}/evaluations",
        "/api/v1/workspaces/{workspace}/events",
        "/api/v1/workspaces/{workspace}/guardrails",
        "/api/v1/workspaces/{workspace}/spending-limit",
        "/api/v1/workspaces/{workspace}/units/limit",
        "/api/v1/workspaces/{workspace}/billing",
        "/api/v1/workspaces/{workspace}/codex-connections",
    ]
    .iter()
    .any(|root| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }) {
        return false;
    }
    path == "/v1"
        || path.starts_with("/v1/")
        || path == "/v1beta"
        || path.starts_with("/v1beta/")
        || path
            .strip_prefix("/api/v1/")
            .is_some_and(|path| path == "workspaces" || path.starts_with("workspaces/"))
}

// Credential and key-policy management never dispatches upstream inference or
// reserves customer funds; actual model calls remain strictly gated by readiness
// and per-request monetary reservation.
fn credential_maintenance(path: &str, method: &axum::http::Method) -> bool {
    let Some(rest) = path.strip_prefix("/api/v1/workspaces/{workspace}/keys") else {
        return false;
    };
    if rest.is_empty() {
        return matches!(*method, axum::http::Method::GET | axum::http::Method::POST);
    }
    rest.starts_with('/')
        && matches!(
            *method,
            axum::http::Method::GET
                | axum::http::Method::POST
                | axum::http::Method::PUT
                | axum::http::Method::PATCH
                | axum::http::Method::DELETE
        )
}

// Existing request history, drafts and read-only media/asset inspection remain
// available without funding. Individual handlers still enforce workspace and
// payload authorization, while paid upstream dispatches remain strictly gated.
fn saved_history(path: &str, method: &axum::http::Method) -> bool {
    // Allow local chat/draft housekeeping and privacy payload deletion (no upstream call).
    if matches!(
        path,
        "/api/v1/workspaces/{workspace}/chats/draft"
            | "/api/v1/workspaces/{workspace}/chats/drafts"
            | "/api/v1/workspaces/{workspace}/chats/drafts/{draft}"
            | "/api/v1/workspaces/{workspace}/chats/{id}"
            | "/api/v1/workspaces/{workspace}/chats/{id}/archive"
            | "/api/v1/workspaces/{workspace}/video/draft"
    ) && matches!(
        *method,
        axum::http::Method::GET | axum::http::Method::PUT | axum::http::Method::DELETE
    ) {
        return true;
    }
    if path == "/api/v1/workspaces/{workspace}/requests/{attempt}/payloads"
        && *method == axum::http::Method::DELETE
    {
        return true;
    }
    if *method != axum::http::Method::GET {
        return false;
    }
    // Read-only incident, asset, artifact, media-operation and billing history
    // remains available without funding; each handler independently enforces its scope.
    if matches!(
        path,
        "/v1/incidents/{reference}"
            | "/v1beta/models/{*model_action}"
            | "/api/v1/workspaces/{workspace}/incidents"
            | "/api/v1/workspaces/{workspace}/billing"
            | "/api/v1/workspaces/{workspace}/billing/invoices"
            | "/api/v1/workspaces/{workspace}/billing/invoices/{invoice}"
            | "/api/v1/workspaces/{workspace}/video/draft"
            | "/api/v1/workspaces/{workspace}/media/asset-operation-models"
    ) {
        return true;
    }
    path.strip_prefix("/api/v1/workspaces/{workspace}/requests")
        .is_some_and(|rest| {
            matches!(
                rest,
                "" | "/{attempt}"
                    | "/{attempt}/payloads"
                    | "/{attempt}/guardrails"
                    | "/{attempt}/usage-reconciliation"
                    | "/export"
            )
        })
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/chats")
            .is_some_and(|rest| {
                matches!(
                    rest,
                    "" | "/draft" | "/drafts" | "/drafts/{draft}" | "/{id}" | "/{id}/export"
                )
            })
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/sessions")
            .is_some_and(|rest| matches!(rest, "" | "/{session}"))
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/video/intents")
            .is_some_and(|rest| matches!(rest, "" | "/{intent}"))
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/asset-group-intents")
            .is_some_and(|rest| matches!(rest, "" | "/{intent}/request"))
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/tasks")
            .is_some_and(|rest| matches!(rest, "" | "/{task}" | "/{task}/diagnostics"))
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/assets")
            .is_some_and(|rest| matches!(rest, "" | "/{asset}" | "/{asset}/content"))
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/artifacts")
            .is_some_and(|rest| {
                matches!(
                    rest,
                    "" | "/{task}/{kind}" | "/{task}/{kind}/content" | "/{task}/{kind}/capture"
                )
            })
        || path
            .strip_prefix("/api/v1/workspaces/{workspace}/media/operations")
            .is_some_and(|rest| matches!(rest, "" | "/{id}" | "/by-idempotency/{id}"))
}

pub(crate) async fn gate(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    if request.method() == axum::http::Method::OPTIONS {
        return next.run(request).await;
    }
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .map(|value| value.as_str())
        .unwrap_or(request.uri().path())
        .to_owned();
    // Directory and creation handlers enforce their own scope and write access.
    let directory = path == "/api/v1/workspaces";
    let workspace_management = matches!(
        *request.method(),
        axum::http::Method::PATCH | axum::http::Method::DELETE
    ) && path == "/api/v1/workspaces/{workspace}";
    let lookup =
        path == "/api/v1/workspaces/{workspace}" && request.method() == axum::http::Method::GET;
    if customer_feature(&path)
        && !directory
        && !workspace_management
        && !lookup
        && !credential_maintenance(&path, request.method())
        && !saved_history(&path, request.method())
    {
        if state.operating_mode == crate::state::OperatingMode::Internal {
            return next.run(request).await;
        }
        // Hot-path optimization for `/v1/*` inference: funded commercial
        // organizations qualify immediately via cached auth + cached funding
        // arrangement without paying a per-request `payment_readiness_facts`
        // round-trip on every call. Unfunded or unauthenticated requests fall
        // through to the authoritative live `inspect(&state)` gate below.
        let mut cached_v1_auth = None;
        if path.starts_with("/v1") {
            let auth = if path == "/v1/messages" || path == "/v1/messages/count_tokens" {
                state
                    .authorize_invocation_headers(request.headers(), "messages")
                    .await
            } else if path.starts_with("/v1beta/models/") {
                state
                    .authorize_invocation_headers(request.headers(), "content")
                    .await
            } else {
                state.authorize_api_headers(request.headers()).await
            };
            if let Ok(ref principal) = auth
                && matches!(
                    organization_has_funding(&state, Some(principal.scope().organization_id)).await,
                    Ok(true)
                )
            {
                return next.run(request).await;
            }
            cached_v1_auth = Some(auth.map(|principal| Some(principal.scope().organization_id)));
        }
        let base_readiness = inspect(&state).await;
        if matches!(base_readiness, Ok(Readiness { ready: true, .. })) {
            return next.run(request).await;
        }
        let scope = if let Some(auth) = cached_v1_auth {
            auth
        } else {
            match state
                .authorize_admin_headers(request.headers(), niu_storage::AdminPermission::Read)
                .await
            {
                Err(error) => Err(error),
                Ok(authorization) => {
                    match request.extract_parts::<Path<Vec<(String, String)>>>().await {
                        Err(_) => Err(ApiError::invalid_request("Invalid workspace scope")),
                        Ok(Path(parameters)) => {
                            if let Some((_, raw)) =
                                parameters.iter().find(|(name, _)| name == "workspace")
                            {
                                match raw.parse::<uuid::Uuid>() {
                                    Err(_) => {
                                        Err(ApiError::invalid_request("Invalid workspace scope"))
                                    }
                                    Ok(workspace) => {
                                        crate::admin::workspace_aliases::authorize_workspace(
                                            &state,
                                            request.headers(),
                                            workspace,
                                            niu_storage::AdminPermission::Read,
                                        )
                                        .await
                                        .map(|(_, scope)| Some(scope.organization_id))
                                    }
                                }
                            } else if let Some((_, raw)) =
                                parameters.iter().find(|(name, _)| name == "organization")
                            {
                                match raw.parse::<uuid::Uuid>() {
                                    Err(_) => {
                                        Err(ApiError::invalid_request("Invalid company scope"))
                                    }
                                    Ok(organization) => {
                                        authorized_organization(authorization, Some(organization))
                                    }
                                }
                            } else {
                                authorized_organization(authorization, None)
                            }
                        }
                    }
                }
            }
        };
        let organization = match scope {
            Ok(value) => value,
            Err(error) => return error.into_response(),
        };
        let reason = if path.starts_with("/v1") {
            match base_readiness {
                Ok(readiness) => readiness.reason.unwrap_or("readiness_unavailable"),
                Err(_) => "readiness_unavailable",
            }
        } else {
            match inspect_organization(&state, organization).await {
                Ok(Readiness { ready: true, .. }) => return next.run(request).await,
                Ok(readiness) => readiness.reason.unwrap_or("readiness_unavailable"),
                Err(_) => "readiness_unavailable",
            }
        };
        let message = match reason {
            "currency_required" => {
                "Ask your service administrator to configure the platform currency, then retry."
            }
            "payment_setup_required" => {
                "Check Billing for available funding methods. If none are available, ask your service administrator to arrange funding. Retry after funds are credited."
            }
            _ => {
                "Payment readiness could not be checked. Retry shortly. If the problem persists, contact your service administrator."
            }
        };
        let status = match reason {
            "payment_setup_required" => axum::http::StatusCode::PAYMENT_REQUIRED,
            _ => axum::http::StatusCode::SERVICE_UNAVAILABLE,
        };
        return (
            status,
            Json(json!({"error":{
                "type":"payment_setup_required", "code":reason, "message":message
            }})),
        )
            .into_response();
    }
    next.run(request).await
}

/// Real configuration validation with inert test credentials; never contacts a merchant.
#[cfg(test)]
pub(crate) async fn configure_test_gateway(state: &mut AppState) {
    configure_test_gateway_currency(state, "usd").await;
}

#[cfg(test)]
pub(crate) async fn configure_test_gateway_currency(state: &mut AppState, currency: &str) {
    state.stripe_payments = Some(std::sync::Arc::new(super::StripeRuntime {
        merchant: "ReadinessFixture".into(),
        endpoint_secret: "whsec_readiness_fixture_1234567890".into(),
        live_mode: false,
        checkout: Some(super::StripeCheckout {
            client: niu_payments::stripe_transport::Client::new(
                "sk_test_readiness_fixture_1234567890".into(),
                false,
            )
            .unwrap(),
            currency: currency.into(),
            methods: vec!["card".into()],
            success_url: "https://example.test/success".into(),
            cancel_url: "https://example.test/cancel".into(),
        }),
    }));
    qualify_test_gateway(state, &currency.to_ascii_uppercase()).await;
}

/// Synthetic evidence uses the real storage constraints; no production bypass or merchant call.
#[cfg(test)]
async fn qualify_test_gateway(state: &AppState, currency: &str) {
    let runtime = state.stripe_payments.as_ref().unwrap();
    let digest = stripe_configuration_digest(runtime, currency).unwrap();
    let check = state
        .store
        .begin_payment_verification("stripe", &digest, "account")
        .await
        .unwrap();
    state
        .store
        .finish_payment_verification(check, Some(600))
        .await
        .unwrap();
    let company = state
        .store
        .create_prepaid_organization("Isolated merchant verification", currency)
        .await
        .unwrap();
    let order = state
        .store
        .create_customer_topup(
            company,
            &niu_storage::TopupInput {
                currency,
                amount_nanos: 2_000_000_000,
                aggregator: "stripe",
                merchant: &runtime.merchant,
                payment_method: "card",
                idempotency_key: uuid::Uuid::new_v4(),
            },
        )
        .await
        .unwrap();
    assert!(
        state
            .store
            .claim_customer_topup_creation(company, order.id)
            .await
            .unwrap()
    );
    state
        .store
        .bind_payment_checkout_verification(order.id, "stripe", &digest)
        .await
        .unwrap();
    let session = format!("cs_test_{}", order.id.simple());
    state
        .store
        .bind_customer_topup_checkout(
            company,
            order.id,
            &session,
            &format!("https://checkout.stripe.com/c/pay/{session}"),
        )
        .await
        .unwrap();
    state
        .store
        .settle_verified_customer_topup(company, order.id, &session, 2_000_000_000)
        .await
        .unwrap();
    state
        .store
        .verify_payment_callback(order.id, "stripe", &digest)
        .await
        .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gates_customer_features_but_preserves_setup_and_funding() {
        for path in [
            "/api/v1/workspaces",
            "/api/v1/workspaces/{workspace}/keys",
            "/api/v1/workspaces/{workspace}",
            "/api/v1/workspaces/{workspace}/chats",
            "/v1/chat/completions",
            "/v1beta/models/{model_action}",
        ] {
            assert!(customer_feature(path), "{path}");
        }
        for path in [
            "/api/v1/public/currency",
            "/v1/key",
            "/v1/models",
            "/v1/routing",
            "/v1/evaluations/example/runs",
            "/v1/events/example/test",
            "/api/v1/workspaces/{workspace}/routing/{slug}",
            "/api/v1/payments/readiness",
            "/api/v1/admin/payments/epay",
            "/api/v1/admin/currency",
            "/api/v1/session",
            "/api/v1/auth/browser/login",
            "/api/v1/organizations/{organization}/billing/topups",
            "/api/v1/admin/providers",
            "/catalog/v1/models",
            "/payments/stripe/notify",
        ] {
            assert!(!customer_feature(path), "{path}");
        }
    }
    #[test]
    fn credential_maintenance_allows_non_spending_key_setup_while_history_blocks_paid_writes() {
        use axum::http::Method;
        let keys = "/api/v1/workspaces/{workspace}/keys";
        assert!(credential_maintenance(keys, &Method::GET));
        assert!(credential_maintenance(keys, &Method::POST));
        let key = "/api/v1/workspaces/{workspace}/keys/{key}";
        assert!(credential_maintenance(key, &Method::GET));
        assert!(credential_maintenance(key, &Method::PATCH));
        assert!(credential_maintenance(key, &Method::DELETE));
        let rotate = "/api/v1/workspaces/{workspace}/keys/{key}/rotate";
        assert!(credential_maintenance(rotate, &Method::POST));
        for policy in [
            "/api/v1/workspaces/{workspace}/keys/{key}/spending-limit/USD",
            "/api/v1/workspaces/{workspace}/keys/{key}/guardrail",
        ] {
            assert!(credential_maintenance(policy, &Method::PUT));
        }
        // Saved history allows reads and privacy deletion; paid submissions still hit the gate.
        let history = "/api/v1/workspaces/{workspace}/requests/{attempt}/payloads";
        assert!(saved_history(history, &Method::GET));
        assert!(saved_history(history, &Method::DELETE));
        assert!(!saved_history(history, &Method::POST));
        assert!(!saved_history(
            "/api/v1/workspaces/{workspace}/video/intents/{intent}/submit",
            &Method::POST
        ));
        assert!(!saved_history(
            "/api/v1/workspaces/{workspace}/media/operations",
            &Method::POST
        ));
    }
    #[test]
    fn stripe_evidence_digest_covers_every_checkout_and_callback_setting() {
        fn runtime() -> super::super::StripeRuntime {
            super::super::StripeRuntime {
                merchant: "fixture".into(),
                endpoint_secret: "whsec_fixture".into(),
                live_mode: false,
                checkout: Some(super::super::StripeCheckout {
                    client: niu_payments::stripe_transport::Client::new(
                        "sk_test_fixture".into(),
                        false,
                    )
                    .unwrap(),
                    currency: "usd".into(),
                    success_url: "https://example.test/success".into(),
                    cancel_url: "https://example.test/cancel".into(),
                    methods: vec!["card".into()],
                }),
            }
        }
        let original = stripe_configuration_digest(&runtime(), "USD").unwrap();
        assert_eq!(
            original,
            stripe_configuration_digest(&runtime(), "USD").unwrap()
        );
        assert_ne!(
            original,
            stripe_configuration_digest(&runtime(), "CNY").unwrap()
        );
        for field in 0..8 {
            let mut changed = runtime();
            match field {
                0 => changed.merchant = "other".into(),
                1 => changed.endpoint_secret = "whsec_other".into(),
                2 => changed.live_mode = true,
                3 => changed.checkout.as_mut().unwrap().currency = "cny".into(),
                4 => {
                    changed.checkout.as_mut().unwrap().success_url =
                        "https://example.test/new-success".into()
                }
                5 => {
                    changed.checkout.as_mut().unwrap().cancel_url =
                        "https://example.test/new-cancel".into()
                }
                6 => changed
                    .checkout
                    .as_mut()
                    .unwrap()
                    .methods
                    .push("alipay".into()),
                _ => {
                    changed.checkout.as_mut().unwrap().client =
                        niu_payments::stripe_transport::Client::new("sk_test_other".into(), false)
                            .unwrap()
                }
            }
            assert_ne!(
                original,
                stripe_configuration_digest(&changed, "USD").unwrap(),
                "field {field}"
            );
        }
        let mut disabled = runtime();
        disabled.checkout = None;
        assert!(stripe_configuration_digest(&disabled, "USD").is_none());
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn stripe_account_verification_api_is_admin_only_and_does_not_verify_callbacks(
        pool: sqlx::PgPool,
    ) {
        use http_body_util::BodyExt;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };
        use tower::ServiceExt;
        let calls = Arc::new(AtomicUsize::new(0));
        let enabled = Arc::new(AtomicBool::new(true));
        let calls_route = calls.clone();
        let enabled_route = enabled.clone();
        let upstream = axum::Router::new().route("/v1/account", axum::routing::get(move || {
            let calls = calls_route.clone(); let enabled = enabled_route.clone();
            async move { calls.fetch_add(1, Ordering::SeqCst); Json(json!({"id":"acct_fixture","object":"account","charges_enabled":enabled.load(Ordering::SeqCst)})) }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
        let store = niu_storage::Store::from_pool(pool);
        store.configure_platform_currency("USD").await.unwrap();
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store,
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "readiness-fixture-administrator-token".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        state.stripe_payments = Some(Arc::new(super::super::StripeRuntime {
            merchant: "fixture".into(),
            endpoint_secret: "whsec_fixture".into(),
            live_mode: false,
            checkout: Some(super::super::StripeCheckout {
                client: niu_payments::stripe_transport::Client::fixture(
                    "sk_test_fixture".into(),
                    false,
                    &base,
                )
                .unwrap(),
                currency: "usd".into(),
                success_url: "https://example.test/success".into(),
                cancel_url: "https://example.test/cancel".into(),
                methods: vec!["card".into()],
            }),
        }));
        let app = crate::web::router(state.clone());
        let path = "/api/v1/admin/payments/stripe/verification";
        let denied = app
            .clone()
            .oneshot(axum::http::Request::post(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(denied.status(), axum::http::StatusCode::UNAUTHORIZED);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let company = state
            .store
            .create_prepaid_organization("Verification role fixture", "USD")
            .await
            .unwrap();
        let owner = state
            .store
            .create_operator(
                niu_storage::OperatorScope {
                    organization_id: company,
                    project_id: None,
                },
                "Customer owner",
                niu_storage::OperatorRole::Owner,
                3600,
                niu_storage::OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        for method in ["GET", "POST"] {
            let denied = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method(method)
                        .uri(path)
                        .header("authorization", format!("Bearer {}", owner.token))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                denied.status(),
                axum::http::StatusCode::FORBIDDEN,
                "customer ownership is not platform authority"
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        for (method, expected) in [
            (
                "GET",
                json!({"account_verified":false,"callback_verified":false}),
            ),
            ("POST", json!({"result":"account_enabled"})),
            (
                "GET",
                json!({"account_verified":true,"callback_verified":false}),
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method(method)
                        .uri(path)
                        .header(
                            "authorization",
                            "Bearer readiness-fixture-administrator-token",
                        )
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let body: serde_json::Value =
                serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            assert_eq!(body, json!({"data":expected}));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        enabled.store(false, Ordering::SeqCst);
        let response = app
            .oneshot(
                axum::http::Request::post(path)
                    .header(
                        "authorization",
                        "Bearer readiness-fixture-administrator-token",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let digest =
            stripe_configuration_digest(state.stripe_payments.as_ref().unwrap(), "USD").unwrap();
        assert!(
            !state
                .store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        enabled.store(true, Ordering::SeqCst);
        let (shutdown, receiver) = tokio::sync::watch::channel(false);
        let monitor = spawn_account_checks(&state, receiver).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while !state
                .store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        shutdown.send(true).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), monitor)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            3,
            "startup refresh checks once and responds to shutdown"
        );
        server.abort();
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn funded_readiness_is_company_scoped_without_merchant_setup(pool: sqlx::PgPool) {
        use http_body_util::BodyExt;
        use niu_storage::{OperatorAuditActor, OperatorRole, OperatorScope};
        use tower::ServiceExt;
        let store = niu_storage::Store::from_pool(pool);
        store.configure_platform_currency("USD").await.unwrap();
        let funded = store
            .create_prepaid_organization("Funded fixture", "USD")
            .await
            .unwrap();
        let other = store
            .create_prepaid_organization("Unfunded fixture", "USD")
            .await
            .unwrap();
        let workspace = store
            .create_project(funded, "Funded workspace")
            .await
            .unwrap();
        let foreign = store
            .create_project(other, "Other workspace")
            .await
            .unwrap();
        let owner = store
            .create_operator(
                OperatorScope {
                    organization_id: funded,
                    project_id: None,
                },
                "Company owner",
                OperatorRole::Owner,
                3600,
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let key = store
            .issue_key(workspace, "Funded key", &["*".into()], 3600)
            .await
            .unwrap();
        let foreign_key = store
            .issue_key(foreign, "Other key", &["*".into()], 3600)
            .await
            .unwrap();
        let state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "funding-fixture-installation-token".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        assert!(
            !inspect_organization(&state, Some(funded))
                .await
                .unwrap()
                .ready
        );
        let mut internal_state = state.clone();
        internal_state.operating_mode = crate::state::OperatingMode::Internal;
        assert!(
            inspect_organization(&internal_state, Some(other))
                .await
                .unwrap()
                .ready,
            "internal use keeps its separate no-payment bypass"
        );
        assert!(
            !inspect_organization(&state, Some(other))
                .await
                .unwrap()
                .ready,
            "resale remains funding-bound"
        );
        let revision = store
            .configure_customer_balance_policy(funded, "USD", 1_000_000_000, None, 0)
            .await
            .unwrap();
        assert!(
            inspect_organization(&state, Some(funded))
                .await
                .unwrap()
                .ready
        );
        assert!(
            !inspect_organization(&state, Some(other))
                .await
                .unwrap()
                .ready
        );
        store
            .configure_customer_balance_policy(funded, "USD", 0, None, revision)
            .await
            .unwrap();
        assert!(
            !inspect_organization(&state, Some(funded))
                .await
                .unwrap()
                .ready
        );
        store
            .publish_customer_balance_grant(
                funded,
                niu_storage::CustomerBalanceGrantPublication {
                    currency: "USD",
                    amount_nanos: 1_000_000_000,
                    reason: "Isolated evaluation",
                    idempotency_key: uuid::Uuid::new_v4(),
                },
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        assert!(
            inspect_organization(&state, Some(funded))
                .await
                .unwrap()
                .ready
        );
        assert!(
            !store
                .customer_has_funding_arrangement(funded, "CNY")
                .await
                .unwrap()
        );
        assert!(
            !inspect(&state).await.unwrap().ready,
            "funding is not a global bypass"
        );
        let corrected = store
            .publish_customer_balance_grant(
                other,
                niu_storage::CustomerBalanceGrantPublication {
                    currency: "USD",
                    amount_nanos: 1_000_000_000,
                    reason: "Mistaken isolated grant",
                    idempotency_key: uuid::Uuid::new_v4(),
                },
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        assert!(
            inspect_organization(&state, Some(other))
                .await
                .unwrap()
                .ready
        );
        store
            .correct_unused_customer_balance_grant(
                other,
                corrected,
                niu_storage::CustomerBalanceGrantPublication {
                    currency: "USD",
                    amount_nanos: 1_000_000_000,
                    reason: "Remove unused mistaken grant",
                    idempotency_key: uuid::Uuid::new_v4(),
                },
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        assert!(
            !inspect_organization(&state, Some(other))
                .await
                .unwrap()
                .ready,
            "a wholly corrected grant is not a funding arrangement"
        );
        let app = crate::web::router(state.clone());
        // Credential inspection is maintenance, not spending. Installation
        // authority may inspect any workspace's keys without funding, while an
        // ordinary company owner gets the handler's non-disclosure 404 outside
        // its own tenant.
        for (path, token, status) in [
            (
                "/api/v1/admin/configuration".into(),
                owner.token.as_str(),
                403,
            ),
            (
                format!("/api/v1/workspaces/{}/keys", workspace.project_id),
                owner.token.as_str(),
                200,
            ),
            (
                format!("/api/v1/workspaces/{}/keys", foreign.project_id),
                "funding-fixture-installation-token",
                200,
            ),
            (
                format!("/api/v1/workspaces/{}/keys", foreign.project_id),
                owner.token.as_str(),
                404,
            ),
            ("/v1/models".into(), key.token.as_str(), 200),
            ("/v1/models".into(), foreign_key.token.as_str(), 200),
            ("/api/v1/workspaces".into(), owner.token.as_str(), 200),
            (
                format!("/api/v1/payments/readiness?organization={other}"),
                owner.token.as_str(),
                403,
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(&path)
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), status, "{path}");
        }
        // Exempting discovery and maintenance must not turn missing or foreign
        // credentials into an anonymous success.
        for path in [
            "/v1/key".to_owned(),
            "/v1/models".to_owned(),
            format!("/api/v1/workspaces/{}/keys", workspace.project_id),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(&path)
                        .header("authorization", "Bearer invalid-credential-fixture")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                axum::http::StatusCode::UNAUTHORIZED,
                "{path}"
            );
        }
        let configuration = app
            .clone()
            .oneshot(
                Request::get("/api/v1/admin/configuration")
                    .header("authorization", "Bearer funding-fixture-installation-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(configuration.status(), axum::http::StatusCode::OK);
        let configuration: serde_json::Value = serde_json::from_slice(
            &configuration
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        let verification = &configuration["data"]["verification"];
        assert_eq!(verification["currency_configured"], true);
        assert_eq!(verification["gateways"].as_array().unwrap().len(), 3);
        assert!(
            verification["gateways"]
                .as_array()
                .unwrap()
                .iter()
                .all(|g| g["ready"] == false),
            "company funding must not certify payment gateways"
        );
        for (path, token, ready) in [
            (
                "/api/v1/payments/readiness".to_owned(),
                owner.token.as_str(),
                true,
            ),
            (
                format!("/api/v1/payments/readiness?organization={funded}"),
                "funding-fixture-installation-token",
                true,
            ),
            (
                format!("/api/v1/payments/readiness?organization={other}"),
                "funding-fixture-installation-token",
                false,
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(path)
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let body: serde_json::Value =
                serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            assert_eq!(body["data"]["ready"], ready);
        }
        // Authorized workspace setup is configuration, not spend. It remains
        // available before company funding while its handler still enforces
        // scope and write authority; readiness for actual use stays per company.
        for organization in [funded, other] {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/v1/workspaces")
                        .header("authorization", "Bearer funding-fixture-installation-token")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({"name":"Additional workspace","organization_id":organization})
                                .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), 201);
        }
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn payment_callback_verification_requires_original_configuration_and_settlement(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let company = store
            .create_prepaid_organization("Callback evidence fixture", "USD")
            .await
            .unwrap();
        let digest = [8u8; 32];
        let changed = [9u8; 32];
        for legacy in [false, true] {
            let order = store
                .create_customer_topup(
                    company,
                    &niu_storage::TopupInput {
                        currency: "USD",
                        amount_nanos: 2_000_000_000,
                        aggregator: "stripe",
                        merchant: "fixture",
                        payment_method: "card",
                        idempotency_key: uuid::Uuid::new_v4(),
                    },
                )
                .await
                .unwrap();
            assert!(
                store
                    .bind_payment_checkout_verification(order.id, "stripe", &digest)
                    .await
                    .is_err(),
                "unclaimed intents cannot acquire evidence"
            );
            assert!(
                store
                    .claim_customer_topup_creation(company, order.id)
                    .await
                    .unwrap()
            );
            if !legacy {
                store
                    .bind_payment_checkout_verification(order.id, "stripe", &digest)
                    .await
                    .unwrap();
                assert!(
                    store
                        .bind_payment_checkout_verification(order.id, "stripe", &changed)
                        .await
                        .is_err(),
                    "binding is immutable"
                );
            }
            let session = format!("cs_test_{}", order.id.simple());
            store
                .bind_customer_topup_checkout(
                    company,
                    order.id,
                    &session,
                    &format!("https://checkout.stripe.com/c/pay/{session}"),
                )
                .await
                .unwrap();
            assert!(
                store
                    .bind_payment_checkout_verification(order.id, "stripe", &digest)
                    .await
                    .is_err(),
                "saved legacy checkout cannot acquire a new binding"
            );
            store
                .verify_payment_callback(order.id, "stripe", &changed)
                .await
                .unwrap();
            assert!(
                !store
                    .payment_callback_verified("stripe", &changed)
                    .await
                    .unwrap()
            );
            let before: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM payment_callback_verification WHERE order_id=$1",
            )
            .bind(order.id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(before, 0);
            store
                .verify_payment_callback(order.id, "stripe", &digest)
                .await
                .unwrap();
            let unpaid: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM payment_callback_verification WHERE order_id=$1",
            )
            .bind(order.id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(
                unpaid, 0,
                "signature receipt without settlement is insufficient"
            );
            store
                .settle_verified_customer_topup(company, order.id, &session, 2_000_000_000)
                .await
                .unwrap();
            store
                .verify_payment_callback(order.id, "stripe", &changed)
                .await
                .unwrap();
            assert!(
                !store
                    .payment_callback_verified("stripe", &changed)
                    .await
                    .unwrap()
            );
            store
                .verify_payment_callback(order.id, "stripe", &digest)
                .await
                .unwrap();
            let receipt: Option<String> = sqlx::query_scalar(
                "SELECT verified_at::text FROM payment_callback_verification WHERE order_id=$1",
            )
            .bind(order.id)
            .fetch_optional(&pool)
            .await
            .unwrap();
            assert_eq!(receipt.is_some(), !legacy);
            store
                .verify_payment_callback(order.id, "stripe", &digest)
                .await
                .unwrap();
            let replay: Option<String> = sqlx::query_scalar(
                "SELECT verified_at::text FROM payment_callback_verification WHERE order_id=$1",
            )
            .bind(order.id)
            .fetch_optional(&pool)
            .await
            .unwrap();
            assert_eq!(receipt, replay, "replay cannot refresh verification time");
        }
        assert!(
            store
                .payment_callback_verified("stripe", &digest)
                .await
                .unwrap()
        );
        let facts = store.payment_readiness_facts().await.unwrap();
        assert!(facts.callback_verified("stripe", &digest));
        assert!(!facts.callback_verified("stripe", &changed));
        assert!(!facts.callback_verified("epay", &digest));
        assert!(
            !store
                .payment_callback_verified("epay", &digest)
                .await
                .unwrap()
        );
        assert!(
            store
                .payment_callback_verified("mock", &digest)
                .await
                .is_err()
        );
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn native_notification_qualification_requires_both_receipt_and_settlement(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let company = store
            .create_prepaid_organization("Native callback proof", "CNY")
            .await
            .unwrap();
        for receipt_first in [true, false] {
            let digest = if receipt_first {
                [31u8; 32]
            } else {
                [32u8; 32]
            };
            let changed = [33u8; 32];
            let order = store
                .create_customer_topup(
                    company,
                    &niu_storage::TopupInput {
                        currency: "CNY",
                        amount_nanos: 1_000_000_000,
                        aggregator: "zhifux",
                        merchant: "fixture",
                        payment_method: "wxpaynative",
                        idempotency_key: uuid::Uuid::new_v4(),
                    },
                )
                .await
                .unwrap();
            assert!(
                store
                    .claim_customer_topup_creation(company, order.id)
                    .await
                    .unwrap()
            );
            store
                .bind_payment_checkout_verification(order.id, "zhifux", &digest)
                .await
                .unwrap();
            let reference = format!("native{}", order.id.simple());
            store
                .bind_customer_topup_provider(company, order.id, &reference)
                .await
                .unwrap();
            store
                .record_payment_signed_notification(order.id, "zhifux", &changed)
                .await
                .unwrap();
            if receipt_first {
                store
                    .record_payment_signed_notification(order.id, "zhifux", &digest)
                    .await
                    .unwrap();
            }
            assert!(
                !store
                    .payment_callback_verified("zhifux", &digest)
                    .await
                    .unwrap()
            );
            store
                .settle_verified_customer_topup(company, order.id, &reference, 1_000_000_000)
                .await
                .unwrap();
            assert_eq!(
                store
                    .payment_callback_verified("zhifux", &digest)
                    .await
                    .unwrap(),
                receipt_first,
                "settlement without a bound notification is insufficient; committed receipt plus settlement needs no later worker write"
            );
            store
                .record_payment_signed_notification(order.id, "zhifux", &digest)
                .await
                .unwrap();
            store
                .record_payment_signed_notification(order.id, "zhifux", &digest)
                .await
                .unwrap();
            assert!(
                store
                    .payment_callback_verified("zhifux", &digest)
                    .await
                    .unwrap()
            );
            assert!(
                !store
                    .payment_callback_verified("zhifux", &changed)
                    .await
                    .unwrap()
            );
            let facts = store.payment_readiness_facts().await.unwrap();
            assert!(
                facts.callback_verified("zhifux", &digest),
                "signed receipt plus settlement needs no later worker write"
            );
            assert!(!facts.callback_verified("zhifux", &changed));
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM payment_signed_notifications WHERE order_id=$1",
            )
            .bind(order.id)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!(count, 1);
        }
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn payment_verification_is_bound_to_configuration_kind_and_start_order(
        pool: sqlx::PgPool,
    ) {
        let store = niu_storage::Store::from_pool(pool.clone());
        let digest = [1u8; 32];
        assert!(
            !store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        let old = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        let current = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(current, None)
            .await
            .unwrap();
        store
            .finish_payment_verification(old, Some(60))
            .await
            .unwrap();
        assert!(
            !store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap(),
            "late success must not supersede newer failed verification"
        );
        let successful = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(successful, Some(60))
            .await
            .unwrap();
        assert!(
            store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        let outage = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        assert!(
            store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap(),
            "background refresh must not interrupt still-valid evidence"
        );
        store
            .payment_verification_unavailable(outage)
            .await
            .unwrap();
        assert!(
            store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap(),
            "transient unavailability preserves only the original bounded validity"
        );
        assert!(
            store
                .payment_verification_unavailable(outage)
                .await
                .is_err()
        );
        assert!(
            !store
                .payment_verification_valid("stripe", &[2u8; 32], "account")
                .await
                .unwrap()
        );
        assert!(
            !store
                .payment_verification_valid("epay", &digest, "account")
                .await
                .unwrap()
        );
        assert!(
            !store
                .payment_verification_valid("stripe", &digest, "callback")
                .await
                .unwrap()
        );
        assert!(
            store
                .finish_payment_verification(successful, None)
                .await
                .is_err()
        );
        assert!(
            store
                .begin_payment_verification("mock", &digest, "account")
                .await
                .is_err()
        );
        assert!(
            store
                .begin_payment_verification("stripe", &[0u8; 31], "account")
                .await
                .is_err()
        );
        sqlx::query("UPDATE payment_verification_evidence SET completed_at=now()-interval '2 minutes',expires_at=now()-interval '1 minute' WHERE id=$1")
            .bind(successful).execute(&pool).await.unwrap();
        assert!(
            !store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        let pending = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        assert!(
            !store
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        assert!(
            store
                .finish_payment_verification(pending, Some(0))
                .await
                .is_err()
        );
        assert!(
            store
                .finish_payment_verification(pending, Some(2_592_001))
                .await
                .is_err()
        );
        let reopened = niu_storage::Store::from_pool(pool.clone());
        assert!(
            !reopened
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
        store
            .finish_payment_verification(pending, Some(60))
            .await
            .unwrap();
        assert!(
            reopened
                .payment_verification_valid("stripe", &digest, "account")
                .await
                .unwrap()
        );
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn payment_readiness_gates_and_recovers_without_mutating_customer_data(
        pool: sqlx::PgPool,
    ) {
        use std::sync::Arc;
        use tower::ServiceExt;
        let store = niu_storage::Store::from_pool(pool);
        let scope = store.default_prepaid_workspace().await.unwrap();
        let keys = format!("/api/v1/workspaces/{}/keys", scope.project_id);
        let mut state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "readiness-fixture-administrator-token".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        assert_eq!(
            inspect(&state).await.unwrap().reason,
            Some("currency_required")
        );
        store.configure_platform_currency("USD").await.unwrap();
        assert_eq!(
            inspect(&state).await.unwrap().reason,
            Some("payment_setup_required")
        );
        let app = crate::web::router(state.clone());
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(keys.as_str())
                    .header(
                        "authorization",
                        "Bearer readiness-fixture-administrator-token",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // Key listing is credential maintenance, not spending: an unready
        // installation must still let an administrator inspect and rotate keys.
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let response = app
            .oneshot(
                Request::builder()
                    .uri(keys.as_str())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
        let checkout = |currency: &str, methods: Vec<String>| {
            Some(super::super::StripeCheckout {
                client: niu_payments::stripe_transport::Client::new(
                    "sk_test_readiness_fixture_key_1234567890".into(),
                    false,
                )
                .unwrap(),
                currency: currency.into(),
                methods,
                success_url: "https://example.test/success".into(),
                cancel_url: "https://example.test/cancel".into(),
            })
        };
        state.stripe_payments = Some(Arc::new(super::super::StripeRuntime {
            merchant: "ReadinessFixture".into(),
            endpoint_secret: "whsec_fixture_readiness_1234567890".into(),
            live_mode: false,
            checkout: checkout("cny", vec!["card".into()]),
        }));
        assert!(!inspect(&state).await.unwrap().ready);
        Arc::get_mut(state.stripe_payments.as_mut().unwrap())
            .unwrap()
            .checkout = checkout("usd", vec![]);
        assert!(!inspect(&state).await.unwrap().ready);
        Arc::get_mut(state.stripe_payments.as_mut().unwrap())
            .unwrap()
            .checkout = checkout("usd", vec!["card".into()]);
        assert!(
            !inspect(&state).await.unwrap().ready,
            "saved configuration alone cannot qualify"
        );
        let digest =
            stripe_configuration_digest(state.stripe_payments.as_ref().unwrap(), "USD").unwrap();
        let check = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(check, Some(600))
            .await
            .unwrap();
        assert!(
            !inspect(&state).await.unwrap().ready,
            "merchant account alone does not prove callback integration"
        );
        qualify_test_gateway(&state, "USD").await;
        assert!(inspect(&state).await.unwrap().ready);
        let response = crate::web::router(state.clone())
            .oneshot(
                Request::builder()
                    .uri(keys.as_str())
                    .header(
                        "authorization",
                        "Bearer readiness-fixture-administrator-token",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);

        let unavailable = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .payment_verification_unavailable(unavailable)
            .await
            .unwrap();
        assert!(
            inspect(&state).await.unwrap().ready,
            "temporary check outage retains unexpired evidence"
        );
        let rejected = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(rejected, None)
            .await
            .unwrap();
        assert!(
            !inspect(&state).await.unwrap().ready,
            "rejected merchant revokes readiness despite prior successful callback"
        );
        let recovered = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(recovered, Some(600))
            .await
            .unwrap();
        assert!(
            inspect(&state).await.unwrap().ready,
            "recovery reuses only unchanged configuration-bound callback evidence"
        );
        let expiring = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(expiring, Some(1))
            .await
            .unwrap();
        assert!(
            inspect(&state).await.unwrap().ready,
            "fresh positive evidence is authoritative within its interval"
        );
        tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
        assert!(
            !inspect(&state).await.unwrap().ready,
            "expired evidence is never served from a cache or prior readiness"
        );
        let recovered = store
            .begin_payment_verification("stripe", &digest, "account")
            .await
            .unwrap();
        store
            .finish_payment_verification(recovered, Some(600))
            .await
            .unwrap();
        assert!(inspect(&state).await.unwrap().ready);
        Arc::get_mut(state.stripe_payments.as_mut().unwrap())
            .unwrap()
            .endpoint_secret
            .push_str("changed");
        assert!(
            !inspect(&state).await.unwrap().ready,
            "credential changes cannot reuse old qualification"
        );

        // Removing the last configured method must close the same entry again.
        // The public readiness read and administrator recovery route remain reachable.
        state.stripe_payments = None;
        let app = crate::web::router(state);
        for (path, expected) in [
            (keys.as_str(), axum::http::StatusCode::OK),
            ("/api/v1/payments/readiness", axum::http::StatusCode::OK),
            ("/api/v1/admin/payments/epay", axum::http::StatusCode::OK),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(
                            "authorization",
                            "Bearer readiness-fixture-administrator-token",
                        )
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), expected, "{path}");
        }
        // Non-spending workspace setup (creating API keys, reading guardrails/limits)
        // remains available while the installation awaits payment setup or funding,
        // whereas actual model invocation and paid dispatch return 402 Payment Required
        // (non-retryable billing stop rather than a transient 503 outage).
        let create_key = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(keys.as_str())
                    .header(
                        "authorization",
                        "Bearer readiness-fixture-administrator-token",
                    )
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&json!({
                            "name": "Pre-funding onboarding key",
                            "allowed_models": ["*"],
                            "ttl_seconds": 3600
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_key.status(), axum::http::StatusCode::CREATED);
        let created_body: serde_json::Value = serde_json::from_slice(
            &http_body_util::BodyExt::collect(create_key.into_body())
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        let issued_token = created_body["token"].as_str().unwrap();

        for (method, path, auth, body) in [
            (
                "POST",
                "/v1/chat/completions".to_owned(),
                format!("Bearer {issued_token}"),
                Body::from(
                    r#"{"model":"gpt-4o-mini","messages":[{"role":"user","content":"hi"}]}"#,
                ),
            ),
            (
                "POST",
                "/v1/responses".to_owned(),
                format!("Bearer {issued_token}"),
                Body::from(r#"{"model":"gpt-4o-mini","input":"hi"}"#),
            ),
            (
                "POST",
                format!(
                    "/api/v1/workspaces/{}/video/intents/{}/submit",
                    scope.project_id,
                    uuid::Uuid::new_v4()
                ),
                "Bearer readiness-fixture-administrator-token".to_owned(),
                Body::empty(),
            ),
            (
                "POST",
                format!("/api/v1/workspaces/{}/media/operations", scope.project_id),
                "Bearer readiness-fixture-administrator-token".to_owned(),
                Body::empty(),
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(&path)
                        .header("authorization", auth)
                        .header("content-type", "application/json")
                        .body(body)
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                axum::http::StatusCode::PAYMENT_REQUIRED,
                "{method} {path}"
            );
            let err_body: serde_json::Value = serde_json::from_slice(
                &http_body_util::BodyExt::collect(response.into_body())
                    .await
                    .unwrap()
                    .to_bytes(),
            )
            .unwrap();
            assert_eq!(
                err_body["error"]["type"],
                json!("payment_setup_required"),
                "{method} {path}"
            );
            assert_eq!(
                err_body["error"]["code"],
                json!("payment_setup_required"),
                "{method} {path}"
            );
        }

        // GET /v1/credits remains readable and reports low_balance: true, insufficient_funds: true,
        // and service_readiness.ready: false when the organization has $0 available.
        let credits_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/credits")
                    .header("authorization", format!("Bearer {issued_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(credits_res.status(), axum::http::StatusCode::OK);
        let credits_body: serde_json::Value = serde_json::from_slice(
            &http_body_util::BodyExt::collect(credits_res.into_body())
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        assert_eq!(credits_body["service_readiness"]["ready"], json!(false));
        assert_eq!(
            credits_body["service_readiness"]["reason"],
            json!("payment_setup_required")
        );
        let usd_row = credits_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["currency"] == "USD");
        if let Some(row) = usd_row {
            assert_eq!(row["insufficient_funds"], json!(true));
            assert_eq!(row["low_balance"], json!(true));
        }

        // Ensure an explicit zero-balance USD account also reports low_balance: true & insufficient_funds: true,
        // then clears both once credit is granted.
        store
            .configure_customer_balance_policy(scope.organization_id, "USD", 0, None, 0)
            .await
            .unwrap();
        let zero_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/credits")
                    .header("authorization", format!("Bearer {issued_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(zero_res.status(), axum::http::StatusCode::OK);
        let zero_body: serde_json::Value = serde_json::from_slice(
            &http_body_util::BodyExt::collect(zero_res.into_body())
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        assert_eq!(zero_body["service_readiness"]["ready"], json!(false));
        assert_eq!(zero_body["data"][0]["available_nanos"], json!("0"));
        assert_eq!(zero_body["data"][0]["insufficient_funds"], json!(true));
        assert_eq!(zero_body["data"][0]["low_balance"], json!(true));

        store
            .configure_customer_balance_policy(
                scope.organization_id,
                "USD",
                25_000_000_000,
                None,
                1,
            )
            .await
            .unwrap();
        let funded_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/v1/credits")
                    .header("authorization", format!("Bearer {issued_token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(funded_res.status(), axum::http::StatusCode::OK);
        let funded_body: serde_json::Value = serde_json::from_slice(
            &http_body_util::BodyExt::collect(funded_res.into_body())
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        assert_eq!(funded_body["service_readiness"]["ready"], json!(true));
        assert_eq!(funded_body["service_readiness"]["reason"], json!(null));
        assert_eq!(funded_body["data"][0]["insufficient_funds"], json!(false));
        assert_eq!(funded_body["data"][0]["low_balance"], json!(false));
    }

    #[sqlx::test(migrations = "../../crates/storage/migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn admin_customers_report_service_readiness_and_clear_on_funding(pool: sqlx::PgPool) {
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let store = niu_storage::Store::from_pool(pool);
        store.configure_platform_currency("CNY").await.unwrap();
        let blocked_org = store
            .create_prepaid_organization("Tiwater Blocked", "CNY")
            .await
            .unwrap();
        let funded_org = store
            .create_prepaid_organization("Funded Org", "CNY")
            .await
            .unwrap();
        store
            .configure_customer_balance_policy(funded_org, "CNY", 100_000_000_000, None, 0)
            .await
            .unwrap();

        let state = AppState::new(
            toml::from_str("[models]").unwrap(),
            store.clone(),
            crate::state::TokenSet::parse(
                "NIU_ADMIN_TOKENS",
                "readiness-fixture-administrator-token".into(),
            )
            .unwrap(),
            std::collections::HashMap::new(),
        );
        let app = crate::web::router(state);

        let fetch_json = |uri: String| {
            let app = app.clone();
            async move {
                let res = app
                    .oneshot(
                        Request::builder()
                            .uri(&uri)
                            .header(
                                "authorization",
                                "Bearer readiness-fixture-administrator-token",
                            )
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(res.status(), axum::http::StatusCode::OK, "{uri}");
                serde_json::from_slice::<serde_json::Value>(
                    &res.into_body().collect().await.unwrap().to_bytes(),
                )
                .unwrap()
            }
        };

        let list = fetch_json("/api/v1/admin/customers?limit=50".into()).await;
        assert_eq!(
            list["readiness_summary"]["online_checkout_ready"],
            json!(false)
        );
        assert_eq!(
            list["readiness_summary"]["currency_configured"],
            json!(true)
        );
        assert!(
            list["readiness_summary"]["blocked_customer_count"]
                .as_i64()
                .unwrap()
                >= 1
        );

        let blocked_only =
            fetch_json("/api/v1/admin/customers?readiness=blocked&limit=50".into()).await;
        let blocked_ids: Vec<&str> = blocked_only["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["organization_id"].as_str())
            .collect();
        assert!(blocked_ids.contains(&blocked_org.to_string().as_str()));
        assert!(!blocked_ids.contains(&funded_org.to_string().as_str()));

        let detail_before = fetch_json(format!("/api/v1/admin/customers/{blocked_org}")).await;
        assert_eq!(
            detail_before["data"]["service_readiness"]["ready"],
            json!(false)
        );
        assert_eq!(
            detail_before["data"]["service_readiness"]["reason"],
            json!("payment_setup_required")
        );

        // Arrange funding via credit policy and confirm readiness flips to ready immediately.
        store
            .configure_customer_balance_policy(blocked_org, "CNY", 50_000_000_000, None, 0)
            .await
            .unwrap();

        let detail_after = fetch_json(format!("/api/v1/admin/customers/{blocked_org}")).await;
        assert_eq!(
            detail_after["data"]["service_readiness"]["ready"],
            json!(true)
        );
        assert_eq!(
            detail_after["data"]["service_readiness"]["reason"],
            json!(null)
        );
        assert_eq!(
            detail_after["data"]["service_readiness"]["has_funding_arrangement"],
            json!(true)
        );

        let blocked_after =
            fetch_json("/api/v1/admin/customers?readiness=blocked&limit=50".into()).await;
        let blocked_ids_after: Vec<&str> = blocked_after["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["organization_id"].as_str())
            .collect();
        assert!(!blocked_ids_after.contains(&blocked_org.to_string().as_str()));
    }
}
