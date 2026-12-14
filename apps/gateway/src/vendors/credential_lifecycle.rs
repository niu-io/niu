//! Preset credential onboarding, verify-then-swap replacement, pause impact &
//! explicit pause/resume lifecycle, startup/on-demand safe legacy backfill,
//! and crash-recoverable background retry worker (signed design A1 + D1 + E1).
//!
//! Security & durability invariants:
//! - Presets are resolved server-side exclusively from `adapters::find(preset)`.
//!   Client payloads never supply endpoints, adapters, names, imports, or prices.
//! - Duplicate detection compares the complete normalized credential under a
//!   server-side HMAC-SHA256 equality key scoped to `(access_scope, owner,
//!   canonical_endpoint)` BEFORE any upstream request or side-effecting write.
//! - Verification requires positive adapter-specific authenticated proof:
//!   - Never falls back from private auth endpoints (e.g. OpenRouter `/key`) to
//!     public catalogs (`/models`).
//!   - Never treats empty 2xx bodies, transport read failures, or arbitrary JSON
//!     as verified.
//!   - Parses provider business errors embedded inside HTTP 200 / 400 / 401 / 403
//!     envelopes and distinguishes invalid credentials from scope limits, region/IP
//!     restrictions, account/quota exhaustion, and temporary WAF/rate restrictions.
//!   - Replacement and resume prove the candidate key can serve the existing active
//!     upstream models (and non-disabled / non-exhausted key status where reported)
//!     before switching live traffic.
//! - Plaintext credentials and raw upstream error bodies are never persisted in
//!   `detail` / `last_error`, logged, or returned in HTTP responses.
use super::crypto::CredentialCipher;
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;
use uuid::Uuid;

const VERIFY_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_VERIFY_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TARGETED_MODEL_CHECKS: usize = 10;
const JOB_LEASE_SECONDS: i64 = 60;
const WORKER_POLL_INTERVAL: Duration = Duration::from_secs(5);
const SENTINEL_INVALID_BEARER: &str = "niu-unauthenticated-probe-invalid-token";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetConnectInput {
    pub api_key: String,
    #[serde(default)]
    pub provider_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplaceKeyInput {
    pub api_key: String,
    pub expected_revision: i64,
    #[serde(default)]
    pub require_incident_active: bool,
    #[serde(default)]
    pub incident_reference: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionInput {
    pub expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseKeyInput {
    pub expected_revision: i64,
    #[serde(default)]
    pub allow_interruption: Option<bool>,
    #[serde(default)]
    pub confirmed_interrupted_models: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VerifyOutcome {
    Verified,
    DefinitiveRejection {
        code: &'static str,
        message: &'static str,
    },
    TransientError {
        code: &'static str,
        message: &'static str,
        retry_after_seconds: i64,
    },
    /// A billable execution probe was sent (`may_have_executed`), hit a
    /// timeout/transport/2xx-ambiguous/DB-evidence-write failure, or reached
    /// the per-job verification spend cap. MUST NOT blindly resend or switch
    /// live traffic!
    UncertainExecution {
        code: &'static str,
        message: &'static str,
    },
    /// Current per-turn batch of model execution probes succeeded; more active
    /// models remain and should continue in the next background batch without
    /// losing verified progress or consuming failure retries.
    BatchContinue,
    /// Lease or vendor/route/qualification revision changed mid-verification.
    StaleOrSuperseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerificationProfile {
    OpenRouter,
    DeepSeek,
    Gemini,
    Anthropic,
    TypeSafe,
    AuthenticatedModels,
    ModelsRequiresAuthProbe,
}

enum BodyReadError {
    Transport,
    TooLarge,
}

enum JsonProbeResponse {
    Ok {
        json: Value,
    },
    HttpError {
        status: reqwest::StatusCode,
        is_waf_challenge: bool,
        retry_after: Option<i64>,
        body: Vec<u8>,
    },
    Outcome(VerifyOutcome),
}

fn idempotency_key_header(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(raw) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .map_err(|_| ApiError::invalid_request("Idempotency-Key header must be valid ASCII"))?
        .trim();
    if text.is_empty() || text.len() > 128 || text.chars().any(char::is_control) {
        return Err(ApiError::invalid_request(
            "Idempotency-Key header must be 1 to 128 printable characters",
        ));
    }
    Ok(Some(text.to_owned()))
}

fn backoff_seconds_for_attempt(attempt: i32) -> i64 {
    match attempt {
        ..=1 => 60,
        2 => 120,
        3 => 300,
        _ => 900,
    }
}

fn parse_retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<i64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .map(|s| s.clamp(15, 900))
}

fn effective_preset_endpoint(state: &AppState, preset_id: &str, default_api_base: &str) -> String {
    #[cfg(test)]
    if let Some(overridden) = state.preset_endpoint_overrides.get(preset_id) {
        return overridden.clone();
    }
    let _ = (state, preset_id);
    default_api_base.to_owned()
}

fn resolve_actor_and_scope(
    auth: &crate::state::AdminAuthorization,
    operating_mode: crate::state::OperatingMode,
    default_org_id: Option<Uuid>,
) -> (
    niu_storage::OperatorAuditActor,
    niu_storage::VendorAccessScope,
    Option<Uuid>,
) {
    let actor = match auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    };
    match operating_mode {
        crate::state::OperatingMode::Resale => {
            (actor, niu_storage::VendorAccessScope::Commercial, None)
        }
        crate::state::OperatingMode::Internal => {
            let owner = match auth {
                crate::state::AdminAuthorization::Operator(op) => Some(op.scope.organization_id),
                crate::state::AdminAuthorization::Installation => default_org_id,
            };
            (actor, niu_storage::VendorAccessScope::Internal, owner)
        }
    }
}

fn request_scope_key(
    access_scope: niu_storage::VendorAccessScope,
    personal_owner: Option<Uuid>,
    subject: &str,
) -> String {
    let owner = personal_owner
        .map(|id| id.to_string())
        .unwrap_or_else(|| "shared".to_owned());
    format!("{}:{}:{subject}", access_scope.as_str(), owner)
}

fn worker_lease_owner(prefix: &str) -> String {
    format!("{prefix}:{}", Uuid::new_v4())
}

fn select_verification_profile(
    integration_type: &str,
    protocol: &str,
    api_base: &str,
) -> VerificationProfile {
    let host = url::Url::parse(api_base)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    if integration_type == "openrouter" || protocol == "openrouter" || host == "openrouter.ai" {
        return VerificationProfile::OpenRouter;
    }
    if integration_type == "deepseek" || host == "api.deepseek.com" {
        return VerificationProfile::DeepSeek;
    }
    if protocol == "gemini" || integration_type == "google" {
        return VerificationProfile::Gemini;
    }
    if protocol == "anthropic" || integration_type == "anthropic" {
        return VerificationProfile::Anthropic;
    }
    if integration_type == "typesafe"
        || host == "api.typesafe.ai"
        || crate::typesafe::matches(api_base)
    {
        return VerificationProfile::TypeSafe;
    }
    if matches!(
        integration_type,
        "openai"
            | "babelark"
            | "fastrouter"
            | "qwen"
            | "glm"
            | "volcengine"
            | "minimax"
            | "minimax-cn"
    ) {
        return VerificationProfile::AuthenticatedModels;
    }
    // `qiniu`, custom proxies, and any unrecognized integration must prove that
    // `/models` actually rejects an invalid token before 200 OK counts as proof.
    VerificationProfile::ModelsRequiresAuthProbe
}

/// Safely backfill missing masked hints and scoped equality fingerprints for
/// legacy saved credentials on startup without altering routing revisions.
pub(crate) async fn backfill_all_credentials(
    store: &niu_storage::Store,
    cipher: Option<&CredentialCipher>,
) {
    let Some(cipher) = cipher else {
        return;
    };
    let mut after = None;
    loop {
        let records = match store.vendor_credential_backfill_page(after).await {
            Ok(page) => page,
            Err(_) => {
                tracing::warn!("Could not read vendor credential backfill page");
                return;
            }
        };
        if records.is_empty() {
            break;
        }
        for record in records {
            after = Some(record.id);
            let Ok(secret) = cipher.open(record.id, &record.credential_ciphertext) else {
                continue;
            };
            let Ok(normalized) = CredentialCipher::normalize_api_key(&secret) else {
                continue;
            };
            let hint = CredentialCipher::safe_credential_hint(normalized);
            let fp = cipher.credential_equality_token(
                record.access_scope,
                record.personal_organization_id,
                &record.api_base,
                normalized,
            );
            if store
                .apply_vendor_credential_backfill(record.id, hint.as_deref(), &fp)
                .await
                .is_err()
            {
                tracing::warn!(vendor_id = %record.id, "Failed to backfill vendor credential metadata");
            }
        }
    }
}

/// On-demand backfill of legacy credentials targeting one canonical endpoint
/// before any duplicate comparison runs.
pub(crate) async fn backfill_endpoint_credentials(
    state: &AppState,
    api_base: &str,
) -> Result<(), ApiError> {
    let Some(cipher) = state.vendor_cipher.as_deref() else {
        return Ok(());
    };
    let records = state
        .store
        .vendor_credential_backfill_for_endpoint(api_base)
        .await
        .map_err(ApiError::from_store)?;
    for record in records {
        let Ok(secret) = cipher.open(record.id, &record.credential_ciphertext) else {
            continue;
        };
        let Ok(normalized) = CredentialCipher::normalize_api_key(&secret) else {
            continue;
        };
        let hint = CredentialCipher::safe_credential_hint(normalized);
        let fp = cipher.credential_equality_token(
            record.access_scope,
            record.personal_organization_id,
            &record.api_base,
            normalized,
        );
        state
            .store
            .apply_vendor_credential_backfill(record.id, hint.as_deref(), &fp)
            .await
            .map_err(ApiError::from_store)?;
    }
    Ok(())
}

async fn read_bounded_body(mut response: reqwest::Response) -> Result<Vec<u8>, BodyReadError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| BodyReadError::Transport)?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_VERIFY_RESPONSE_BYTES {
            return Err(BodyReadError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn looks_like_waf_or_html(headers: &reqwest::header::HeaderMap, body: &[u8]) -> bool {
    if headers.contains_key("cf-mitigated") {
        return true;
    }
    let content_type_html = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"));
    let snippet = String::from_utf8_lossy(&body[..body.len().min(512)]).to_ascii_lowercase();
    let trimmed = snippet.trim_start();
    content_type_html
        || trimmed.starts_with("<!doctype html")
        || trimmed.starts_with("<html")
        || snippet.contains("just a moment")
        || snippet.contains("attention required")
        || snippet.contains("cloudflare")
}

fn push_error_signal(v: &Value, numeric_code: &mut Option<i64>, tokens: &mut Vec<String>) {
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            tokens.push(trimmed.to_ascii_lowercase());
        }
    } else if let Some(n) = v.as_i64()
        && numeric_code.is_none()
    {
        *numeric_code = Some(n);
    }
}

/// Extract normalized lowercase error tokens from standard OpenAI, Anthropic,
/// Gemini, FastAPI (`detail`), MiniMax (`base_resp`), and aggregator envelopes.
/// Used strictly in-memory for classification — never returned or stored.
fn extract_business_error_signals(json: &Value) -> Option<(Option<i64>, Vec<String>)> {
    let obj = json.as_object()?;
    let mut numeric_code: Option<i64> = None;
    let mut tokens: Vec<String> = Vec::new();

    if let Some(err) = obj.get("error").filter(|v| !v.is_null()) {
        if let Some(err_obj) = err.as_object() {
            for key in ["code", "type", "status", "error_type", "reason", "message"] {
                if let Some(v) = err_obj.get(key) {
                    push_error_signal(v, &mut numeric_code, &mut tokens);
                }
            }
            if let Some(details) = err_obj.get("details").and_then(Value::as_array) {
                for detail in details {
                    if let Some(d_obj) = detail.as_object() {
                        for key in ["reason", "domain", "message"] {
                            if let Some(v) = d_obj.get(key) {
                                push_error_signal(v, &mut numeric_code, &mut tokens);
                            }
                        }
                    }
                }
            }
        } else {
            push_error_signal(err, &mut numeric_code, &mut tokens);
        }
        return Some((numeric_code, tokens));
    }

    if let Some(base_resp) = obj.get("base_resp").and_then(Value::as_object)
        && let Some(status_code) = base_resp.get("status_code").and_then(Value::as_i64)
        && status_code != 0
    {
        numeric_code = Some(status_code);
        if let Some(msg) = base_resp.get("status_msg") {
            push_error_signal(msg, &mut numeric_code, &mut tokens);
        }
        return Some((numeric_code, tokens));
    }

    if let Some(detail) = obj.get("detail").filter(|v| !v.is_null())
        && obj.get("data").is_none()
        && obj.get("models").is_none()
    {
        if let Some(d_obj) = detail.as_object() {
            for key in ["error_type", "code", "type", "message"] {
                if let Some(v) = d_obj.get(key) {
                    push_error_signal(v, &mut numeric_code, &mut tokens);
                }
            }
        } else {
            push_error_signal(detail, &mut numeric_code, &mut tokens);
        }
        if !tokens.is_empty() || numeric_code.is_some() {
            return Some((numeric_code, tokens));
        }
    }

    if obj.get("success") == Some(&Value::Bool(false)) {
        for key in ["code", "type", "message", "msg"] {
            if let Some(v) = obj.get(key) {
                push_error_signal(v, &mut numeric_code, &mut tokens);
            }
        }
        return Some((numeric_code, tokens));
    }

    if let Some(code) = obj.get("code").and_then(Value::as_i64)
        && code != 0
        && code != 200
    {
        numeric_code = Some(code);
        for key in ["type", "message", "msg"] {
            if let Some(v) = obj.get(key) {
                push_error_signal(v, &mut numeric_code, &mut tokens);
            }
        }
        return Some((numeric_code, tokens));
    }

    None
}

fn any_signal_contains(signals: &[String], needles: &[&str]) -> bool {
    signals
        .iter()
        .any(|s| needles.iter().any(|needle| s.contains(needle)))
}

fn classify_error_signals(
    http_status: reqwest::StatusCode,
    numeric_code: Option<i64>,
    signals: &[String],
    retry_after: Option<i64>,
    attempt: i32,
) -> VerifyOutcome {
    let default_backoff = retry_after.unwrap_or_else(|| backoff_seconds_for_attempt(attempt));

    // 1. Account / quota / credit exhaustion or disabled key (must precede generic 429
    //    because Google AI Studio limit:0 and OpenAI insufficient_quota return HTTP 429/402!).
    if http_status.as_u16() == 402
        || numeric_code == Some(402)
        || any_signal_contains(
            signals,
            &[
                "account_deactivated",
                "account_suspended",
                "key_disabled",
                "api key disabled",
                "insufficient_quota",
                "insufficient_balance",
                "insufficient_credits",
                "exceeded your current quota",
                "limit: 0",
                "billing_not_active",
                "credit balance is too low",
                "out of credits",
                "quota exceeded",
                "余额不足",
            ],
        )
    {
        return VerifyOutcome::DefinitiveRejection {
            code: "credential_quota_or_account_blocked",
            message: "The provider account or key is disabled or lacks available credit/quota to serve traffic; existing service is unchanged.",
        };
    }

    // 2. Temporary rate limit / overload / throttling (never blame the key).
    if http_status.as_u16() == 429
        || numeric_code == Some(429)
        || numeric_code == Some(1002)
        || any_signal_contains(
            signals,
            &[
                "rate_limit",
                "rate limit",
                "too_many_requests",
                "too many requests",
                "throttl",
                "overloaded",
                "temporarily unavailable",
                "try again later",
            ],
        )
    {
        return VerifyOutcome::TransientError {
            code: "upstream_rate_limited",
            message: "Upstream temporarily rate-limited verification. Automatic retry has been scheduled.",
            retry_after_seconds: default_backoff,
        };
    }

    // 3. Region / country / geo / IP / legal (HTTP 451) restriction (distinct from invalid key).
    if http_status.as_u16() == 451
        || any_signal_contains(
            signals,
            &[
                "unsupported_country_region_territory",
                "not available in your country",
                "not available in your region",
                "region not supported",
                "country not supported",
                "geo_restricted",
                "geo-restricted",
                "ip_not_allowed",
                "ip whitelist",
                "ip address not allowed",
                "access from this region",
                "unavailable for legal reasons",
            ],
        )
    {
        return VerifyOutcome::DefinitiveRejection {
            code: "region_or_access_restricted",
            message: "Provider access is restricted in the current deployment region or network policy. This does not indicate an invalid API key; existing service is unchanged.",
        };
    }

    // 4. Scope / model permission restriction (key may be valid but lacks required rights).
    if any_signal_contains(
        signals,
        &[
            "insufficient_permissions",
            "missing scopes",
            "missing_scope",
            "scope",
            "model_not_allowed",
            "not allowed to access",
            "does not have access to",
            "model_not_found",
        ],
    ) {
        return VerifyOutcome::DefinitiveRejection {
            code: "credential_scope_insufficient",
            message: "This API key lacks the required permissions or model access scope; existing service is unchanged.",
        };
    }

    // 5. Explicit authentication / invalid-key rejection.
    let explicit_auth_error = matches!(numeric_code, Some(401 | 1001 | 1004))
        || any_signal_contains(
            signals,
            &[
                "api_key_invalid",
                "invalid_api_key",
                "auth_api_key_invalid",
                "authentication_error",
                "authorized_error",
                "authenticationerror",
                "authentication fails",
                "authentication failed",
                "unauthenticated",
                "invalid token",
                "invalid_token",
                "user not found",
                "api key not valid",
                "invalid api key",
                "incorrect api key",
                "invalid x-api-key",
                "login fail",
                "no auth credentials",
                "no cookie auth credentials",
                "must supply an api key",
                "未提供令牌",
                "无效的令牌",
                "身份验证",
            ],
        );

    if explicit_auth_error || http_status.as_u16() == 401 {
        return VerifyOutcome::DefinitiveRejection {
            code: "credential_rejected",
            message: "The provider rejected this API key.",
        };
    }

    // 6. HTTP 403 without explicit key-invalid/region/scope evidence: fail closed
    //    as transient/unconfirmed rather than falsely blaming the key string.
    if http_status.as_u16() == 403 {
        return VerifyOutcome::TransientError {
            code: "upstream_forbidden_unconfirmed",
            message: "Upstream returned an access restriction that could not be confirmed as an invalid key; existing service is unchanged and automatic retry has been scheduled.",
            retry_after_seconds: default_backoff,
        };
    }

    // 7. Other HTTP 5xx / 408 / unclassified 400 / embedded error -> transient.
    VerifyOutcome::TransientError {
        code: if http_status.is_server_error() || http_status.as_u16() == 408 {
            "upstream_unavailable"
        } else {
            "upstream_verification_error"
        },
        message: "Upstream could not confirm credential validity right now. Automatic retry has been scheduled.",
        retry_after_seconds: default_backoff,
    }
}

fn build_probe_request(
    client: &reqwest::Client,
    method: reqwest::Method,
    protocol: &str,
    url: &str,
    api_key: &str,
    query: &[(&str, &str)],
    json_body: Option<&Value>,
) -> reqwest::RequestBuilder {
    let mut req = client
        .request(method, url)
        .header(reqwest::header::ACCEPT, "application/json");
    if !query.is_empty() {
        req = req.query(query);
    }
    if let Some(body) = json_body {
        req = req.json(body);
    }
    match protocol {
        "gemini" => req.header("x-goog-api-key", api_key),
        "anthropic" => req
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01"),
        _ => req.bearer_auth(api_key),
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_json_request(
    state: &AppState,
    method: reqwest::Method,
    protocol: &str,
    url: &str,
    api_key: &str,
    query: &[(&str, &str)],
    json_body: Option<&Value>,
    attempt: i32,
) -> JsonProbeResponse {
    let client = match crate::upstream::configured_client_for_endpoint(state, url, VERIFY_TIMEOUT)
        .await
    {
        Ok(client) => client,
        Err(crate::upstream::EndpointError::PrivateAddress) => {
            return JsonProbeResponse::Outcome(VerifyOutcome::DefinitiveRejection {
                code: "endpoint_blocked",
                message: "This endpoint destination is not permitted by gateway security policy.",
            });
        }
        Err(crate::upstream::EndpointError::InvalidUrl) => {
            return JsonProbeResponse::Outcome(VerifyOutcome::DefinitiveRejection {
                code: "endpoint_invalid",
                message: "The provider endpoint URL is invalid.",
            });
        }
        Err(_) => {
            return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
                code: "upstream_unreachable",
                message: "Upstream verification could not connect. Automatic retry has been scheduled.",
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            });
        }
    };

    let response = match build_probe_request(
        &client, method, protocol, url, api_key, query, json_body,
    )
    .send()
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            let (code, message) = if err.is_timeout() {
                (
                    "upstream_timeout",
                    "Upstream verification timed out. Automatic retry has been scheduled.",
                )
            } else {
                (
                    "upstream_unreachable",
                    "Upstream verification could not be reached. Automatic retry has been scheduled.",
                )
            };
            return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
                code,
                message,
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            });
        }
    };

    let status = response.status();
    let retry_after = parse_retry_after_header(response.headers());
    let resp_headers = response.headers().clone();

    let body = match read_bounded_body(response).await {
        Ok(bytes) => bytes,
        Err(BodyReadError::TooLarge) => {
            return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
                code: "upstream_response_too_large",
                message: "Upstream verification response exceeded the safety size limit. Automatic retry has been scheduled.",
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            });
        }
        Err(BodyReadError::Transport) => {
            return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
                code: "upstream_transport_error",
                message: "Upstream verification response was interrupted before completion. Automatic retry has been scheduled.",
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            });
        }
    };

    let is_waf = looks_like_waf_or_html(&resp_headers, &body);

    if !status.is_success() {
        return JsonProbeResponse::HttpError {
            status,
            is_waf_challenge: is_waf,
            retry_after,
            body,
        };
    }

    if body.is_empty() || is_waf {
        return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
            code: "upstream_unexpected_response",
            message: "Upstream returned an empty or non-API response during verification. Automatic retry has been scheduled.",
            retry_after_seconds: backoff_seconds_for_attempt(attempt),
        });
    }

    let Ok(json) = serde_json::from_slice::<Value>(&body) else {
        return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
            code: "upstream_unexpected_response",
            message: "Upstream returned an unreadable response during verification. Automatic retry has been scheduled.",
            retry_after_seconds: backoff_seconds_for_attempt(attempt),
        });
    };

    if !json.is_object() {
        return JsonProbeResponse::Outcome(VerifyOutcome::TransientError {
            code: "upstream_unexpected_response",
            message: "Upstream returned an unexpected payload during verification. Automatic retry has been scheduled.",
            retry_after_seconds: backoff_seconds_for_attempt(attempt),
        });
    }

    if let Some((num_code, signals)) = extract_business_error_signals(&json) {
        return JsonProbeResponse::Outcome(classify_error_signals(
            status,
            num_code,
            &signals,
            retry_after,
            attempt,
        ));
    }

    JsonProbeResponse::Ok { json }
}

async fn execute_json_probe(
    state: &AppState,
    protocol: &str,
    url: &str,
    api_key: &str,
    query: &[(&str, &str)],
    attempt: i32,
) -> JsonProbeResponse {
    execute_json_request(
        state,
        reqwest::Method::GET,
        protocol,
        url,
        api_key,
        query,
        None,
        attempt,
    )
    .await
}

/// Extract reported `(prompt_tokens, completion_tokens)` from a billable
/// execution probe response. Reuses Gemini `parse_usage_metadata` so
/// `thoughtsTokenCount` and `toolUsePromptTokenCount` are never dropped, and
/// returns `None` when usage is absent rather than fabricating `0`.
fn extract_probe_token_usage(json: &Value) -> Option<(i64, i64)> {
    if let Some(meta) = json.get("usageMetadata") {
        let snapshot = crate::streaming::parse_usage_metadata(meta, false);
        if let Some((input, output)) = snapshot.usage {
            let prompt = i64::try_from(input).ok()?;
            let completion = i64::try_from(output).ok()?;
            return Some((prompt, completion));
        }
        // Fallback when upstream omits `totalTokenCount` but explicitly reports
        // prompt/candidate/thought counts (still never turns missing usage into 0).
        if let Some(obj) = meta.as_object() {
            let prompt = obj.get("promptTokenCount").and_then(Value::as_i64)?;
            if prompt < 0 {
                return None;
            }
            let tool_use = obj
                .get("toolUsePromptTokenCount")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            let candidates = obj
                .get("candidatesTokenCount")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            let thoughts = obj
                .get("thoughtsTokenCount")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            return Some((
                prompt.saturating_add(tool_use),
                candidates.saturating_add(thoughts),
            ));
        }
        return None;
    }
    if let Some(usage) = json.get("usage").and_then(Value::as_object) {
        let prompt = usage
            .get("prompt_tokens")
            .or_else(|| usage.get("input_tokens"))
            .and_then(Value::as_i64)?;
        if prompt < 0 {
            return None;
        }
        let completion = usage
            .get("completion_tokens")
            .or_else(|| usage.get("output_tokens"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if completion < 0 {
            return None;
        }
        return Some((prompt, completion));
    }
    None
}

enum BillableProbeDispatch {
    Verified {
        http_status: i32,
        usage: Option<(i64, i64)>,
    },
    /// Deterministic pre-execution parameter rejection (`max_tokens` -> `max_completion_tokens`).
    RetryWithMaxCompletionTokens { http_status: i32 },
    ConfirmedNotExecuted {
        http_status: Option<i32>,
        code: &'static str,
        message: &'static str,
        retry_after_seconds: i64,
    },
    ConfirmedRejected {
        http_status: Option<i32>,
        code: &'static str,
        message: &'static str,
    },
    MayHaveExecuted {
        http_status: Option<i32>,
        code: &'static str,
        message: &'static str,
    },
}

fn check_typesafe_decision_proof(
    expected_model: &str,
    verified_binding: Option<&str>,
    json: &Value,
) -> Option<String> {
    let resp_model = json
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let expected = expected_model.trim();
    if expected.is_empty() {
        return None;
    }
    let model_matches = match verified_binding.map(str::trim).filter(|s| !s.is_empty()) {
        // When G1 already recorded the concrete executed model bound to this alias,
        // require exact match to that verified binding to prevent silent version drift.
        Some(bound) => resp_model.eq_ignore_ascii_case(bound),
        None => resp_model.eq_ignore_ascii_case(expected),
    };
    if !model_matches {
        return None;
    }

    let answer = json
        .get("answers")
        .and_then(Value::as_object)
        .and_then(|answers| answers.get("ready"))
        .and_then(Value::as_object)?;
    // Per https://docs.typesafe.ai/api/system-one, `answers.<name>.type` is required
    // and must match the requested question primitive (`"noul"`).
    if !answer
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("noul"))
    {
        return None;
    }
    let has_valid_noul = answer
        .get("noul")
        .and_then(Value::as_f64)
        .is_some_and(|v| v.is_finite() && (0.0..=1.0).contains(&v));
    if !has_valid_noul {
        return None;
    }

    // Per https://docs.typesafe.ai/api/system-one, both `usage.input_tokens` and
    // `usage.output_tokens` are required non-negative integers.
    let usage = json.get("usage").and_then(Value::as_object)?;
    let input_tokens = usage.get("input_tokens").and_then(Value::as_i64)?;
    let output_tokens = usage.get("output_tokens").and_then(Value::as_i64)?;
    (input_tokens >= 0 && output_tokens >= 0).then(|| resp_model.to_owned())
}

fn check_execution_proof(
    probe_kind: &str,
    protocol: &str,
    expected_model: &str,
    verified_binding: Option<&str>,
    json: &Value,
) -> bool {
    if protocol == "gemini" {
        return if probe_kind == "embeddings" {
            json.get("embedding").is_some_and(Value::is_object)
        } else {
            json.get("candidates")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty())
        };
    }
    if protocol == "anthropic" {
        return json
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty());
    }
    match probe_kind {
        "decision" => check_typesafe_decision_proof(expected_model, verified_binding, json).is_some(),
        "embeddings" => json
            .get("data")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty()),
        _ => json
            .get("choices")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty()),
    }
}

/// Dispatch one billable execution probe AFTER `provider_credential_job_probes`
/// has already committed `'may_have_executed'` to PostgreSQL. Strictly separates
/// confirmed pre-execution failures (`is_connect`, 400/401/403/404/422/429/451)
/// from uncertain post-dispatch outcomes (ALL HTTP 5xx, 408, timeout, mid-stream
/// drop, and 2xx empty/unreadable/proof-less payloads) so a paid call without
/// positive proof of non-execution is NEVER auto-resent.
#[allow(clippy::too_many_arguments)]
async fn dispatch_billable_probe_http(
    client: &reqwest::Client,
    protocol: &str,
    probe_kind: &str,
    expected_model: &str,
    verified_binding: Option<&str>,
    allow_max_completion_fallback: bool,
    url: &str,
    api_key: &str,
    payload: &Value,
    attempt: i32,
) -> BillableProbeDispatch {
    let response = match build_probe_request(
        client,
        reqwest::Method::POST,
        protocol,
        url,
        api_key,
        &[],
        Some(payload),
    )
    .send()
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            if err.is_connect() {
                return BillableProbeDispatch::ConfirmedNotExecuted {
                    http_status: None,
                    code: "upstream_unreachable",
                    message: "Upstream verification could not connect before sending the model check. Automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            }
            return BillableProbeDispatch::MayHaveExecuted {
                http_status: None,
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: "A model verification call timed out or disconnected after sending; existing service remains active and no duplicate check was sent.",
            };
        }
    };

    let status = response.status();
    let status_code = i32::from(status.as_u16());
    let retry_after = parse_retry_after_header(response.headers());
    let resp_headers = response.headers().clone();

    let body = match read_bounded_body(response).await {
        Ok(bytes) => bytes,
        Err(BodyReadError::TooLarge | BodyReadError::Transport) => {
            return BillableProbeDispatch::MayHaveExecuted {
                http_status: Some(status_code),
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: "A model verification response was interrupted after sending; existing service remains active and no duplicate check was sent.",
            };
        }
    };

    let is_waf = looks_like_waf_or_html(&resp_headers, &body);

    if !status.is_success() {
        if allow_max_completion_fallback && status == reqwest::StatusCode::BAD_REQUEST {
            let text = String::from_utf8_lossy(&body).to_ascii_lowercase();
            if text.contains("max_completion_tokens") {
                return BillableProbeDispatch::RetryWithMaxCompletionTokens {
                    http_status: status_code,
                };
            }
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return BillableProbeDispatch::ConfirmedRejected {
                http_status: Some(status_code),
                code: "credential_scope_insufficient",
                message: "The candidate key cannot invoke all active models currently served by this connection; existing key remains active.",
            };
        }
        // Any HTTP 5xx (500, 502, 503, 504, ...) or 408 Request Timeout after
        // transmitting a billable probe does NOT prove non-execution upstream:
        // keep `'may_have_executed'`, preserve current service, and reconcile
        // instead of ever auto-resending a potentially billed request.
        if status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT {
            return BillableProbeDispatch::MayHaveExecuted {
                http_status: Some(status_code),
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: "Upstream returned a server or timeout error after a model verification call was sent; existing service state is unchanged and no duplicate check was sent.",
            };
        }
        return match classify_http_error(status, is_waf, retry_after, &body, attempt) {
            VerifyOutcome::DefinitiveRejection { code, message } => {
                BillableProbeDispatch::ConfirmedRejected {
                    http_status: Some(status_code),
                    code,
                    message,
                }
            }
            VerifyOutcome::TransientError {
                code,
                message,
                retry_after_seconds,
            } if matches!(status.as_u16(), 400 | 403 | 422 | 429) => {
                BillableProbeDispatch::ConfirmedNotExecuted {
                    http_status: Some(status_code),
                    code,
                    message,
                    retry_after_seconds,
                }
            }
            _ => BillableProbeDispatch::MayHaveExecuted {
                http_status: Some(status_code),
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: "Model verification returned an unconfirmed status after sending; existing service state is unchanged and no duplicate check was sent.",
            },
        };
    }

    if body.is_empty() || is_waf {
        return BillableProbeDispatch::MayHaveExecuted {
            http_status: Some(status_code),
            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
            message: "Upstream returned an empty or non-API 2xx response after a model check; existing service remains active and no duplicate check was sent.",
        };
    }

    let Ok(json) = serde_json::from_slice::<Value>(&body) else {
        return BillableProbeDispatch::MayHaveExecuted {
            http_status: Some(status_code),
            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
            message: "Upstream returned an unreadable 2xx response after a model check; existing service remains active and no duplicate check was sent.",
        };
    };

    if !json.is_object() {
        return BillableProbeDispatch::MayHaveExecuted {
            http_status: Some(status_code),
            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
            message: "Upstream returned an unexpected 2xx payload after a model check; existing service remains active and no duplicate check was sent.",
        };
    }

    if let Some((num_code, signals)) = extract_business_error_signals(&json) {
        return match classify_error_signals(status, num_code, &signals, retry_after, attempt) {
            VerifyOutcome::DefinitiveRejection { code, message } => {
                BillableProbeDispatch::ConfirmedRejected {
                    http_status: Some(status_code),
                    code,
                    message,
                }
            }
            VerifyOutcome::TransientError {
                code: "upstream_rate_limited",
                message,
                retry_after_seconds,
            } => BillableProbeDispatch::ConfirmedNotExecuted {
                http_status: Some(status_code),
                code: "upstream_rate_limited",
                message,
                retry_after_seconds,
            },
            _ => BillableProbeDispatch::MayHaveExecuted {
                http_status: Some(status_code),
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: "Model verification returned an uncertain business error after sending; existing service state is unchanged and no duplicate check was sent.",
            },
        };
    }

    if check_execution_proof(probe_kind, protocol, expected_model, verified_binding, &json) {
        let usage = extract_probe_token_usage(&json);
        BillableProbeDispatch::Verified {
            http_status: status_code,
            usage,
        }
    } else {
        BillableProbeDispatch::MayHaveExecuted {
            http_status: Some(status_code),
            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
            message: "Model verification returned 2xx without generation proof; existing service remains active and no duplicate check was sent.",
        }
    }
}

fn classify_http_error(
    status: reqwest::StatusCode,
    is_waf_challenge: bool,
    retry_after: Option<i64>,
    body: &[u8],
    attempt: i32,
) -> VerifyOutcome {
    if is_waf_challenge {
        return VerifyOutcome::TransientError {
            code: "upstream_access_temporarily_restricted",
            message: "Upstream security gateway temporarily blocked verification; automatic retry has been scheduled.",
            retry_after_seconds: retry_after
                .unwrap_or_else(|| backoff_seconds_for_attempt(attempt)),
        };
    }
    if let Ok(json) = serde_json::from_slice::<Value>(body)
        && let Some((num_code, signals)) = extract_business_error_signals(&json)
    {
        return classify_error_signals(status, num_code, &signals, retry_after, attempt);
    }
    let text = String::from_utf8_lossy(&body[..body.len().min(512)]).to_ascii_lowercase();
    let signals = if text.trim().is_empty() {
        Vec::new()
    } else {
        vec![text]
    };
    classify_error_signals(status, None, &signals, retry_after, attempt)
}

fn extract_typesafe_model_ids(json: &Value) -> Option<BTreeSet<String>> {
    // Per https://docs.typesafe.ai/api/list-models, TypeSafe returns `{"models": [{"name": "..."}]}`.
    let items = json.get("models")?.as_array()?;
    let mut ids = BTreeSet::new();
    for item in items {
        if let Some(name) = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ids.insert(name.to_owned());
        }
    }
    Some(ids)
}

fn extract_model_ids(json: &Value, gemini: bool) -> Option<BTreeSet<String>> {
    let field = if gemini { "models" } else { "data" };
    let items = json.get(field)?.as_array()?;
    let mut ids = BTreeSet::new();
    for item in items {
        if gemini {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                ids.insert(name.to_owned());
                if let Some(stripped) = name.strip_prefix("models/") {
                    ids.insert(stripped.to_owned());
                }
            }
        } else if let Some(id) = item.get("id").and_then(Value::as_str) {
            ids.insert(id.to_owned());
        }
    }
    Some(ids)
}

fn model_covered(available: &BTreeSet<String>, upstream_model: &str, gemini: bool) -> bool {
    if available.contains(upstream_model) {
        return true;
    }
    if gemini {
        let stripped = upstream_model
            .strip_prefix("models/")
            .unwrap_or(upstream_model);
        let prefixed = format!("models/{stripped}");
        return available.contains(stripped) || available.contains(&prefixed);
    }
    false
}

/// Verify targeted per-model access (`GET {base}/models/{model}`) for active
/// models that were not observed in the catalog page (e.g. paginated catalogs
/// or restricted project keys).
async fn verify_missing_models_targeted(
    state: &AppState,
    protocol: &str,
    base: &str,
    api_key: &str,
    missing: &[&str],
    catalog_complete: bool,
    attempt: i32,
) -> VerifyOutcome {
    let gemini = protocol == "gemini";
    for upstream_model in missing.iter().take(MAX_TARGETED_MODEL_CHECKS) {
        let model_segment = if gemini {
            upstream_model
                .strip_prefix("models/")
                .unwrap_or(upstream_model)
        } else {
            upstream_model
        };
        let url = format!("{base}/models/{model_segment}");
        match execute_json_probe(state, protocol, &url, api_key, &[], attempt).await {
            JsonProbeResponse::Ok { json } => {
                let confirmed = if gemini {
                    json.get("name").and_then(Value::as_str).is_some()
                } else {
                    json.get("id").and_then(Value::as_str).is_some()
                };
                if !confirmed {
                    return VerifyOutcome::TransientError {
                        code: "upstream_unexpected_response",
                        message: "Upstream model verification returned an unexpected payload; existing key remains active and automatic retry has been scheduled.",
                        retry_after_seconds: backoff_seconds_for_attempt(attempt),
                    };
                }
            }
            JsonProbeResponse::HttpError {
                status,
                is_waf_challenge,
                retry_after,
                body,
            } => {
                if status == reqwest::StatusCode::NOT_FOUND {
                    return VerifyOutcome::DefinitiveRejection {
                        code: "credential_scope_insufficient",
                        message: "The candidate key does not have access to all models currently served by this connection; the existing key remains active.",
                    };
                }
                if status == reqwest::StatusCode::METHOD_NOT_ALLOWED {
                    // Provider does not implement GET /models/{id}. Rely on complete catalog evidence only.
                    if catalog_complete {
                        return VerifyOutcome::DefinitiveRejection {
                            code: "credential_scope_insufficient",
                            message: "The candidate key does not list all models currently served by this connection; the existing key remains active.",
                        };
                    }
                    return VerifyOutcome::TransientError {
                        code: "credential_workload_unconfirmed",
                        message: "Could not confirm the candidate key covers all active models; existing key remains active and automatic retry has been scheduled.",
                        retry_after_seconds: backoff_seconds_for_attempt(attempt),
                    };
                }
                return classify_http_error(status, is_waf_challenge, retry_after, &body, attempt);
            }
            JsonProbeResponse::Outcome(outcome) => return outcome,
        }
    }
    if missing.len() > MAX_TARGETED_MODEL_CHECKS {
        return VerifyOutcome::TransientError {
            code: "credential_workload_unconfirmed",
            message: "Candidate key model coverage could not be fully confirmed; existing key remains active.",
            retry_after_seconds: backoff_seconds_for_attempt(attempt),
        };
    }
    VerifyOutcome::Verified
}

/// Bounded, adapter-aware upstream credential verification requiring positive
/// private authentication evidence. When `required_models` is non-empty
/// (replacement or resume of a connection with active served models), also
/// proves the candidate key can serve every active upstream model before swap.
pub(crate) async fn verify_upstream_credential(
    state: &AppState,
    integration_type: &str,
    protocol: &str,
    api_base: &str,
    api_key: &str,
    required_models: &[String],
    attempt: i32,
) -> VerifyOutcome {
    let base = api_base.trim().trim_end_matches('/');
    let profile = select_verification_profile(integration_type, protocol, base);

    match profile {
        VerificationProfile::OpenRouter => {
            // Strictly private key verification endpoint — NEVER fall back to public `/models`!
            let key_url = format!("{base}/key");
            let key_json =
                match execute_json_probe(state, "openai", &key_url, api_key, &[], attempt).await {
                    JsonProbeResponse::Ok { json } => json,
                    JsonProbeResponse::HttpError {
                        status,
                        is_waf_challenge,
                        retry_after,
                        body,
                    } => {
                        return classify_http_error(
                            status,
                            is_waf_challenge,
                            retry_after,
                            &body,
                            attempt,
                        );
                    }
                    JsonProbeResponse::Outcome(outcome) => return outcome,
                };

            let Some(data) = key_json.get("data").and_then(Value::as_object) else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "OpenRouter key check did not return authenticated key metadata; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };
            let has_key_proof = [
                "label",
                "usage",
                "limit",
                "limit_remaining",
                "is_free_tier",
                "rate_limit",
                "disabled",
                "is_provisioning_key",
                "usage_daily",
                "usage_monthly",
            ]
            .iter()
            .any(|field| data.contains_key(*field));
            if !has_key_proof {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "OpenRouter key check did not return authenticated key metadata; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            }
            if data.get("disabled").and_then(Value::as_bool) == Some(true) {
                return VerifyOutcome::DefinitiveRejection {
                    code: "credential_disabled",
                    message: "This OpenRouter API key is disabled.",
                };
            }
            if data.get("limit").is_some_and(|v| !v.is_null())
                && data
                    .get("limit_remaining")
                    .and_then(Value::as_f64)
                    .is_some_and(|rem| rem <= 0.0)
            {
                return VerifyOutcome::DefinitiveRejection {
                    code: "credential_quota_or_account_blocked",
                    message: "This OpenRouter API key has no remaining credit limit to serve traffic.",
                };
            }

            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }

            // Prove the candidate key can access every currently active model via
            // OpenRouter's strictly authenticated `/models/user` endpoint.
            let user_models_url = format!("{base}/models/user");
            match execute_json_probe(state, "openai", &user_models_url, api_key, &[], attempt).await
            {
                JsonProbeResponse::Ok { json } => {
                    let Some(available) = extract_model_ids(&json, false) else {
                        return VerifyOutcome::TransientError {
                            code: "upstream_unexpected_response",
                            message: "OpenRouter accessible-models check returned an unexpected payload; existing key remains active.",
                            retry_after_seconds: backoff_seconds_for_attempt(attempt),
                        };
                    };
                    if required_models
                        .iter()
                        .all(|m| model_covered(&available, m, false))
                    {
                        VerifyOutcome::Verified
                    } else {
                        VerifyOutcome::DefinitiveRejection {
                            code: "credential_scope_insufficient",
                            message: "The candidate OpenRouter key does not have access to all models currently served by this connection; the existing key remains active.",
                        }
                    }
                }
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => classify_http_error(status, is_waf_challenge, retry_after, &body, attempt),
                JsonProbeResponse::Outcome(outcome) => outcome,
            }
        }

        VerificationProfile::DeepSeek => {
            let balance_url = format!("{base}/user/balance");
            let balance_json = match execute_json_probe(
                state,
                "openai",
                &balance_url,
                api_key,
                &[],
                attempt,
            )
            .await
            {
                JsonProbeResponse::Ok { json } => json,
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => {
                    return classify_http_error(
                        status,
                        is_waf_challenge,
                        retry_after,
                        &body,
                        attempt,
                    );
                }
                JsonProbeResponse::Outcome(outcome) => return outcome,
            };
            let Some(is_available) = balance_json.get("is_available").and_then(Value::as_bool)
            else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "DeepSeek account check did not return authenticated balance metadata; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };
            if !is_available && !required_models.is_empty() {
                return VerifyOutcome::DefinitiveRejection {
                    code: "credential_quota_or_account_blocked",
                    message: "The candidate DeepSeek account currently has no available balance to serve active traffic; the existing key remains active.",
                };
            }
            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }
            let models_url = format!("{base}/models");
            match execute_json_probe(state, "openai", &models_url, api_key, &[], attempt).await {
                JsonProbeResponse::Ok { json } => {
                    let Some(available) = extract_model_ids(&json, false) else {
                        return VerifyOutcome::TransientError {
                            code: "upstream_unexpected_response",
                            message: "DeepSeek model catalog check returned an unexpected payload; existing key remains active.",
                            retry_after_seconds: backoff_seconds_for_attempt(attempt),
                        };
                    };
                    if required_models
                        .iter()
                        .all(|m| model_covered(&available, m, false))
                    {
                        VerifyOutcome::Verified
                    } else {
                        VerifyOutcome::DefinitiveRejection {
                            code: "credential_scope_insufficient",
                            message: "The candidate DeepSeek key does not list all models currently served by this connection; the existing key remains active.",
                        }
                    }
                }
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => classify_http_error(status, is_waf_challenge, retry_after, &body, attempt),
                JsonProbeResponse::Outcome(outcome) => outcome,
            }
        }

        VerificationProfile::Gemini => {
            let page_size = if required_models.is_empty() {
                "1"
            } else {
                "1000"
            };
            let url = format!("{base}/models");
            let json = match execute_json_probe(
                state,
                "gemini",
                &url,
                api_key,
                &[("pageSize", page_size)],
                attempt,
            )
            .await
            {
                JsonProbeResponse::Ok { json } => json,
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => {
                    return classify_http_error(
                        status,
                        is_waf_challenge,
                        retry_after,
                        &body,
                        attempt,
                    );
                }
                JsonProbeResponse::Outcome(outcome) => return outcome,
            };
            let Some(available) = extract_model_ids(&json, true) else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "Google AI Studio verification did not return a valid model inventory; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };
            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }
            let missing: Vec<&str> = required_models
                .iter()
                .map(String::as_str)
                .filter(|m| !model_covered(&available, m, true))
                .collect();
            if missing.is_empty() {
                return VerifyOutcome::Verified;
            }
            let complete = json
                .get("nextPageToken")
                .is_none_or(|t| t.as_str() == Some(""));
            verify_missing_models_targeted(
                state, "gemini", base, api_key, &missing, complete, attempt,
            )
            .await
        }

        VerificationProfile::Anthropic => {
            let limit = if required_models.is_empty() {
                "1"
            } else {
                "1000"
            };
            let url = format!("{base}/models");
            let json = match execute_json_probe(
                state,
                "anthropic",
                &url,
                api_key,
                &[("limit", limit)],
                attempt,
            )
            .await
            {
                JsonProbeResponse::Ok { json } => json,
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => {
                    return classify_http_error(
                        status,
                        is_waf_challenge,
                        retry_after,
                        &body,
                        attempt,
                    );
                }
                JsonProbeResponse::Outcome(outcome) => return outcome,
            };
            let Some(available) = extract_model_ids(&json, false) else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "Anthropic verification did not return a valid model inventory; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };
            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }
            let missing: Vec<&str> = required_models
                .iter()
                .map(String::as_str)
                .filter(|m| !model_covered(&available, m, false))
                .collect();
            if missing.is_empty() {
                return VerifyOutcome::Verified;
            }
            let complete = json.get("has_more").and_then(Value::as_bool) == Some(false);
            verify_missing_models_targeted(
                state,
                "anthropic",
                base,
                api_key,
                &missing,
                complete,
                attempt,
            )
            .await
        }

        VerificationProfile::TypeSafe => {
            // Per https://docs.typesafe.ai/api/list-models, TypeSafe returns `models[].name`
            // and requires Bearer auth (401 on invalid key; 451 on regional restriction).
            let url = format!("{base}/models");
            let json = match execute_json_probe(state, "openai", &url, api_key, &[], attempt).await
            {
                JsonProbeResponse::Ok { json } => json,
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => {
                    return classify_http_error(
                        status,
                        is_waf_challenge,
                        retry_after,
                        &body,
                        attempt,
                    );
                }
                JsonProbeResponse::Outcome(outcome) => return outcome,
            };
            let Some(available) = extract_typesafe_model_ids(&json) else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "TypeSafe verification did not return a valid model inventory; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };
            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }
            let missing: Vec<&str> = required_models
                .iter()
                .map(String::as_str)
                .filter(|m| !model_covered(&available, m, false))
                .collect();
            if missing.is_empty() {
                return VerifyOutcome::Verified;
            }
            VerifyOutcome::DefinitiveRejection {
                code: "credential_scope_insufficient",
                message: "The candidate key does not list all models currently served by this connection; the existing key remains active.",
            }
        }

        VerificationProfile::AuthenticatedModels | VerificationProfile::ModelsRequiresAuthProbe => {
            let url = format!("{base}/models");
            let json = match execute_json_probe(state, protocol, &url, api_key, &[], attempt).await
            {
                JsonProbeResponse::Ok { json } => json,
                JsonProbeResponse::HttpError {
                    status,
                    is_waf_challenge,
                    retry_after,
                    body,
                } => {
                    return classify_http_error(
                        status,
                        is_waf_challenge,
                        retry_after,
                        &body,
                        attempt,
                    );
                }
                JsonProbeResponse::Outcome(outcome) => return outcome,
            };
            let Some(available) = extract_model_ids(&json, false) else {
                return VerifyOutcome::TransientError {
                    code: "upstream_unexpected_response",
                    message: "Provider verification did not return a valid model list; automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            };

            // For Qiniu and custom/unlisted endpoints, verify that `/models` actually
            // enforces Bearer authentication rather than serving a public catalog to
            // any token!
            if profile == VerificationProfile::ModelsRequiresAuthProbe {
                let sentinel_resp = execute_json_probe(
                    state,
                    protocol,
                    &url,
                    SENTINEL_INVALID_BEARER,
                    &[],
                    attempt,
                )
                .await;
                if matches!(sentinel_resp, JsonProbeResponse::Ok { .. }) {
                    return VerifyOutcome::TransientError {
                        code: "credential_verification_unconfirmed",
                        message: "This endpoint serves its model catalog without validating the API key; credential validity could not be confirmed automatically and existing service is unchanged.",
                        retry_after_seconds: backoff_seconds_for_attempt(attempt),
                    };
                }
            }

            if required_models.is_empty() {
                return VerifyOutcome::Verified;
            }
            let missing: Vec<&str> = required_models
                .iter()
                .map(String::as_str)
                .filter(|m| !model_covered(&available, m, false))
                .collect();
            if missing.is_empty() {
                return VerifyOutcome::Verified;
            }
            verify_missing_models_targeted(
                state,
                protocol,
                base,
                api_key,
                &missing,
                !available.is_empty(),
                attempt,
            )
            .await
        }
    }
}

struct ExecutionProbeSpec {
    protocol: String,
    probe_kind: &'static str,
    url: String,
    payload: Value,
    allow_max_completion_fallback: bool,
}

fn build_execution_probe_spec(
    integration_type: &str,
    protocol: &str,
    base: &str,
    model: &niu_storage::ActiveModelVerificationTarget,
) -> ExecutionProbeSpec {
    if protocol == "gemini" || integration_type == "google" {
        let stripped = model
            .upstream_model
            .strip_prefix("models/")
            .unwrap_or(&model.upstream_model);
        if model.supports_embeddings || stripped.to_ascii_lowercase().contains("embedding") {
            return ExecutionProbeSpec {
                protocol: "gemini".to_owned(),
                probe_kind: "embeddings",
                url: format!("{base}/models/{stripped}:embedContent"),
                payload: json!({ "content": { "parts": [{ "text": "ping" }] } }),
                allow_max_completion_fallback: false,
            };
        }
        return ExecutionProbeSpec {
            protocol: "gemini".to_owned(),
            probe_kind: "chat",
            url: format!("{base}/models/{stripped}:generateContent"),
            payload: json!({
                "contents": [{ "role": "user", "parts": [{ "text": "Reply with OK." }] }],
                "generationConfig": { "maxOutputTokens": 8 }
            }),
            allow_max_completion_fallback: false,
        };
    }

    if protocol == "anthropic" || integration_type == "anthropic" {
        return ExecutionProbeSpec {
            protocol: "anthropic".to_owned(),
            probe_kind: "chat",
            url: format!("{base}/messages"),
            payload: json!({
                "model": model.upstream_model,
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "Reply with OK." }]
            }),
            allow_max_completion_fallback: false,
        };
    }

    if integration_type == "typesafe" {
        return ExecutionProbeSpec {
            protocol: "openai".to_owned(),
            probe_kind: "decision",
            url: format!("{base}/systemone"),
            payload: json!({
                "model": model.upstream_model,
                "state": "credential verification",
                "questions": {
                    "ready": {
                        "type": "noul",
                        "instructions": "Is this a credential verification message?"
                    }
                }
            }),
            allow_max_completion_fallback: false,
        };
    }

    if model.supports_embeddings {
        return ExecutionProbeSpec {
            protocol: protocol.to_owned(),
            probe_kind: "embeddings",
            url: format!("{base}/embeddings"),
            payload: json!({
                "model": model.upstream_model,
                "input": "ping"
            }),
            allow_max_completion_fallback: false,
        };
    }

    ExecutionProbeSpec {
        protocol: protocol.to_owned(),
        probe_kind: "chat",
        url: format!("{base}/chat/completions"),
        payload: json!({
            "model": model.upstream_model,
            "messages": [{ "role": "user", "content": "Reply with OK." }],
            "max_tokens": 8
        }),
        allow_max_completion_fallback: true,
    }
}

/// Execute ONE durable intent-before-dispatch invocation probe bound to
/// `(job_id, vendor_id, expected_vendor_revision, model_alias, offer/qualification)`.
/// Never swallows DB errors, never discards evidence writes, caps total
/// verification spend in internal accounting, and NEVER blindly resends a
/// `'may_have_executed'` probe.
#[allow(clippy::too_many_arguments)]
async fn verify_single_model_execution_durable(
    state: &AppState,
    job_id: Uuid,
    lease_generation: i64,
    vendor_id: Uuid,
    expected_vendor_revision: i64,
    candidate_fingerprint: Option<&[u8]>,
    operation: &str,
    integration_type: &str,
    protocol: &str,
    base: &str,
    api_key: &str,
    model: &niu_storage::ActiveModelVerificationTarget,
    attempt: i32,
    dispatched_in_batch: &mut usize,
) -> VerifyOutcome {
    let uncertain_msg = if operation == "resume" {
        niu_storage::UNCERTAIN_PROBE_RESUME_MESSAGE
    } else {
        niu_storage::UNCERTAIN_PROBE_REPLACE_MESSAGE
    };
    let budget_msg = if operation == "resume" {
        niu_storage::BUDGET_EXCEEDED_RESUME_MESSAGE
    } else {
        niu_storage::BUDGET_EXCEEDED_REPLACE_MESSAGE
    };

    if model.is_video_only {
        // Non-executable async video model: NEVER record as execution-verified!
        // Persist explicitly as `'catalog_only_unprobed'` and check write result.
        let prep = niu_storage::ModelProbePrepareInput {
            job_id,
            expected_lease_generation: lease_generation,
            vendor_id,
            expected_vendor_revision,
            candidate_fingerprint,
            target: model,
            probe_kind: "catalog_only",
        };
        return match state
            .store
            .record_credential_job_model_catalog_only(&prep)
            .await
        {
            Ok(true) => VerifyOutcome::Verified,
            Ok(false) => VerifyOutcome::StaleOrSuperseded,
            Err(_) => VerifyOutcome::TransientError {
                code: "verification_state_unavailable",
                message: "Could not record verification metadata; existing service remains active and automatic retry has been scheduled.",
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            },
        };
    }

    let spec = build_execution_probe_spec(integration_type, protocol, base, model);
    let mut payload = spec.payload;
    let mut allow_fallback = spec.allow_max_completion_fallback;

    for _round in 0..2 {
        let prep = niu_storage::ModelProbePrepareInput {
            job_id,
            expected_lease_generation: lease_generation,
            vendor_id,
            expected_vendor_revision,
            candidate_fingerprint,
            target: model,
            probe_kind: spec.probe_kind,
        };
        let reserved_cost_nanos = match state.store.prepare_credential_job_model_probe(&prep).await
        {
            Ok(niu_storage::ProbeReservation::AlreadyVerified)
            | Ok(niu_storage::ProbeReservation::AlreadyCatalogOnlyUnprobed) => {
                return VerifyOutcome::Verified;
            }
            Ok(niu_storage::ProbeReservation::AlreadyRejected { .. }) => {
                return VerifyOutcome::DefinitiveRejection {
                    code: "credential_scope_insufficient",
                    message: "The candidate key cannot invoke all active models currently served by this connection; existing key remains active.",
                };
            }
            Ok(niu_storage::ProbeReservation::UncertainRequiresReconciliation) => {
                return VerifyOutcome::UncertainExecution {
                    code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                    message: uncertain_msg,
                };
            }
            Ok(niu_storage::ProbeReservation::BudgetExceeded) => {
                return VerifyOutcome::UncertainExecution {
                    code: niu_storage::BUDGET_EXCEEDED_ERROR_CODE,
                    message: budget_msg,
                };
            }
            Ok(niu_storage::ProbeReservation::StaleOrSuperseded) => {
                return VerifyOutcome::StaleOrSuperseded;
            }
            Ok(niu_storage::ProbeReservation::ReadyToDispatch {
                reserved_cost_nanos,
                ..
            }) => reserved_cost_nanos,
            Err(_) => {
                return VerifyOutcome::TransientError {
                    code: "verification_state_unavailable",
                    message: "Could not reserve verification state before calling upstream; existing service remains active and automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            }
        };

        // Validate endpoint URL and SSRF policy BEFORE marking dispatched.
        let client = match crate::upstream::configured_client_for_endpoint(
            state,
            &spec.url,
            VERIFY_TIMEOUT,
        )
        .await
        {
            Ok(client) => client,
            Err(crate::upstream::EndpointError::PrivateAddress) => {
                let _ = state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_rejected",
                        http_status: None,
                        error_code: Some("endpoint_blocked"),
                        error_message: Some(
                            "This endpoint destination is not permitted by gateway security policy.",
                        ),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await;
                return VerifyOutcome::DefinitiveRejection {
                    code: "endpoint_blocked",
                    message: "This endpoint destination is not permitted by gateway security policy.",
                };
            }
            Err(crate::upstream::EndpointError::InvalidUrl) => {
                let _ = state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_rejected",
                        http_status: None,
                        error_code: Some("endpoint_invalid"),
                        error_message: Some("The provider endpoint URL is invalid."),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await;
                return VerifyOutcome::DefinitiveRejection {
                    code: "endpoint_invalid",
                    message: "The provider endpoint URL is invalid.",
                };
            }
            Err(_) => {
                let _ = state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_not_executed",
                        http_status: None,
                        error_code: Some("upstream_unreachable"),
                        error_message: Some(
                            "Upstream verification could not resolve endpoint; automatic retry has been scheduled.",
                        ),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await;
                return VerifyOutcome::TransientError {
                    code: "upstream_unreachable",
                    message: "Upstream verification could not connect. Automatic retry has been scheduled.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            }
        };

        // Commit durable `'may_have_executed'` intent RIGHT BEFORE HTTP dispatch!
        match state
            .store
            .mark_credential_job_model_probe_dispatched(job_id, lease_generation, &model.alias)
            .await
        {
            Ok(true) => {
                *dispatched_in_batch += 1;
            }
            Ok(false) => return VerifyOutcome::StaleOrSuperseded,
            Err(_) => {
                return VerifyOutcome::TransientError {
                    code: "verification_state_unavailable",
                    message: "Could not commit pre-dispatch verification record; no upstream call was sent.",
                    retry_after_seconds: backoff_seconds_for_attempt(attempt),
                };
            }
        }

        let verified_binding = state
            .store
            .verified_observed_model_version(vendor_id, &model.upstream_model)
            .await
            .ok()
            .flatten();

        let dispatch = dispatch_billable_probe_http(
            &client,
            &spec.protocol,
            spec.probe_kind,
            &model.upstream_model,
            verified_binding.as_deref(),
            allow_fallback,
            &spec.url,
            api_key,
            &payload,
            attempt,
        )
        .await;

        match dispatch {
            BillableProbeDispatch::Verified { http_status, usage } => {
                // If upstream omitted token usage, keep the conservative pre-dispatch
                // reserve rather than treating unknown usage as zero cost.
                let (prompt_tokens, completion_tokens, settled) = match usage {
                    Some((pt, ct)) => (
                        pt,
                        ct,
                        niu_storage::settled_probe_cost_nanos(
                            model.prompt_rate,
                            model.completion_rate,
                            pt,
                            ct,
                            reserved_cost_nanos,
                        ),
                    ),
                    None => (0, 0, reserved_cost_nanos.max(0)),
                };
                match state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_verified",
                        http_status: Some(http_status),
                        error_code: None,
                        error_message: None,
                        settled_cost_nanos: settled,
                        prompt_tokens,
                        completion_tokens,
                    })
                    .await
                {
                    Ok(true) => return VerifyOutcome::Verified,
                    Ok(false) => return VerifyOutcome::StaleOrSuperseded,
                    Err(_) => {
                        // Evidence write failed after sending: row remains `'may_have_executed'`
                        // in PG so recovery reconciles instead of blindly resending or swapping!
                        return VerifyOutcome::UncertainExecution {
                            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                            message: uncertain_msg,
                        };
                    }
                }
            }
            BillableProbeDispatch::RetryWithMaxCompletionTokens { http_status } => {
                // Deterministic HTTP 400 parameter validation failure before execution.
                match state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_not_executed",
                        http_status: Some(http_status),
                        error_code: Some("max_completion_tokens_required"),
                        error_message: None,
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await
                {
                    Ok(true) => {
                        payload = json!({
                            "model": model.upstream_model,
                            "messages": [{ "role": "user", "content": "Reply with OK." }],
                            "max_completion_tokens": 16
                        });
                        allow_fallback = false;
                        continue;
                    }
                    Ok(false) => return VerifyOutcome::StaleOrSuperseded,
                    Err(_) => {
                        return VerifyOutcome::UncertainExecution {
                            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                            message: uncertain_msg,
                        };
                    }
                }
            }
            BillableProbeDispatch::ConfirmedNotExecuted {
                http_status,
                code,
                message,
                retry_after_seconds,
            } => {
                match state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_not_executed",
                        http_status,
                        error_code: Some(code),
                        error_message: Some(message),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await
                {
                    Ok(true) => {
                        return VerifyOutcome::TransientError {
                            code,
                            message,
                            retry_after_seconds,
                        };
                    }
                    Ok(false) => return VerifyOutcome::StaleOrSuperseded,
                    Err(_) => {
                        return VerifyOutcome::UncertainExecution {
                            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                            message: uncertain_msg,
                        };
                    }
                }
            }
            BillableProbeDispatch::ConfirmedRejected {
                http_status,
                code,
                message,
            } => {
                match state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "confirmed_rejected",
                        http_status,
                        error_code: Some(code),
                        error_message: Some(message),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await
                {
                    Ok(true) => {
                        return VerifyOutcome::DefinitiveRejection { code, message };
                    }
                    Ok(false) => return VerifyOutcome::StaleOrSuperseded,
                    Err(_) => {
                        return VerifyOutcome::UncertainExecution {
                            code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                            message: uncertain_msg,
                        };
                    }
                }
            }
            BillableProbeDispatch::MayHaveExecuted {
                http_status,
                code,
                message,
            } => {
                // Keep `'may_have_executed'` in PostgreSQL (best-effort metadata annotation);
                // NEVER blindly resend and NEVER switch live traffic!
                let _ = state
                    .store
                    .finalize_credential_job_model_probe(&niu_storage::ModelProbeFinalizeInput {
                        job_id,
                        expected_lease_generation: lease_generation,
                        model_alias: &model.alias,
                        execution_state: "may_have_executed",
                        http_status,
                        error_code: Some(code),
                        error_message: Some(message),
                        settled_cost_nanos: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    })
                    .await;
                return VerifyOutcome::UncertainExecution {
                    code,
                    message: uncertain_msg,
                };
            }
        }
    }

    VerifyOutcome::UncertainExecution {
        code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
        message: uncertain_msg,
    }
}

/// Reconcile existing durable probe state first, then verify private
/// authentication AND obtain real per-model execution proof for EVERY active
/// served model using intent-before-dispatch records bound to credential
/// generation, route revision, and qualification/authorization.
/// Any uncertain execution, budget cap, DB error, or rejection fails closed so
/// live traffic is NEVER disrupted and paid calls are NEVER blindly duplicated.
#[allow(clippy::too_many_arguments)]
async fn verify_credential_and_active_workload(
    state: &AppState,
    job_id: Uuid,
    lease_generation: i64,
    vendor_id: Uuid,
    expected_vendor_revision: i64,
    candidate_fingerprint: Option<&[u8]>,
    operation: &str,
    integration_type: &str,
    protocol: &str,
    api_base: &str,
    api_key: &str,
    active_models: &[niu_storage::ActiveModelVerificationTarget],
    attempt: i32,
) -> VerifyOutcome {
    let uncertain_msg = if operation == "resume" {
        niu_storage::UNCERTAIN_PROBE_RESUME_MESSAGE
    } else {
        niu_storage::UNCERTAIN_PROBE_REPLACE_MESSAGE
    };

    // Reconcile BEFORE touching upstream: if a prior attempt left ANY
    // `'may_have_executed'` probe on this job, refuse blind resend & swap!
    match state
        .store
        .has_uncertain_credential_job_probes(job_id)
        .await
    {
        Ok(true) => {
            return VerifyOutcome::UncertainExecution {
                code: niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                message: uncertain_msg,
            };
        }
        Ok(false) => {}
        Err(_) => {
            return VerifyOutcome::TransientError {
                code: "verification_state_unavailable",
                message: "Could not reconcile verification state before calling upstream; existing service remains active and automatic retry has been scheduled.",
                retry_after_seconds: backoff_seconds_for_attempt(attempt),
            };
        }
    }

    let required_names: Vec<String> = active_models
        .iter()
        .map(|m| m.upstream_model.clone())
        .collect();
    let auth_outcome = verify_upstream_credential(
        state,
        integration_type,
        protocol,
        api_base,
        api_key,
        &required_names,
        attempt,
    )
    .await;
    if auth_outcome != VerifyOutcome::Verified || active_models.is_empty() {
        return auth_outcome;
    }

    let base = api_base.trim().trim_end_matches('/');
    let mut dispatched_in_batch = 0usize;
    for model in active_models {
        if !model.is_video_only
            && dispatched_in_batch >= niu_storage::MAX_EXECUTION_PROBES_PER_BATCH
        {
            return VerifyOutcome::BatchContinue;
        }
        let step = verify_single_model_execution_durable(
            state,
            job_id,
            lease_generation,
            vendor_id,
            expected_vendor_revision,
            candidate_fingerprint,
            operation,
            integration_type,
            protocol,
            base,
            api_key,
            model,
            attempt,
            &mut dispatched_in_batch,
        )
        .await;
        if step != VerifyOutcome::Verified {
            return step;
        }
    }
    VerifyOutcome::Verified
}

fn rejected_response(
    code: &'static str,
    message: &'static str,
    unchanged_vendor: Option<Value>,
) -> Response {
    let mut payload = json!({
        "outcome": "rejected",
        "error": {
            "type": code,
            "message": message
        }
    });
    if let Some(vendor) = unchanged_vendor {
        payload["data"] = vendor;
    }
    (StatusCode::UNPROCESSABLE_ENTITY, Json(payload)).into_response()
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/presets/{preset}/keys",
///   "method": "post",
///   "operation": {
///     "operationId": "connectPresetProviderKey",
///     "summary": "Verify and save one API key for a built-in provider preset",
///     "description": "Platform administration required. Server resolves the preset endpoint and protocol. Checks idempotency, existing saved keys (including paused keys), and in-flight reservations under a scoped protected equality key BEFORE calling upstream. Requires adapter-specific private authentication proof; rejects invalid keys without creating orphan records; saves keys experiencing transient upstream failures as disabled pending automatic background verification.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "preset", "in": "path", "required": true, "schema": {"type": "string", "minLength": 1, "maxLength": 64}},
///       {"name": "Idempotency-Key", "in": "header", "required": false, "schema": {"type": "string", "minLength": 1, "maxLength": 128}}
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["api_key"],
///             "properties": {
///               "api_key": {"type": "string", "writeOnly": true, "minLength": 1, "maxLength": 8192},
///               "provider_id": {"type": "string", "format": "uuid"}
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Key verified and saved.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome", "data"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["created"]},
///                 "data": {"$ref": "#/components/schemas/Vendor"},
///                 "job_id": {"type": "string", "format": "uuid"},
///                 "provider_id": {"type": "string", "format": "uuid"}
///               }
///             }
///           }
///         }
///       },
///       "200": {
///         "description": "Existing duplicate key or idempotent retry matched without side effects.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["duplicate", "idempotent"]},
///                 "duplicate": {"type": "boolean"},
///                 "data": {"type": ["object", "null"]},
///                 "job": {"type": ["object", "null"]}
///               }
///             }
///           }
///         }
///       },
///       "202": {
///         "description": "Verification is in progress or scheduled for automatic background retry.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["in_progress", "pending_verification", "verification_uncertain"]},
///                 "data": {"type": ["object", "null"]},
///                 "job": {"type": ["object", "null"]},
///                 "job_id": {"type": "string", "format": "uuid"},
///                 "provider_id": {"type": "string", "format": "uuid"}
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid API key format or header."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Unknown provider preset."},
///       "409": {"description": "Concurrent state change superseded this request."},
///       "422": {"description": "Upstream provider definitively rejected the API key; no record was created."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn connect_preset_key(
    State(state): State<AppState>,
    Path(preset): Path<String>,
    headers: HeaderMap,
    Json(input): Json<PresetConnectInput>,
) -> Result<Response, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let idempotency_key = idempotency_key_header(&headers)?;
    let adapter = crate::providers::adapters::find(&preset).ok_or_else(ApiError::not_found)?;
    let descriptor = adapter.descriptor();
    let api_base = effective_preset_endpoint(&state, descriptor.id, descriptor.api_base);

    let default_org_id = if state.operating_mode == crate::state::OperatingMode::Internal
        && matches!(auth, crate::state::AdminAuthorization::Installation)
    {
        Some(
            state
                .store
                .default_workspace()
                .await
                .map_err(ApiError::from_store)?
                .organization_id,
        )
    } else {
        None
    };
    let (_actor, access_scope, personal_owner) =
        resolve_actor_and_scope(&auth, state.operating_mode, default_org_id);

    let normalized =
        CredentialCipher::normalize_api_key(&input.api_key).map_err(ApiError::invalid_request)?;
    let cipher = state
        .vendor_cipher
        .as_deref()
        .ok_or_else(ApiError::unavailable)?;

    backfill_endpoint_credentials(&state, &api_base).await?;

    let hint = CredentialCipher::safe_credential_hint(normalized);
    let fingerprint =
        cipher.credential_equality_token(access_scope, personal_owner, &api_base, normalized);
    let job_id = Uuid::new_v4();
    let candidate_ciphertext = cipher
        .seal_connect_job_candidate(
            job_id,
            access_scope,
            personal_owner,
            descriptor.id,
            &api_base,
            normalized,
        )
        .map_err(ApiError::invalid_request)?;

    let scope_key = request_scope_key(access_scope, personal_owner, descriptor.id);
    let begin = state
        .store
        .begin_preset_connect_job(niu_storage::ConnectBeginInput {
            job_id,
            preset_id: descriptor.id.to_owned(),
            adapter: descriptor.protocol.to_owned(),
            api_base: api_base.clone(),
            access_scope,
            personal_owner,
            provider_id_hint: input.provider_id,
            request_scope_key: scope_key,
            idempotency_key,
            lease_owner: worker_lease_owner("http-connect"),
            lease_seconds: JOB_LEASE_SECONDS,
            candidate_ciphertext,
            candidate_hint: hint.clone(),
            candidate_fingerprint: fingerprint.clone(),
        })
        .await
        .map_err(ApiError::from_store)?;

    match begin {
        niu_storage::ConnectBeginOutcome::Idempotent { job, vendor } => Ok((
            StatusCode::OK,
            Json(json!({
                "outcome": "idempotent",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::Duplicate { vendor } => Ok((
            StatusCode::OK,
            Json(json!({
                "outcome": "duplicate",
                "duplicate": true,
                "data": vendor
            })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::InProgress { job, vendor } => Ok((
            StatusCode::ACCEPTED,
            Json(json!({
                "outcome": "in_progress",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::Started {
            job_id,
            lease_generation,
            resolved_provider_id,
            reclaimed,
            stage,
        } => {
            if reclaimed
                && let Some(existing_vendor) = state
                    .store
                    .reconcile_connect_job_before_probe(job_id, lease_generation, &fingerprint)
                    .await
                    .map_err(ApiError::from_store)?
            {
                return Ok((
                    StatusCode::OK,
                    Json(json!({
                        "outcome": "duplicate",
                        "duplicate": true,
                        "data": existing_vendor
                    })),
                )
                    .into_response());
            }

            let outcome = if stage == "verify_credential" {
                verify_upstream_credential(
                    &state,
                    descriptor.id,
                    descriptor.protocol,
                    &api_base,
                    normalized,
                    &[],
                    1,
                )
                .await
            } else {
                VerifyOutcome::Verified
            };

            match outcome {
                VerifyOutcome::DefinitiveRejection { code, message } => {
                    let _ = state
                        .store
                        .fail_preset_connect_job_definitive(job_id, lease_generation, code, message)
                        .await;
                    Ok(rejected_response(code, message, None))
                }
                VerifyOutcome::Verified => {
                    state
                        .store
                        .mark_credential_job_verified(job_id, lease_generation)
                        .await
                        .map_err(ApiError::from_store)?;
                    let vendor_id = Uuid::new_v4();
                    let vendor_ciphertext = cipher
                        .seal(vendor_id, normalized)
                        .map_err(ApiError::invalid_request)?;
                    let commit = state
                        .store
                        .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                            job_id,
                            expected_lease_generation: lease_generation,
                            preset_id: descriptor.id.to_owned(),
                            preset_name: descriptor.name.to_owned(),
                            preset_website: descriptor.website.to_owned(),
                            adapter: descriptor.protocol.to_owned(),
                            api_base,
                            provider_id_hint: resolved_provider_id.or(input.provider_id),
                            personal_owner,
                            access_scope,
                            vendor_id,
                            credential_ciphertext: vendor_ciphertext,
                            credential_hint: hint,
                            credential_fingerprint: fingerprint,
                            verified: true,
                            unverified_open_catalog: false,
                            transient_error_code: None,
                            transient_error_message: None,
                            retry_after_seconds: None,
                        })
                        .await
                        .map_err(ApiError::from_store)?;
                    match commit {
                        niu_storage::PresetConnectCommit::Created {
                            vendor,
                            job_id,
                            provider_id,
                        } => {
                            super::discovery::trigger_vendor_discovery(&state, vendor_id).await;
                            Ok((
                                StatusCode::CREATED,
                                Json(json!({
                                    "outcome": "created",
                                    "data": vendor,
                                    "job_id": job_id,
                                    "provider_id": provider_id
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::PresetConnectCommit::Duplicate { vendor } => Ok((
                            StatusCode::OK,
                            Json(json!({
                                "outcome": "duplicate",
                                "duplicate": true,
                                "data": vendor
                            })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Idempotent { vendor, job } => Ok((
                            StatusCode::OK,
                            Json(json!({
                                "outcome": "idempotent",
                                "data": vendor,
                                "job": job
                            })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::TransientError {
                    code,
                    message,
                    retry_after_seconds,
                } => {
                    let vendor_id = Uuid::new_v4();
                    let vendor_ciphertext = cipher
                        .seal(vendor_id, normalized)
                        .map_err(ApiError::invalid_request)?;
                    let commit = state
                        .store
                        .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                            job_id,
                            expected_lease_generation: lease_generation,
                            preset_id: descriptor.id.to_owned(),
                            preset_name: descriptor.name.to_owned(),
                            preset_website: descriptor.website.to_owned(),
                            adapter: descriptor.protocol.to_owned(),
                            api_base,
                            provider_id_hint: resolved_provider_id.or(input.provider_id),
                            personal_owner,
                            access_scope,
                            vendor_id,
                            credential_ciphertext: vendor_ciphertext,
                            credential_hint: hint,
                            credential_fingerprint: fingerprint,
                            verified: false,
                            unverified_open_catalog: false,
                            transient_error_code: Some(code.to_owned()),
                            transient_error_message: Some(message.to_owned()),
                            retry_after_seconds: Some(retry_after_seconds),
                        })
                        .await
                        .map_err(ApiError::from_store)?;
                    match commit {
                        niu_storage::PresetConnectCommit::Created {
                            vendor,
                            job_id,
                            provider_id,
                        } => {
                            super::discovery::trigger_vendor_discovery(&state, vendor_id).await;
                            Ok((
                                StatusCode::ACCEPTED,
                                Json(json!({
                                    "outcome": "pending_verification",
                                    "data": vendor,
                                    "job_id": job_id,
                                    "provider_id": provider_id
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::PresetConnectCommit::Duplicate { vendor } => Ok((
                            StatusCode::OK,
                            Json(json!({
                                "outcome": "duplicate",
                                "duplicate": true,
                                "data": vendor
                            })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Idempotent { vendor, job } => Ok((
                            StatusCode::OK,
                            Json(json!({
                                "outcome": "idempotent",
                                "data": vendor,
                                "job": job
                            })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::UncertainExecution { code, message } => {
                    let _ = state
                        .store
                        .fail_preset_connect_job_definitive(job_id, lease_generation, code, message)
                        .await;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "verification_uncertain",
                            "job_id": job_id,
                            "error": { "type": code, "message": message }
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::BatchContinue | VerifyOutcome::StaleOrSuperseded => {
                    Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomEndpointConnectInput {
    pub api_base: String,
    pub api_key: String,
    #[serde(default)]
    pub provider_id: Option<Uuid>,
}

fn normalize_and_validate_custom_api_base(raw: &str) -> Result<(String, url::Url), ApiError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err(ApiError::invalid_request(
            "Enter a valid endpoint URL starting with https:// or http://.",
        ));
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| {
        ApiError::invalid_request(
            "Enter a valid endpoint URL starting with https:// or http://.",
        )
    })?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(ApiError::invalid_request(
            "Endpoint URL must use https:// or http://.",
        ));
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ApiError::invalid_request(
            "Endpoint URL must include a valid host without embedded credentials.",
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ApiError::invalid_request(
            "Endpoint URL cannot contain query parameters or fragments.",
        ));
    }
    // Reuse CredentialCipher::canonical_endpoint so duplicate detection, preset
    // matching, and custom provider ownership share identical canonicalization
    // (lowercased scheme+host, default port stripped, path case preserved, no trailing slash).
    let canonical = CredentialCipher::canonical_endpoint(trimmed);
    let canonical_url = url::Url::parse(&canonical).unwrap_or(parsed);
    Ok((canonical, canonical_url))
}

fn match_builtin_preset_by_endpoint(
    canonical_api_base: &str,
) -> Option<&'static dyn crate::providers::adapters::ProviderAdapter> {
    crate::providers::adapters::registry()
        .into_iter()
        .find(|adapter| {
            CredentialCipher::canonical_endpoint(adapter.descriptor().api_base)
                == canonical_api_base
        })
}

fn derive_custom_provider_name_and_website(parsed: &url::Url) -> (String, String) {
    let host = parsed.host_str().unwrap_or("custom").to_ascii_lowercase();
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let website = format!("{}://{authority}", parsed.scheme());
    // Keep the full actual destination host (plus non-default port or path suffix when distinct)
    // so two custom endpoints with colliding short prefixes stay immediately recognizable (.60/.35).
    let path = parsed.path().trim_end_matches('/');
    let name = if path.is_empty() || path == "/v1" {
        authority
    } else {
        format!("{authority}{path}")
    };
    (name.chars().take(100).collect(), website)
}

/// One-step custom endpoint connection (`POST /api/v1/admin/providers/custom/connect`, N1 146–147).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/custom/connect",
///   "method": "post",
///   "operation": {
///     "operationId": "connectCustomEndpoint",
///     "tags": ["Providers"],
///     "summary": "Connect a custom endpoint with only endpoint URL and API key",
///     "description": "Platform administrators only. Validates endpoint safety, routes official preset URLs to their canonical preset identity, derives a readable provider name and unique slug atomically for custom origins, deduplicates by scoped credential fingerprint and Idempotency-Key, verifies against only the exact authorized destination without redirects, never leaves an orphan provider on failure, and starts background model discovery.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {
///         "name": "Idempotency-Key",
///         "in": "header",
///         "required": false,
///         "schema": { "type": "string", "minLength": 1, "maxLength": 120 }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["api_base", "api_key"],
///             "properties": {
///               "api_base": { "type": "string", "minLength": 1, "maxLength": 2048 },
///               "api_key": { "type": "string", "minLength": 1, "maxLength": 4096 },
///               "provider_id": { "type": "string", "format": "uuid" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": { "description": "Duplicate credential or idempotent replay." },
///       "201": { "description": "Custom provider and credential saved atomically." },
///       "202": { "description": "Saved and queued for background verification." },
///       "400": { "description": "Invalid endpoint URL or API key." },
///       "422": { "description": "Endpoint blocked or credential rejected; no provider was created." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn connect_custom_endpoint(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CustomEndpointConnectInput>,
) -> Result<Response, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let idempotency_key = idempotency_key_header(&headers)?;
    let (api_base, parsed_url) = normalize_and_validate_custom_api_base(&input.api_base)?;

    // Enforce existing endpoint safety / SSRF policy before accepting any credential.
    let probe_check_url = format!("{api_base}/models");
    let check_timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(2, 10));
    if let Err(err) =
        crate::upstream::configured_client_for_endpoint(&state, &probe_check_url, check_timeout)
            .await
    {
        return match err {
            crate::upstream::EndpointError::PrivateAddress => Ok(rejected_response(
                "endpoint_blocked",
                "This endpoint resolves to a non-public address blocked by gateway endpoint policy.",
                None,
            )),
            _ => Err(ApiError::invalid_request(
                "Endpoint URL is not valid or could not be initialized.",
            )),
        };
    }

    let matched_preset = match_builtin_preset_by_endpoint(&api_base);
    let (preset_id, preset_name, preset_website, protocol) = if let Some(adapter) = matched_preset {
        let d = adapter.descriptor();
        (
            d.id.to_owned(),
            d.name.to_owned(),
            d.website.to_owned(),
            d.protocol.to_owned(),
        )
    } else {
        // Z1 .84 (227–229): When adding another credential to an already-saved custom
        // provider, inherit the saved endpoint's adapter/protocol instead of assuming openai.
        let inherited_protocol = if let Some(pid) = input.provider_id {
            state
                .store
                .provider_vendor_accounts(pid)
                .await
                .ok()
                .and_then(|rows| {
                    rows.iter()
                        .find(|r| {
                            crate::vendors::crypto::CredentialCipher::canonical_endpoint(&r.api_base)
                                == api_base
                        })
                        .or_else(|| rows.first())
                        .map(|r| r.adapter.clone())
                })
        } else {
            None
        };
        let (derived_name, derived_site) = derive_custom_provider_name_and_website(&parsed_url);
        (
            "custom".to_owned(),
            derived_name,
            derived_site,
            inherited_protocol.unwrap_or_else(|| "openai".to_owned()),
        )
    };

    let default_org_id = if state.operating_mode == crate::state::OperatingMode::Internal
        && matches!(auth, crate::state::AdminAuthorization::Installation)
    {
        Some(
            state
                .store
                .default_workspace()
                .await
                .map_err(ApiError::from_store)?
                .organization_id,
        )
    } else {
        None
    };
    let (_actor, access_scope, personal_owner) =
        resolve_actor_and_scope(&auth, state.operating_mode, default_org_id);

    let normalized =
        CredentialCipher::normalize_api_key(&input.api_key).map_err(ApiError::invalid_request)?;
    let cipher = state
        .vendor_cipher
        .as_deref()
        .ok_or_else(ApiError::unavailable)?;

    backfill_endpoint_credentials(&state, &api_base).await?;

    let hint = CredentialCipher::safe_credential_hint(normalized);
    let fingerprint =
        cipher.credential_equality_token(access_scope, personal_owner, &api_base, normalized);
    let job_id = Uuid::new_v4();
    let candidate_ciphertext = cipher
        .seal_connect_job_candidate(
            job_id,
            access_scope,
            personal_owner,
            &preset_id,
            &api_base,
            normalized,
        )
        .map_err(ApiError::invalid_request)?;

    let scope_subject = if preset_id == "custom" {
        format!("custom:{api_base}")
    } else {
        preset_id.clone()
    };
    let scope_key = request_scope_key(access_scope, personal_owner, &scope_subject);
    let begin = state
        .store
        .begin_preset_connect_job(niu_storage::ConnectBeginInput {
            job_id,
            preset_id: preset_id.clone(),
            adapter: protocol.clone(),
            api_base: api_base.clone(),
            access_scope,
            personal_owner,
            provider_id_hint: input.provider_id,
            request_scope_key: scope_key,
            idempotency_key,
            lease_owner: worker_lease_owner("http-custom-connect"),
            lease_seconds: JOB_LEASE_SECONDS,
            candidate_ciphertext,
            candidate_hint: hint.clone(),
            candidate_fingerprint: fingerprint.clone(),
        })
        .await
        .map_err(ApiError::from_store)?;

    match begin {
        niu_storage::ConnectBeginOutcome::Idempotent { job, vendor } => Ok((
            StatusCode::OK,
            Json(json!({ "outcome": "idempotent", "data": vendor, "job": job })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::Duplicate { vendor } => Ok((
            StatusCode::OK,
            Json(json!({ "outcome": "duplicate", "duplicate": true, "data": vendor })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::InProgress { job, vendor } => Ok((
            StatusCode::ACCEPTED,
            Json(json!({ "outcome": "in_progress", "data": vendor, "job": job })),
        )
            .into_response()),
        niu_storage::ConnectBeginOutcome::Started {
            job_id,
            lease_generation,
            resolved_provider_id,
            reclaimed,
            stage,
        } => {
            if reclaimed
                && let Some(existing_vendor) = state
                    .store
                    .reconcile_connect_job_before_probe(job_id, lease_generation, &fingerprint)
                    .await
                    .map_err(ApiError::from_store)?
            {
                return Ok((
                    StatusCode::OK,
                    Json(json!({
                        "outcome": "duplicate",
                        "duplicate": true,
                        "data": existing_vendor
                    })),
                )
                    .into_response());
            }

            let outcome = if stage == "verify_credential" {
                verify_upstream_credential(
                    &state,
                    &preset_id,
                    &protocol,
                    &api_base,
                    normalized,
                    &[],
                    1,
                )
                .await
            } else {
                VerifyOutcome::Verified
            };

            match outcome {
                VerifyOutcome::DefinitiveRejection { code, message } => {
                    let _ = state
                        .store
                        .fail_preset_connect_job_definitive(job_id, lease_generation, code, message)
                        .await;
                    Ok(rejected_response(code, message, None))
                }
                VerifyOutcome::Verified => {
                    state
                        .store
                        .mark_credential_job_verified(job_id, lease_generation)
                        .await
                        .map_err(ApiError::from_store)?;
                    let vendor_id = Uuid::new_v4();
                    let vendor_ciphertext = cipher
                        .seal(vendor_id, normalized)
                        .map_err(ApiError::invalid_request)?;
                    let commit = state
                        .store
                        .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                            job_id,
                            expected_lease_generation: lease_generation,
                            preset_id,
                            preset_name,
                            preset_website,
                            adapter: protocol,
                            api_base,
                            provider_id_hint: resolved_provider_id.or(input.provider_id),
                            personal_owner,
                            access_scope,
                            vendor_id,
                            credential_ciphertext: vendor_ciphertext,
                            credential_hint: hint,
                            credential_fingerprint: fingerprint,
                            verified: true,
                            unverified_open_catalog: false,
                            transient_error_code: None,
                            transient_error_message: None,
                            retry_after_seconds: None,
                        })
                        .await
                        .map_err(ApiError::from_store)?;
                    match commit {
                        niu_storage::PresetConnectCommit::Created {
                            vendor,
                            job_id,
                            provider_id,
                        } => {
                            super::discovery::trigger_vendor_discovery(&state, vendor_id).await;
                            Ok((
                                StatusCode::CREATED,
                                Json(json!({
                                    "outcome": "created",
                                    "data": vendor,
                                    "job_id": job_id,
                                    "provider_id": provider_id
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::PresetConnectCommit::Duplicate { vendor } => Ok((
                            StatusCode::OK,
                            Json(json!({ "outcome": "duplicate", "duplicate": true, "data": vendor })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Idempotent { vendor, job } => Ok((
                            StatusCode::OK,
                            Json(json!({ "outcome": "idempotent", "data": vendor, "job": job })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::TransientError {
                    code,
                    message,
                    retry_after_seconds,
                } => {
                    let is_open_catalog_custom =
                        preset_id == "custom" && code == "credential_verification_unconfirmed";
                    let vendor_id = Uuid::new_v4();
                    let vendor_ciphertext = cipher
                        .seal(vendor_id, normalized)
                        .map_err(ApiError::invalid_request)?;
                    let commit = state
                        .store
                        .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                            job_id,
                            expected_lease_generation: lease_generation,
                            preset_id,
                            preset_name,
                            preset_website,
                            adapter: protocol,
                            api_base,
                            provider_id_hint: resolved_provider_id.or(input.provider_id),
                            personal_owner,
                            access_scope,
                            vendor_id,
                            credential_ciphertext: vendor_ciphertext,
                            credential_hint: hint,
                            credential_fingerprint: fingerprint,
                            verified: false,
                            unverified_open_catalog: is_open_catalog_custom,
                            transient_error_code: if is_open_catalog_custom {
                                None
                            } else {
                                Some(code.to_owned())
                            },
                            transient_error_message: if is_open_catalog_custom {
                                None
                            } else {
                                Some(message.to_owned())
                            },
                            retry_after_seconds: if is_open_catalog_custom {
                                None
                            } else {
                                Some(retry_after_seconds)
                            },
                        })
                        .await
                        .map_err(ApiError::from_store)?;
                    match commit {
                        niu_storage::PresetConnectCommit::Created {
                            vendor,
                            job_id,
                            provider_id,
                        } => {
                            super::discovery::trigger_vendor_discovery(&state, vendor_id).await;
                            let status = if is_open_catalog_custom {
                                StatusCode::CREATED
                            } else {
                                StatusCode::ACCEPTED
                            };
                            let outcome_str = if is_open_catalog_custom {
                                "created"
                            } else {
                                "pending_verification"
                            };
                            Ok((
                                status,
                                Json(json!({
                                    "outcome": outcome_str,
                                    "data": vendor,
                                    "job_id": job_id,
                                    "provider_id": provider_id
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::PresetConnectCommit::Duplicate { vendor } => Ok((
                            StatusCode::OK,
                            Json(json!({ "outcome": "duplicate", "duplicate": true, "data": vendor })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Idempotent { vendor, job } => Ok((
                            StatusCode::OK,
                            Json(json!({ "outcome": "idempotent", "data": vendor, "job": job })),
                        )
                            .into_response()),
                        niu_storage::PresetConnectCommit::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::UncertainExecution { code, message } => {
                    let _ = state
                        .store
                        .fail_preset_connect_job_definitive(job_id, lease_generation, code, message)
                        .await;
                    Ok(rejected_response(code, message, None))
                }
                VerifyOutcome::BatchContinue | VerifyOutcome::StaleOrSuperseded => {
                    Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                }
            }
        }
    }
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/replace",
///   "method": "post",
///   "operation": {
///     "operationId": "replaceVendorKey",
///     "summary": "Verify and atomically replace one saved provider API key",
///     "description": "Platform administration required. Verifies the candidate API key against private provider authentication AND confirms it can serve all currently active models on this connection before mutating the live credential. Preserves the active key, routes, pricing, traffic, and enabled state on definitive rejection or transient upstream failure. Enforces optimistic revision fencing and scoped duplicate checks against both saved credentials and unfinished jobs.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}},
///       {"name": "Idempotency-Key", "in": "header", "required": false, "schema": {"type": "string", "minLength": 1, "maxLength": 128}}
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["api_key", "expected_revision"],
///             "properties": {
///               "api_key": {"type": "string", "writeOnly": true, "minLength": 1, "maxLength": 8192},
///               "expected_revision": {"type": "integer", "minimum": 1},
///               "require_incident_active": {"type": "boolean"},
///               "incident_reference": {"type": ["string", "null"]}
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Replacement committed, or duplicate/idempotent match returned without changing live state.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome", "data"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["replaced", "duplicate", "idempotent", "already_recovered"]},
///                 "duplicate": {"type": "boolean"},
///                 "recovered_at": {"type": ["string", "null"]},
///                 "data": {"$ref": "#/components/schemas/Vendor"},
///                 "reauthorized_offers": {"type": "integer", "minimum": 0},
///                 "job": {"type": ["object", "null"]}
///               }
///             }
///           }
///         }
///       },
///       "202": {
///         "description": "Replacement verification is in progress or deferred for automatic retry while the current key continues serving.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["in_progress", "pending_verification", "verification_uncertain"]},
///                 "data": {"type": ["object", "null"]},
///                 "job": {"type": ["object", "null"]},
///                 "job_id": {"type": "string", "format": "uuid"}
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid API key or revision."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Connection does not exist."},
///       "409": {"description": "Stale revision or concurrent modification."},
///       "422": {"description": "Candidate API key was definitively rejected or lacks required model access; existing key and service state are unchanged."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn replace_vendor_key(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<ReplaceKeyInput>,
) -> Result<Response, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let idempotency_key = idempotency_key_header(&headers)?;
    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    let actor = match auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    };

    let (vendor_meta, _provider_id, personal_owner, access_scope, integration_type) = state
        .store
        .vendor_scope_metadata(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;

    // AV1 .128 (343): Incident-scoped replacements MUST recheck live isolation and incident
    // status against the exact expected revision BEFORE probing or mutating the credential.
    // Intentional rotation under Provider Settings leaves `require_incident_active = false`.
    if input.require_incident_active {
        let incident_ref = input
            .incident_reference
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match state
            .store
            .check_vendor_incident_recovery_status(id, input.expected_revision, incident_ref)
            .await
            .map_err(ApiError::from_store)?
        {
            niu_storage::VendorIncidentRecoveryState::StillRequiresAction => {}
            niu_storage::VendorIncidentRecoveryState::StaleRevision => {
                return Err(ApiError::from_store(niu_storage::StoreError::Conflict));
            }
            niu_storage::VendorIncidentRecoveryState::AlreadyRecovered {
                recovered_at,
                vendor,
            } => {
                return Ok((
                    StatusCode::OK,
                    Json(json!({
                        "outcome": "already_recovered",
                        "recovered_at": recovered_at,
                        "data": vendor
                    })),
                )
                    .into_response());
            }
        }
    }

    let normalized =
        CredentialCipher::normalize_api_key(&input.api_key).map_err(ApiError::invalid_request)?;
    let cipher = state
        .vendor_cipher
        .as_deref()
        .ok_or_else(ApiError::unavailable)?;

    backfill_endpoint_credentials(&state, &vendor_meta.api_base).await?;

    let hint = CredentialCipher::safe_credential_hint(normalized);
    let fingerprint = cipher.credential_equality_token(
        access_scope,
        personal_owner,
        &vendor_meta.api_base,
        normalized,
    );
    let job_id = Uuid::new_v4();
    let candidate_ciphertext = cipher
        .seal_job_candidate(job_id, id, input.expected_revision, normalized)
        .map_err(ApiError::invalid_request)?;
    let scope_key = request_scope_key(access_scope, personal_owner, &id.to_string());

    let begin = state
        .store
        .begin_replace_job(niu_storage::ReplaceBeginInput {
            job_id,
            vendor_id: id,
            expected_revision: input.expected_revision,
            request_scope_key: scope_key,
            idempotency_key,
            lease_owner: worker_lease_owner("http-replace"),
            lease_seconds: JOB_LEASE_SECONDS,
            candidate_ciphertext,
            candidate_hint: hint.clone(),
            candidate_fingerprint: fingerprint.clone(),
        })
        .await
        .map_err(ApiError::from_store)?;

    match begin {
        niu_storage::ReplaceBeginOutcome::Idempotent { vendor, job } => Ok((
            StatusCode::OK,
            Json(json!({
                "outcome": "idempotent",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ReplaceBeginOutcome::Duplicate { vendor } => Ok((
            StatusCode::OK,
            Json(json!({
                "outcome": "duplicate",
                "duplicate": true,
                "data": vendor
            })),
        )
            .into_response()),
        niu_storage::ReplaceBeginOutcome::InProgress { job, vendor } => Ok((
            StatusCode::ACCEPTED,
            Json(json!({
                "outcome": "in_progress",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ReplaceBeginOutcome::Started {
            job_id,
            lease_generation,
            vendor: _,
            reclaimed,
            stage,
        } => {
            if reclaimed
                && let Some(reconciled) = state
                    .store
                    .reconcile_replace_job_before_probe(
                        job_id,
                        lease_generation,
                        id,
                        input.expected_revision,
                        &fingerprint,
                    )
                    .await
                    .map_err(ApiError::from_store)?
            {
                return match reconciled {
                    niu_storage::ReplaceSwapOutcome::Replaced {
                        vendor,
                        reauthorized_offers,
                    } => Ok((
                        StatusCode::OK,
                        Json(json!({
                            "outcome": "replaced",
                            "data": vendor,
                            "reauthorized_offers": reauthorized_offers
                        })),
                    )
                        .into_response()),
                    niu_storage::ReplaceSwapOutcome::Duplicate { vendor } => Ok((
                        StatusCode::OK,
                        Json(json!({
                            "outcome": "duplicate",
                            "duplicate": true,
                            "data": vendor
                        })),
                    )
                        .into_response()),
                    niu_storage::ReplaceSwapOutcome::StaleRevision
                    | niu_storage::ReplaceSwapOutcome::Superseded
                    | niu_storage::ReplaceSwapOutcome::VerificationIncomplete => {
                        Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                    }
                };
            }

            let active_models = state
                .store
                .vendor_active_models_for_verification(id)
                .await
                .map_err(ApiError::from_store)?;

            let outcome = if stage == "verify_credential" {
                verify_credential_and_active_workload(
                    &state,
                    job_id,
                    lease_generation,
                    id,
                    input.expected_revision,
                    Some(&fingerprint),
                    "replace",
                    &integration_type,
                    &vendor_meta.adapter,
                    &vendor_meta.api_base,
                    normalized,
                    &active_models,
                    1,
                )
                .await
            } else {
                VerifyOutcome::Verified
            };

            match outcome {
                VerifyOutcome::DefinitiveRejection { code, message } => {
                    let unchanged = state
                        .store
                        .fail_replace_job_definitive(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            code,
                            message,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok(rejected_response(code, message, unchanged))
                }
                VerifyOutcome::Verified => {
                    state
                        .store
                        .mark_credential_job_verified(job_id, lease_generation)
                        .await
                        .map_err(ApiError::from_store)?;
                    let new_ciphertext = cipher
                        .seal(id, normalized)
                        .map_err(ApiError::invalid_request)?;
                    let swap = state
                        .store
                        .complete_replace_job_swap(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            new_ciphertext,
                            hint.as_deref(),
                            &fingerprint,
                            actor,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    match swap {
                        niu_storage::ReplaceSwapOutcome::Replaced {
                            vendor,
                            reauthorized_offers,
                        } => {
                            crate::vendors::publication::invalidate_local_snapshot();
                            super::discovery::trigger_vendor_discovery(&state, id).await;
                            Ok((
                                StatusCode::OK,
                                Json(json!({
                                    "outcome": "replaced",
                                    "data": vendor,
                                    "reauthorized_offers": reauthorized_offers
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::ReplaceSwapOutcome::Duplicate { vendor } => Ok((
                            StatusCode::OK,
                            Json(json!({
                                "outcome": "duplicate",
                                "duplicate": true,
                                "data": vendor
                            })),
                        )
                            .into_response()),
                        niu_storage::ReplaceSwapOutcome::VerificationIncomplete => {
                            let unchanged = state
                                .store
                                .hold_replace_job_uncertain(
                                    job_id,
                                    lease_generation,
                                    id,
                                    input.expected_revision,
                                    niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                                    niu_storage::UNCERTAIN_PROBE_REPLACE_MESSAGE,
                                )
                                .await
                                .map_err(ApiError::from_store)?;
                            Ok((
                                StatusCode::ACCEPTED,
                                Json(json!({
                                    "outcome": "verification_uncertain",
                                    "data": unchanged,
                                    "job_id": job_id,
                                    "error": {
                                        "type": niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                                        "message": niu_storage::UNCERTAIN_PROBE_REPLACE_MESSAGE
                                    }
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::ReplaceSwapOutcome::StaleRevision
                        | niu_storage::ReplaceSwapOutcome::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::TransientError {
                    code,
                    message,
                    retry_after_seconds,
                } => {
                    let updated = state
                        .store
                        .defer_replace_job_transient(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            code,
                            message,
                            retry_after_seconds,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "pending_verification",
                            "data": updated,
                            "job_id": job_id
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::UncertainExecution { code, message } => {
                    let unchanged = state
                        .store
                        .hold_replace_job_uncertain(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            code,
                            message,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "verification_uncertain",
                            "data": unchanged,
                            "job_id": job_id,
                            "error": { "type": code, "message": message }
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::BatchContinue => {
                    let updated = state
                        .store
                        .continue_credential_job_next_batch(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            5,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "pending_verification",
                            "data": updated,
                            "job_id": job_id
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::StaleOrSuperseded => {
                    Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                }
            }
        }
    }
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/impact",
///   "method": "get",
///   "operation": {
///     "operationId": "getVendorPauseImpact",
///     "summary": "Inspect live model impact and automatic sibling takeover before pausing one API key",
///     "description": "Platform administration required. Computes real live coverage from remaining active sibling keys and route pools so operators see exact interrupted vs automatically taken-over models before authorizing a pause.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}}
///     ],
///     "responses": {
///       "200": {
///         "description": "Live pause impact report wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "connection_id",
///                     "enabled",
///                     "revision",
///                     "remaining_active_keys",
///                     "automatic_takeover",
///                     "taken_over_models",
///                     "interrupted_models",
///                     "total_impacted_models"
///                   ],
///                   "properties": {
///                     "connection_id": {"type": "string", "format": "uuid"},
///                     "name": {"type": "string"},
///                     "key_ordinal": {"type": ["integer", "null"]},
///                     "credential_hint": {"type": ["string", "null"]},
///                     "enabled": {"type": "boolean"},
///                     "revision": {"type": "integer", "minimum": 1},
///                     "remaining_active_keys": {"type": "integer", "minimum": 0},
///                     "automatic_takeover": {"type": "boolean"},
///                     "automatic_takeover_keys": {"type": "array", "items": {"type": "object"}},
///                     "taken_over_models": {"type": "array", "items": {"type": "object"}},
///                     "interrupted_models": {"type": "array", "items": {"type": "object"}},
///                     "total_impacted_models": {"type": "integer", "minimum": 0}
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Connection does not exist."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn pause_impact(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let impact = state
        .store
        .vendor_pause_impact(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": impact })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/pause",
///   "method": "post",
///   "operation": {
///     "operationId": "pauseVendorKey",
///     "summary": "Pause one provider API key atomically",
///     "description": "Platform administration required. Disables dispatch on this API key under optimistic revision fencing, cancels any open replace/resume background jobs, and erases pending candidate ciphertext while preserving history and sibling keys.",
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
///             "required": ["expected_revision"],
///             "properties": {
///               "expected_revision": {"type": "integer", "minimum": 1},
///               "allow_interruption": {"type": "boolean", "description": "Set false when preview showed zero interrupted models so concurrent sibling pauses fail closed with 409 and fresh impact."},
///               "confirmed_interrupted_models": {"type": "array", "items": {"type": "string"}, "description": "Exact interrupted model IDs confirmed by the operator; if live eligibility changed and new models would be interrupted, fails closed with 409."}
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Paused connection metadata wrapped in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {"$ref": "#/components/schemas/Vendor"}
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid revision."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Connection does not exist."},
///       "409": {"description": "Stale revision or live takeover coverage changed concurrently (`pause_impact_changed`)."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn pause_vendor_key(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<PauseKeyInput>,
) -> Result<Response, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    if state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .is_none()
    {
        return Err(ApiError::not_found());
    }
    match state
        .store
        .pause_vendor_atomic(
            id,
            input.expected_revision,
            input.allow_interruption,
            input.confirmed_interrupted_models.as_deref(),
        )
        .await
        .map_err(ApiError::from_store)?
    {
        niu_storage::PauseVendorOutcome::Paused { vendor } => {
            let _ = state.store.pause_vendor_discovery(id).await;
            Ok((StatusCode::OK, Json(json!({ "data": vendor }))).into_response())
        }
        niu_storage::PauseVendorOutcome::ImpactChanged { impact } => Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": {
                    "type": "pause_impact_changed",
                    "message": "Live failover coverage changed before pause could complete; review the updated impact before confirming."
                },
                "data": impact
            })),
        )
            .into_response()),
    }
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/resume",
///   "method": "post",
///   "operation": {
///     "operationId": "resumeVendorKey",
///     "summary": "Revalidate and resume one paused provider API key",
///     "description": "Platform administration required. Performs bounded private upstream credential verification and active-model access validation before restoring dispatch. Reports the impacted credential and recovered models on success; keeps the key paused on definitive rejection or schedules automatic background retry on transient failure.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "id", "in": "path", "required": true, "schema": {"type": "string", "format": "uuid"}},
///       {"name": "Idempotency-Key", "in": "header", "required": false, "schema": {"type": "string", "minLength": 1, "maxLength": 128}}
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expected_revision"],
///             "properties": {
///               "expected_revision": {"type": "integer", "minimum": 1}
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Key revalidated and resumed.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome", "data"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["resumed", "idempotent"]},
///                 "data": {"$ref": "#/components/schemas/Vendor"},
///                 "reauthorized_offers": {"type": "integer", "minimum": 0},
///                 "recovered_models": {"type": "array", "items": {"type": "string"}},
///                 "job": {"type": ["object", "null"]}
///               }
///             }
///           }
///         }
///       },
///       "202": {
///         "description": "Resume revalidation is in progress or deferred for automatic retry while the key stays paused.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["outcome"],
///               "properties": {
///                 "outcome": {"type": "string", "enum": ["in_progress", "pending_verification", "verification_uncertain"]},
///                 "data": {"type": ["object", "null"]},
///                 "job": {"type": ["object", "null"]},
///                 "job_id": {"type": "string", "format": "uuid"}
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid revision or operating mode mismatch."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "Connection does not exist."},
///       "409": {"description": "Stale revision or missing credential."},
///       "422": {"description": "Upstream provider definitively rejected the stored API key; key remains paused."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn resume_vendor_key(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<RevisionInput>,
) -> Result<Response, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let idempotency_key = idempotency_key_header(&headers)?;
    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    let actor = match auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    };

    let (vendor_meta, _provider_id, personal_owner, access_scope, integration_type) = state
        .store
        .vendor_scope_metadata(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;

    let directly_funded = personal_owner.is_some();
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

    let ciphertext = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::Conflict))?;
    let cipher = state
        .vendor_cipher
        .as_deref()
        .ok_or_else(ApiError::unavailable)?;
    let stored_secret = cipher
        .open(id, &ciphertext)
        .map_err(|_| ApiError::unavailable())?;

    let job_id = Uuid::new_v4();
    let scope_key = request_scope_key(access_scope, personal_owner, &id.to_string());
    let begin = state
        .store
        .begin_resume_job(
            job_id,
            id,
            input.expected_revision,
            &scope_key,
            idempotency_key.as_deref(),
            &worker_lease_owner("http-resume"),
            JOB_LEASE_SECONDS,
        )
        .await
        .map_err(ApiError::from_store)?;

    match begin {
        niu_storage::ResumeBeginOutcome::Idempotent { vendor, job } => Ok((
            StatusCode::OK,
            Json(json!({
                "outcome": "idempotent",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ResumeBeginOutcome::InProgress { vendor, job } => Ok((
            StatusCode::ACCEPTED,
            Json(json!({
                "outcome": "in_progress",
                "data": vendor,
                "job": job
            })),
        )
            .into_response()),
        niu_storage::ResumeBeginOutcome::Started {
            job_id,
            lease_generation,
            reclaimed: _,
            stage,
        } => {
            let active_models = state
                .store
                .vendor_active_models_for_verification(id)
                .await
                .map_err(ApiError::from_store)?;
            let outcome = if stage == "verify_credential" {
                verify_credential_and_active_workload(
                    &state,
                    job_id,
                    lease_generation,
                    id,
                    input.expected_revision,
                    None,
                    "resume",
                    &integration_type,
                    &vendor_meta.adapter,
                    &vendor_meta.api_base,
                    &stored_secret,
                    &active_models,
                    1,
                )
                .await
            } else {
                VerifyOutcome::Verified
            };

            match outcome {
                VerifyOutcome::Verified => {
                    state
                        .store
                        .mark_credential_job_verified(job_id, lease_generation)
                        .await
                        .map_err(ApiError::from_store)?;
                    let resumed = state
                        .store
                        .complete_enable_job_atomic(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            actor,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    match resumed {
                        niu_storage::ResumeOutcome::Resumed {
                            vendor,
                            reauthorized_offers,
                        } => {
                            super::discovery::trigger_vendor_discovery(&state, id).await;
                            let recovered_models = state
                                .store
                                .vendor_served_model_ids(id)
                                .await
                                .unwrap_or_default();
                            Ok((
                                StatusCode::OK,
                                Json(json!({
                                    "outcome": "resumed",
                                    "data": vendor,
                                    "reauthorized_offers": reauthorized_offers,
                                    "recovered_models": recovered_models
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::ResumeOutcome::VerificationIncomplete => {
                            let vendor = state
                                .store
                                .hold_enable_job_uncertain(
                                    job_id,
                                    lease_generation,
                                    id,
                                    input.expected_revision,
                                    niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                                    niu_storage::UNCERTAIN_PROBE_RESUME_MESSAGE,
                                )
                                .await
                                .map_err(ApiError::from_store)?;
                            Ok((
                                StatusCode::ACCEPTED,
                                Json(json!({
                                    "outcome": "verification_uncertain",
                                    "data": vendor,
                                    "job_id": job_id,
                                    "error": {
                                        "type": niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                                        "message": niu_storage::UNCERTAIN_PROBE_RESUME_MESSAGE
                                    }
                                })),
                            )
                                .into_response())
                        }
                        niu_storage::ResumeOutcome::StaleRevision
                        | niu_storage::ResumeOutcome::Superseded => {
                            Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                        }
                    }
                }
                VerifyOutcome::DefinitiveRejection { code, message } => {
                    let vendor = state
                        .store
                        .fail_enable_job(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            false,
                            code,
                            message,
                            0,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok(rejected_response(code, message, vendor))
                }
                VerifyOutcome::TransientError {
                    code,
                    message,
                    retry_after_seconds,
                } => {
                    let vendor = state
                        .store
                        .fail_enable_job(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            true,
                            code,
                            message,
                            retry_after_seconds,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "pending_verification",
                            "data": vendor,
                            "job_id": job_id
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::UncertainExecution { code, message } => {
                    let vendor = state
                        .store
                        .hold_enable_job_uncertain(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            code,
                            message,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "verification_uncertain",
                            "data": vendor,
                            "job_id": job_id,
                            "error": { "type": code, "message": message }
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::BatchContinue => {
                    let vendor = state
                        .store
                        .continue_credential_job_next_batch(
                            job_id,
                            lease_generation,
                            id,
                            input.expected_revision,
                            5,
                        )
                        .await
                        .map_err(ApiError::from_store)?;
                    Ok((
                        StatusCode::ACCEPTED,
                        Json(json!({
                            "outcome": "pending_verification",
                            "data": vendor,
                            "job_id": job_id
                        })),
                    )
                        .into_response())
                }
                VerifyOutcome::StaleOrSuperseded => {
                    Err(ApiError::from_store(niu_storage::StoreError::Conflict))
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobLookupQuery {
    pub operation: String,
    pub idempotency_key: String,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub connection_id: Option<Uuid>,
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/jobs",
///   "method": "get",
///   "operation": {
///     "operationId": "lookupProviderCredentialJob",
///     "summary": "Look up one provider credential job by idempotency key for read-only reconciliation",
///     "description": "Platform administration required. Strictly read-only lookup scoped to the caller's authorized access scope and target preset or connection. Returns queued, running, transient_error, succeeded, failed, or canceled job metadata without mutating state or re-sending probes.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {"name": "operation", "in": "query", "required": true, "schema": {"type": "string", "enum": ["connect", "replace", "resume"]}},
///       {"name": "idempotency_key", "in": "query", "required": true, "schema": {"type": "string", "minLength": 1, "maxLength": 128}},
///       {"name": "preset", "in": "query", "required": false, "schema": {"type": "string", "minLength": 1, "maxLength": 64}},
///       {"name": "connection_id", "in": "query", "required": false, "schema": {"type": "string", "format": "uuid"}}
///     ],
///     "responses": {
///       "200": {
///         "description": "Matched job and associated connection snapshot (if created).",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {"type": "object"},
///                 "vendor": {"type": ["object", "null"]}
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid operation, target, or idempotency key."},
///       "401": {"description": "Invalid or expired administrative credential."},
///       "403": {"description": "Platform administration permission required."},
///       "404": {"description": "No matching job recorded in this scope."}
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn lookup_credential_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<JobLookupQuery>,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    let idem = query.idempotency_key.trim();
    if idem.is_empty() || idem.len() > 128 || idem.chars().any(char::is_control) {
        return Err(ApiError::invalid_request(
            "idempotency_key must be 1 to 128 printable characters",
        ));
    }

    let scope_key = match query.operation.as_str() {
        "connect" => {
            let preset_id = query
                .preset
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ApiError::invalid_request("preset is required for connect lookup")
                })?;
            let adapter =
                crate::providers::adapters::find(preset_id).ok_or_else(ApiError::not_found)?;
            let default_org_id = if state.operating_mode == crate::state::OperatingMode::Internal
                && matches!(auth, crate::state::AdminAuthorization::Installation)
            {
                Some(
                    state
                        .store
                        .default_workspace()
                        .await
                        .map_err(ApiError::from_store)?
                        .organization_id,
                )
            } else {
                None
            };
            let (_actor, access_scope, personal_owner) =
                resolve_actor_and_scope(&auth, state.operating_mode, default_org_id);
            request_scope_key(access_scope, personal_owner, adapter.descriptor().id)
        }
        "replace" | "resume" => {
            let conn_id = query.connection_id.ok_or_else(|| {
                ApiError::invalid_request("connection_id is required for replace/resume lookup")
            })?;
            let (_, _, personal_owner, access_scope, _) = state
                .store
                .vendor_scope_metadata(conn_id)
                .await
                .map_err(ApiError::from_store)?
                .ok_or_else(ApiError::not_found)?;
            request_scope_key(access_scope, personal_owner, &conn_id.to_string())
        }
        _ => {
            return Err(ApiError::invalid_request(
                "operation must be connect, replace, or resume",
            ));
        }
    };

    let Some((job, vendor)) = state
        .store
        .lookup_credential_job_by_idempotency_key(&scope_key, &query.operation, idem)
        .await
        .map_err(ApiError::from_store)?
    else {
        return Err(ApiError::not_found());
    };

    Ok(Json(json!({
        "data": job,
        "vendor": vendor
    })))
}

/// Process one bounded batch of due or lease-expired credential jobs (including
/// crashed first-time `connect`, deferred `connect`, `replace`, and `resume`).
/// Exposed `pub(crate)` so integration tests can drive recovery deterministically.
pub(crate) async fn process_due_credential_jobs(state: &AppState, lease_owner: &str) -> usize {
    let Some(cipher) = state.vendor_cipher.as_deref() else {
        return 0;
    };
    let claimed = match state
        .store
        .claim_due_credential_jobs(lease_owner, JOB_LEASE_SECONDS, 10)
        .await
    {
        Ok(jobs) => jobs,
        Err(_) => {
            tracing::warn!("Could not claim due provider credential jobs");
            return 0;
        }
    };
    let count = claimed.len();
    for job in claimed {
        match job.operation.as_str() {
            "connect" if job.vendor_id.is_none() => {
                process_uncreated_connect_job(state, cipher, job).await;
            }
            "replace" => {
                process_replace_job(state, cipher, job).await;
            }
            "connect" | "resume" => {
                process_enable_job(state, cipher, job).await;
            }
            _ => {}
        }
    }
    count
}

async fn process_uncreated_connect_job(
    state: &AppState,
    cipher: &CredentialCipher,
    job: niu_storage::ClaimedCredentialJob,
) {
    let (Some(preset_id), Some(adapter_proto), Some(api_base), Some(ciphertext), Some(fp)) = (
        job.preset_id.as_deref(),
        job.adapter.as_deref(),
        job.api_base.as_deref(),
        job.candidate_ciphertext.as_deref(),
        job.candidate_fingerprint.as_deref(),
    ) else {
        let _ = state
            .store
            .fail_preset_connect_job_definitive(
                job.id,
                job.lease_generation,
                "recovery_metadata_missing",
                "Pending key verification could not be recovered because metadata was incomplete.",
            )
            .await;
        return;
    };

    // Reconcile local durable state BEFORE touching upstream.
    if let Ok(Some(_)) = state
        .store
        .reconcile_connect_job_before_probe(job.id, job.lease_generation, fp)
        .await
    {
        return;
    }

    let Ok(secret) = cipher.open_connect_job_candidate(
        job.id,
        job.access_scope,
        job.personal_organization_id,
        preset_id,
        api_base,
        ciphertext,
    ) else {
        let _ = state
            .store
            .fail_preset_connect_job_definitive(
                job.id,
                job.lease_generation,
                "candidate_unreadable",
                "Pending key verification could not authenticate its stored candidate.",
            )
            .await;
        return;
    };

    let (preset_name, preset_website) = crate::providers::adapters::find(preset_id)
        .map(|a| {
            let d = a.descriptor();
            (d.name.to_owned(), d.website.to_owned())
        })
        .unwrap_or_else(|| (preset_id.to_owned(), String::new()));

    let outcome = if job.stage == "verify_credential" {
        verify_upstream_credential(
            state,
            preset_id,
            adapter_proto,
            api_base,
            &secret,
            &[],
            job.attempt_count,
        )
        .await
    } else {
        VerifyOutcome::Verified
    };

    match outcome {
        VerifyOutcome::DefinitiveRejection { code, message } => {
            let _ = state
                .store
                .fail_preset_connect_job_definitive(job.id, job.lease_generation, code, message)
                .await;
        }
        VerifyOutcome::Verified => {
            if state
                .store
                .mark_credential_job_verified(job.id, job.lease_generation)
                .await
                .is_err()
            {
                return;
            }
            let vendor_id = Uuid::new_v4();
            let Ok(vendor_ciphertext) = cipher.seal(vendor_id, &secret) else {
                return;
            };
            if let Ok(niu_storage::PresetConnectCommit::Created { .. }) = state
                .store
                .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                    job_id: job.id,
                    expected_lease_generation: job.lease_generation,
                    preset_id: preset_id.to_owned(),
                    preset_name,
                    preset_website,
                    adapter: adapter_proto.to_owned(),
                    api_base: api_base.to_owned(),
                    provider_id_hint: job.provider_id,
                    personal_owner: job.personal_organization_id,
                    access_scope: job.access_scope,
                    vendor_id,
                    credential_ciphertext: vendor_ciphertext,
                    credential_hint: job.candidate_hint,
                    credential_fingerprint: fp.to_vec(),
                    verified: true,
                    unverified_open_catalog: false,
                    transient_error_code: None,
                    transient_error_message: None,
                    retry_after_seconds: None,
                })
                .await
            {
                super::discovery::trigger_vendor_discovery(state, vendor_id).await;
            }
        }
        VerifyOutcome::TransientError {
            code,
            message,
            retry_after_seconds,
        } => {
            let vendor_id = Uuid::new_v4();
            let Ok(vendor_ciphertext) = cipher.seal(vendor_id, &secret) else {
                return;
            };
            let _ = state
                .store
                .commit_preset_connect_atomic(niu_storage::PresetConnectCommitInput {
                    job_id: job.id,
                    expected_lease_generation: job.lease_generation,
                    preset_id: preset_id.to_owned(),
                    preset_name,
                    preset_website,
                    adapter: adapter_proto.to_owned(),
                    api_base: api_base.to_owned(),
                    provider_id_hint: job.provider_id,
                    personal_owner: job.personal_organization_id,
                    access_scope: job.access_scope,
                    vendor_id,
                    credential_ciphertext: vendor_ciphertext,
                    credential_hint: job.candidate_hint,
                    credential_fingerprint: fp.to_vec(),
                    verified: false,
                    unverified_open_catalog: false,
                    transient_error_code: Some(code.to_owned()),
                    transient_error_message: Some(message.to_owned()),
                    retry_after_seconds: Some(retry_after_seconds),
                })
                .await;
        }
        VerifyOutcome::UncertainExecution { code, message } => {
            let _ = state
                .store
                .fail_preset_connect_job_definitive(job.id, job.lease_generation, code, message)
                .await;
        }
        VerifyOutcome::BatchContinue | VerifyOutcome::StaleOrSuperseded => {}
    }
}

async fn process_replace_job(
    state: &AppState,
    cipher: &CredentialCipher,
    job: niu_storage::ClaimedCredentialJob,
) {
    let (Some(vendor_id), Some(expected_rev), Some(ciphertext), Some(fp)) = (
        job.vendor_id,
        job.expected_vendor_revision,
        job.candidate_ciphertext.as_deref(),
        job.candidate_fingerprint.as_deref(),
    ) else {
        return;
    };

    // Reconcile local durable state BEFORE touching upstream.
    if let Ok(Some(_)) = state
        .store
        .reconcile_replace_job_before_probe(
            job.id,
            job.lease_generation,
            vendor_id,
            expected_rev,
            fp,
        )
        .await
    {
        return;
    }

    let Ok(Some((vendor_meta, _, _, _, integration_type))) =
        state.store.vendor_scope_metadata(vendor_id).await
    else {
        return;
    };
    let Ok(secret) = cipher.open_job_candidate(job.id, vendor_id, expected_rev, ciphertext) else {
        let _ = state
            .store
            .fail_replace_job_definitive(
                job.id,
                job.lease_generation,
                vendor_id,
                expected_rev,
                "candidate_unreadable",
                "Pending replacement could not authenticate its stored candidate; existing key remains active.",
            )
            .await;
        return;
    };

    let Ok(active_models) = state
        .store
        .vendor_active_models_for_verification(vendor_id)
        .await
    else {
        return;
    };

    let outcome = if job.stage == "verify_credential" {
        verify_credential_and_active_workload(
            state,
            job.id,
            job.lease_generation,
            vendor_id,
            expected_rev,
            Some(fp),
            "replace",
            &integration_type,
            &vendor_meta.adapter,
            &vendor_meta.api_base,
            &secret,
            &active_models,
            job.attempt_count,
        )
        .await
    } else {
        VerifyOutcome::Verified
    };

    match outcome {
        VerifyOutcome::Verified => {
            if state
                .store
                .mark_credential_job_verified(job.id, job.lease_generation)
                .await
                .is_err()
            {
                return;
            }
            let Ok(new_ciphertext) = cipher.seal(vendor_id, &secret) else {
                return;
            };
            match state
                .store
                .complete_replace_job_swap(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    new_ciphertext,
                    job.candidate_hint.as_deref(),
                    fp,
                    niu_storage::OperatorAuditActor::Installation,
                )
                .await
            {
                Ok(niu_storage::ReplaceSwapOutcome::Replaced { .. }) => {
                    crate::vendors::publication::invalidate_local_snapshot();
                    super::discovery::trigger_vendor_discovery(state, vendor_id).await;
                }
                Ok(niu_storage::ReplaceSwapOutcome::VerificationIncomplete) => {
                    let _ = state
                        .store
                        .hold_replace_job_uncertain(
                            job.id,
                            job.lease_generation,
                            vendor_id,
                            expected_rev,
                            niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                            niu_storage::UNCERTAIN_PROBE_REPLACE_MESSAGE,
                        )
                        .await;
                }
                _ => {}
            }
        }
        VerifyOutcome::DefinitiveRejection { code, message } => {
            let _ = state
                .store
                .fail_replace_job_definitive(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    code,
                    message,
                )
                .await;
        }
        VerifyOutcome::TransientError {
            code,
            message,
            retry_after_seconds,
        } => {
            let _ = state
                .store
                .defer_replace_job_transient(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    code,
                    message,
                    retry_after_seconds,
                )
                .await;
        }
        VerifyOutcome::UncertainExecution { code, message } => {
            let _ = state
                .store
                .hold_replace_job_uncertain(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    code,
                    message,
                )
                .await;
        }
        VerifyOutcome::BatchContinue => {
            let _ = state
                .store
                .continue_credential_job_next_batch(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    5,
                )
                .await;
        }
        VerifyOutcome::StaleOrSuperseded => {}
    }
}

async fn process_enable_job(
    state: &AppState,
    cipher: &CredentialCipher,
    job: niu_storage::ClaimedCredentialJob,
) {
    let (Some(vendor_id), Some(expected_rev)) = (job.vendor_id, job.expected_vendor_revision)
    else {
        return;
    };
    let Ok(Some((vendor_meta, _, _, _, integration_type))) =
        state.store.vendor_scope_metadata(vendor_id).await
    else {
        return;
    };
    if vendor_meta.revision != expected_rev {
        let _ = state
            .store
            .complete_enable_job_atomic(
                job.id,
                job.lease_generation,
                vendor_id,
                expected_rev,
                niu_storage::OperatorAuditActor::Installation,
            )
            .await;
        return;
    }
    let Ok(Some(ciphertext)) = state.store.vendor_credential_ciphertext(vendor_id).await else {
        return;
    };
    if ciphertext.is_empty() {
        return;
    }
    let Ok(secret) = cipher.open(vendor_id, &ciphertext) else {
        return;
    };

    let Ok(active_models) = state
        .store
        .vendor_active_models_for_verification(vendor_id)
        .await
    else {
        return;
    };

    let outcome = if job.stage == "verify_credential" {
        verify_credential_and_active_workload(
            state,
            job.id,
            job.lease_generation,
            vendor_id,
            expected_rev,
            None,
            &job.operation,
            &integration_type,
            &vendor_meta.adapter,
            &vendor_meta.api_base,
            &secret,
            &active_models,
            job.attempt_count,
        )
        .await
    } else {
        VerifyOutcome::Verified
    };

    match outcome {
        VerifyOutcome::Verified => {
            if state
                .store
                .mark_credential_job_verified(job.id, job.lease_generation)
                .await
                .is_err()
            {
                return;
            }
            if let Ok(niu_storage::ResumeOutcome::VerificationIncomplete) = state
                .store
                .complete_enable_job_atomic(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    niu_storage::OperatorAuditActor::Installation,
                )
                .await
            {
                let _ = state
                    .store
                    .hold_enable_job_uncertain(
                        job.id,
                        job.lease_generation,
                        vendor_id,
                        expected_rev,
                        niu_storage::UNCERTAIN_PROBE_ERROR_CODE,
                        niu_storage::UNCERTAIN_PROBE_RESUME_MESSAGE,
                    )
                    .await;
            }
        }
        VerifyOutcome::DefinitiveRejection { code, message } => {
            let _ = state
                .store
                .fail_enable_job(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    false,
                    code,
                    message,
                    0,
                )
                .await;
        }
        VerifyOutcome::TransientError {
            code,
            message,
            retry_after_seconds,
        } => {
            let _ = state
                .store
                .fail_enable_job(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    true,
                    code,
                    message,
                    retry_after_seconds,
                )
                .await;
        }
        VerifyOutcome::UncertainExecution { code, message } => {
            let _ = state
                .store
                .hold_enable_job_uncertain(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    code,
                    message,
                )
                .await;
        }
        VerifyOutcome::BatchContinue => {
            let _ = state
                .store
                .continue_credential_job_next_batch(
                    job.id,
                    job.lease_generation,
                    vendor_id,
                    expected_rev,
                    5,
                )
                .await;
        }
        VerifyOutcome::StaleOrSuperseded => {}
    }
}

/// Spawn the bounded background recovery worker that reclaims expired leases
/// and executes due credential verification retries across restarts.
pub(crate) fn spawn_worker(
    state: &AppState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> Option<tokio::task::JoinHandle<()>> {
    state.vendor_cipher.as_ref()?;
    let worker_state = state.clone();
    let lease_owner = worker_lease_owner("bg-credential-worker");
    Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval(WORKER_POLL_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = shutdown.changed() => break,
            }
            if *shutdown.borrow() {
                break;
            }
            let _ = process_due_credential_jobs(&worker_state, &lease_owner).await;
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesafe_decision_probe_requires_model_typed_question_and_verified_answer_and_usage() {
        let model = niu_storage::ActiveModelVerificationTarget {
            alias: "typesafe/jev-1.15".into(),
            upstream_model: "jev-1.15".into(),
            vendor_model_revision: 1,
            supports_embeddings: false,
            is_video_only: false,
            provider_id: None,
            offer_id: None,
            offer_revision_id: None,
            qualification_review_id: None,
            authorization_id: None,
            currency: "USD".into(),
            prompt_rate: Some(42_000),
            completion_rate: Some(0),
        };
        let spec =
            build_execution_probe_spec("typesafe", "openai", "https://api.typesafe.ai/v1", &model);
        assert_eq!(spec.probe_kind, "decision");
        assert_eq!(spec.url, "https://api.typesafe.ai/v1/systemone");
        assert_eq!(spec.payload["model"], "jev-1.15");
        assert_eq!(spec.payload["questions"]["ready"]["type"], "noul");
        assert!(
            spec.payload["questions"]["ready"]["instructions"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );

        // Arbitrary non-empty object MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"ok": true})
        ));
        // Missing model MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"answers":{"ready":{"type":"noul","noul":0.95}},"usage":{"input_tokens":10,"output_tokens":0}})
        ));
        // Wrong model MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"gpt-4o","answers":{"ready":{"type":"noul","noul":0.95}},"usage":{"input_tokens":10,"output_tokens":0}})
        ));
        // Missing required `answers.ready.type` MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"noul":0.95}},"usage":{"input_tokens":10,"output_tokens":0}})
        ));
        // Wrong answer type MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"choice","choice":"yes"}},"usage":{"input_tokens":10,"output_tokens":0}})
        ));
        // Missing usage MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"noul","noul":0.95}}})
        ));
        // Missing required `usage.output_tokens` MUST fail.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"noul","noul":0.95}},"usage":{"input_tokens":10}})
        ));
        // Without a G1-verified alias binding, prefix-only version mismatch MUST NOT silently equate two versions.
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-latest",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"noul","noul":0.98}},"usage":{"input_tokens":14,"output_tokens":0}})
        ));
        // With a G1-verified binding for the alias (`jev-latest` -> `jev-1.15`), exact bound model passes,
        // while silent drift to `jev-2.0` MUST fail!
        assert!(check_execution_proof(
            "decision",
            "openai",
            "jev-latest",
            Some("jev-1.15"),
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"noul","noul":0.98}},"usage":{"input_tokens":14,"output_tokens":0}})
        ));
        assert!(!check_execution_proof(
            "decision",
            "openai",
            "jev-latest",
            Some("jev-1.15"),
            &json!({"model":"jev-2.0","answers":{"ready":{"type":"noul","noul":0.98}},"usage":{"input_tokens":14,"output_tokens":0}})
        ));
        // Valid response with matching model, required typed noul answer, and complete usage passes.
        assert!(check_execution_proof(
            "decision",
            "openai",
            "jev-1.15",
            None,
            &json!({"model":"jev-1.15","answers":{"ready":{"type":"noul","noul":0.98}},"usage":{"input_tokens":14,"output_tokens":0}})
        ));

        // TypeSafe `/models` parsing reads `models[].name` (per https://docs.typesafe.ai/api/list-models)
        // and does NOT misparse OpenAI-only `data[].id` payloads.
        assert_eq!(
            select_verification_profile("typesafe", "openai", "https://api.typesafe.ai/v1"),
            VerificationProfile::TypeSafe
        );
        let ts_models = extract_typesafe_model_ids(&json!({
            "models": [
                { "name": "jev-1.15", "description": "Decision model" },
                { "name": "jev-latest", "description": "Latest alias" }
            ]
        }))
        .expect("TypeSafe models[].name payload must parse");
        assert!(ts_models.contains("jev-1.15"));
        assert!(ts_models.contains("jev-latest"));
        assert!(extract_typesafe_model_ids(&json!({ "data": [{ "id": "jev-1.15" }] })).is_none());

        // Gemini usage extraction reuses `parse_usage_metadata` so `thoughtsTokenCount`
        // is counted and missing usage returns `None` instead of `(0, 0)`.
        assert_eq!(
            extract_probe_token_usage(&json!({
                "usageMetadata": {
                    "promptTokenCount": 10,
                    "toolUsePromptTokenCount": 4,
                    "candidatesTokenCount": 3,
                    "thoughtsTokenCount": 5,
                    "totalTokenCount": 22
                }
            })),
            Some((14, 8))
        );
        assert_eq!(
            extract_probe_token_usage(
                &json!({"candidates": [{"content": {"parts": [{"text": "OK"}]}}]})
            ),
            None
        );
    }
}
