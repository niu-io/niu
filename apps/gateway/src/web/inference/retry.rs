//! One bounded retry driver shared by all supported text protocols.
use super::common::finalize_response;
use crate::{error::ApiError, state::AppState};
use axum::{
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{sync::atomic::Ordering, time::Duration};
use uuid::Uuid;

#[derive(Clone, Default)]
pub(crate) struct ProtocolExtra {
    pub(crate) messages_betas: Option<String>,
    pub(crate) messages_interleaved_thinking: bool,
    pub(crate) generate_content_streaming: bool,
    pub(crate) generate_content_sse: bool,
    pub(crate) request_timeout: Option<Duration>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_with_extra(
    state: AppState,
    principal: niu_storage::Principal,
    headers: HeaderMap,
    body: Value,
    public_model: String,
    protocol: crate::guardrails::input::Protocol,
    requirements: Option<crate::config::ModelRequirements>,
    allow_transport_retry: bool,
    extra: ProtocolExtra,
) -> Result<Response, ApiError> {
    execute_with_extra_and_fallbacks(
        state,
        principal,
        headers,
        body,
        public_model,
        protocol,
        requirements,
        allow_transport_retry,
        extra,
        Vec::new(),
    )
    .await
    .1
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_with_extra_and_fallbacks(
    state: AppState,
    principal: niu_storage::Principal,
    headers: HeaderMap,
    mut body: Value,
    mut public_model: String,
    protocol: crate::guardrails::input::Protocol,
    requirements: Option<crate::config::ModelRequirements>,
    allow_transport_retry: bool,
    extra: ProtocolExtra,
    fallback_models: Vec<String>,
) -> (String, Result<Response, ApiError>) {
    let retry_protocol = match protocol {
        crate::guardrails::input::Protocol::Chat => niu_storage::GatewayRetryProtocol::Chat,
        crate::guardrails::input::Protocol::Responses => {
            niu_storage::GatewayRetryProtocol::Responses
        }
        crate::guardrails::input::Protocol::Messages => niu_storage::GatewayRetryProtocol::Messages,
        crate::guardrails::input::Protocol::GenerateContent => {
            niu_storage::GatewayRetryProtocol::GenerateContent
        }
        _ => return (public_model, Err(ApiError::unavailable())),
    };
    let default_timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
    let request_timeout = extra
        .request_timeout
        .map_or(default_timeout, |bounded| bounded.min(default_timeout));
    let deadline = std::time::Instant::now() + request_timeout;
    state.requests.fetch_add(1, Ordering::Relaxed);
    let mut requirements = requirements.unwrap_or_default();
    requirements.project_id = Some(principal.scope().project_id);
    let mut excluded = Vec::new();
    let mut continuation = None;
    let mut previous_response: Option<Response> = None;
    let mut fallbacks = std::collections::VecDeque::from(fallback_models);
    loop {
        let (resolved_result, prefetched_guardrails) = tokio::join!(
            crate::vendors::resolve_scoped_model_excluding(
                &state,
                principal.scope().organization_id,
                &public_model,
                protocol,
                Some(&requirements),
                &excluded,
            ),
            state
                .store
                .guardrail_snapshot(principal.scope(), principal.key_id()),
        );
        let resolved = match resolved_result {
            Ok(resolved) => resolved,
            Err(error) => {
                if allow_transport_retry
                    && !error.is_region_unavailable()
                    && !deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .is_zero()
                    && (error.is_preexecution_pool_failover_eligible()
                        || previous_response.is_some())
                    && let Some(next_model) = fallbacks.pop_front()
                {
                    public_model = next_model;
                    if let Some(model_field) = body.get_mut("model") {
                        *model_field = serde_json::json!(public_model);
                    }
                    excluded.clear();
                    continuation = None;
                    continue;
                }
                return (
                    public_model,
                    previous_response.map_or_else(|| Err(error), Ok),
                );
            }
        };
        let pooled_key_count = resolved.pooled_key_count;
        let qualified = allow_transport_retry
            && resolved
                .managed_route
                .as_ref()
                .is_some_and(|route| route.pool_alias.is_some() || pooled_key_count > 1);
        let vendor = resolved.managed_route.as_ref().map(|route| route.vendor_id);
        let vendor_revision = resolved
            .managed_route
            .as_ref()
            .map(|route| route.vendor_revision);
        let managed_model_alias = resolved
            .managed_route
            .as_ref()
            .map(|route| route.model_alias.clone());
        let timeout = deadline.saturating_duration_since(std::time::Instant::now());
        if timeout.is_zero() {
            return (
                public_model,
                previous_response.map_or_else(|| Err(ApiError::upstream()), Ok),
            );
        }
        let retry = continuation.or_else(|| {
            qualified.then(|| {
                (
                    Uuid::new_v4(),
                    niu_storage::GatewayRetryAdmission::First {
                        protocol: retry_protocol,
                        deadline,
                    },
                )
            })
        });
        let stream = match protocol {
            crate::guardrails::input::Protocol::GenerateContent => extra.generate_content_streaming,
            _ => body["stream"] == true,
        };
        let request = ProtocolAttempt {
            public_model: &public_model,
            headers: &headers,
            body: body.clone(),
            stream,
            timeout,
            deadline,
            retry,
            resolved,
            prefetched_guardrails: Some(prefetched_guardrails),
            extra: &extra,
        };
        let outcome = match protocol {
            crate::guardrails::input::Protocol::Chat => {
                super::chat::execute_chat_attempt(&state, &principal, request).await
            }
            crate::guardrails::input::Protocol::Responses => {
                super::responses::execute_responses_attempt(&state, &principal, request).await
            }
            crate::guardrails::input::Protocol::Messages => {
                super::messages::execute_messages_attempt(&state, &principal, request).await
            }
            crate::guardrails::input::Protocol::GenerateContent => {
                super::generate_content::execute_generate_content_attempt(
                    &state, &principal, request,
                )
                .await
            }
            _ => return (public_model, Err(ApiError::unavailable())),
        };
        let (dispatch, result) = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                // If an individual pooled key hit its RPM cap before dispatch
                // (transaction rolled back, nothing sent upstream), spill over
                // to another healthy sibling key within the request deadline.
                if error.is_vendor_rate_limited()
                    && continuation.is_none()
                    && pooled_key_count > 1
                    && excluded.len() + 1 < pooled_key_count.min(4)
                    && let Some(vendor_id) = vendor
                {
                    excluded.push(vendor_id);
                    continue;
                }
                if allow_transport_retry
                    && error.is_preexecution_pool_failover_eligible()
                    && !deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .is_zero()
                    && let Some(next_model) = fallbacks.pop_front()
                {
                    public_model = next_model;
                    if let Some(model_field) = body.get_mut("model") {
                        *model_field = serde_json::json!(public_model);
                    }
                    excluded.clear();
                    continuation = None;
                    continue;
                }
                if let Some(previous) = previous_response {
                    // When failover takeover cannot proceed because no alternative
                    // route/credential is available, faithfully preserve the original
                    // upstream response (status, safe body, Retry-After, and attempt headers).
                    if !error.is_key_rate_limited()
                        && (error.is_preexecution_pool_failover_eligible()
                            || error.is_vendor_rate_limited()
                            || error.status() == axum::http::StatusCode::NOT_FOUND
                            || error.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE)
                    {
                        return (public_model, Ok(previous));
                    }
                    let mut response = error.into_response();
                    for name in ["x-niu-operation-id", "x-niu-attempt-id"] {
                        if let Some(value) = previous.headers().get(name) {
                            response.headers_mut().insert(name, value.clone());
                        }
                    }
                    if response.status() == axum::http::StatusCode::TOO_MANY_REQUESTS {
                        super::common::apply_key_rate_limit_headers(
                            &state,
                            principal.scope(),
                            principal.key_id(),
                            response.headers_mut(),
                        )
                        .await;
                    }
                    return (public_model, Ok(response));
                }
                if error.is_key_rate_limited() {
                    let mut response = error.into_response();
                    super::common::apply_key_rate_limit_headers(
                        &state,
                        principal.scope(),
                        principal.key_id(),
                        response.headers_mut(),
                    )
                    .await;
                    return (public_model, Ok(response));
                }
                return (public_model, Err(error));
            }
        };
        let operation = dispatch.operation;
        let attempt = dispatch.attempt;
        let response = finalize_response(&state, dispatch, result).await;
        // Only an immediate confirmed pre-execution rejection is eligible. A
        // returned stream (including any later SSE/transport failure) never
        // reaches this branch.
        let failure = response
            .extensions()
            .get::<niu_storage::RequestFailure>()
            .copied();
        let retry_after = response
            .extensions()
            .get::<crate::error::UpstreamRetryAfterSeconds>()
            .copied()
            .map(|secs| secs.0);
        let is_quota_exhausted = response.status() == axum::http::StatusCode::PAYMENT_REQUIRED
            || response
                .headers()
                .get("x-niu-error-code")
                .and_then(|v| v.to_str().ok())
                == Some("insufficient_quota");
        super::common::record_per_model_health_outcome(
            &state,
            Some(principal.scope()),
            Some(attempt),
            vendor,
            vendor_revision,
            managed_model_alias.as_deref(),
            response.status().is_success(),
            Some(response.status().as_u16()),
            failure,
            retry_after,
            is_quota_exhausted,
        )
        .await;
        if let (Some(vendor_id), Some(retry_after_secs)) = (vendor, retry_after)
            && failure.is_some_and(|f| {
                f.kind == niu_storage::RequestFailureKind::UpstreamHttpError
                    && matches!(f.upstream_http_status, Some(503 | 529))
            })
        {
            let _ = state
                .store
                .record_vendor_retry_after_cooldown_for_revision(
                    vendor_id,
                    vendor_revision,
                    i64::from(retry_after_secs),
                    true,
                    failure.and_then(|f| f.upstream_http_status.map(i32::from)),
                    Some("overloaded"),
                )
                .await;
        }
        let rejected = failure.is_some_and(|failure| {
            (failure.kind == niu_storage::RequestFailureKind::UpstreamHttpError
                && matches!(
                    failure.upstream_http_status,
                    Some(401 | 403 | 404 | 429 | 502 | 503 | 504 | 529)
                ))
                || matches!(
                    failure.kind,
                    niu_storage::RequestFailureKind::UpstreamConnectionError
                        | niu_storage::RequestFailureKind::UpstreamAccountRestricted
                )
                || (failure.kind == niu_storage::RequestFailureKind::UpstreamTimeout
                    && failure.transport_phase
                        == Some(niu_storage::RequestTransportPhase::Connection))
        });
        if rejected
            && qualified
            && continuation.is_none()
            && let Some(vendor_id) = vendor
        {
            excluded.push(vendor_id);
            continuation = Some((
                operation,
                niu_storage::GatewayRetryAdmission::Successor {
                    protocol: retry_protocol,
                    predecessor_id: attempt,
                },
            ));
            previous_response = Some(response);
            continue;
        }
        // Pre-first-byte transparent pool failover to the next healthy candidate
        // when the primary candidate returned a transient upstream error before
        // emitting any body bytes to the client.
        if rejected
            && allow_transport_retry
            && !response.status().is_success()
            && !deadline
                .saturating_duration_since(std::time::Instant::now())
                .is_zero()
            && let Some(next_model) = fallbacks.pop_front()
        {
            public_model = next_model;
            if let Some(model_field) = body.get_mut("model") {
                *model_field = serde_json::json!(public_model);
            }
            excluded.clear();
            continuation = None;
            previous_response = Some(response);
            continue;
        }
        return (public_model, Ok(response));
    }
}

pub(super) struct ProtocolAttempt<'a> {
    pub(super) public_model: &'a str,
    pub(super) headers: &'a HeaderMap,
    pub(super) body: Value,
    pub(super) stream: bool,
    pub(super) timeout: Duration,
    pub(super) deadline: std::time::Instant,
    pub(super) retry: Option<(Uuid, niu_storage::GatewayRetryAdmission)>,
    pub(super) resolved: crate::vendors::ResolvedModel,
    pub(super) prefetched_guardrails:
        Option<Result<Option<niu_storage::GuardrailSnapshot>, niu_storage::StoreError>>,
    pub(super) extra: &'a ProtocolExtra,
}
