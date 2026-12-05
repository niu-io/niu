use axum::{
    http::{HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

/// Retain only canonical server response headers, before consuming any body.
/// A reference-save failure must not turn already dispatched work into a retry.
pub(super) async fn retain_openrouter_reference(
    state: &AppState,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    model: &crate::config::ModelConfig,
    managed: bool,
    headers: &HeaderMap,
) {
    if !managed
        || model.provider != "openrouter"
        || model.endpoint_base().map(|base| base.trim_end_matches('/'))
            != Some("https://openrouter.ai/api/v1")
    {
        return;
    }
    let Some(reference) = headers.get("x-generation-id") else {
        return;
    };
    let saved = if let Ok(reference) = reference.to_str() {
        matches!(
            tokio::time::timeout(
                std::time::Duration::from_millis(250),
                state.store.save_openrouter_generation_reference(
                    scope,
                    attempt,
                    reference,
                    &model.upstream_model
                ),
            )
            .await,
            Ok(Ok(()))
        )
    } else {
        false
    };
    if !saved {
        tracing::warn!(attempt_id = %attempt, "upstream reconciliation reference could not be retained");
    }
}

const MAX_PROVIDER_JSON_BYTES: usize = crate::customer_response::MAX_STRUCTURED_RESPONSE_BYTES;

/// Parse a bounded integer Retry-After delay (1..=300 seconds) from upstream headers.
fn parse_retry_after_seconds(headers: &HeaderMap) -> Option<u32> {
    let raw = headers
        .get(axum::http::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    let secs = raw.parse::<u64>().ok()?;
    if secs == 0 {
        return None;
    }
    Some(secs.min(300) as u32)
}

/// Classify an upstream rejection into a small static allowlist of actionable Niu
/// error categories without ever reflecting raw upstream error text.
fn classify_upstream_rejection(
    status: axum::http::StatusCode,
    body: &[u8],
) -> Option<(&'static str, &'static str)> {
    let parsed = serde_json::from_slice::<Value>(body).ok();
    let code = parsed
        .as_ref()
        .and_then(|v| {
            v.pointer("/error/code")
                .or_else(|| v.pointer("/error/type"))
                .or_else(|| v.pointer("/error/status"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_ascii_lowercase();
    let err_type = parsed
        .as_ref()
        .and_then(|v| v.pointer("/error/type").and_then(Value::as_str))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let msg = parsed
        .as_ref()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str))
        .unwrap_or_default()
        .to_ascii_lowercase();

    match status.as_u16() {
        400 => {
            if code == "context_length_exceeded"
                || err_type == "context_length_exceeded"
                || msg.contains("maximum context length")
                || msg.contains("context_length_exceeded")
                || msg.contains("prompt is too long")
                || msg.contains("token count exceeds")
                || msg.contains("exceeds the maximum number of tokens")
            {
                return Some((
                    "context_length_exceeded",
                    "The request exceeds the upstream model's context length limit",
                ));
            }
            if code == "content_filter"
                || code == "content_policy_violation"
                || err_type == "content_filter"
                || msg.contains("content_policy_violation")
                || msg.contains("content management policy")
            {
                return Some((
                    "content_filter",
                    "The upstream provider rejected this request under its content policy",
                ));
            }
            None
        }
        404 => {
            if code == "model_not_found"
                || code == "not_found"
                || err_type == "not_found_error"
                || msg.contains("does not exist")
                || msg.contains("model_not_found")
            {
                return Some((
                    "model_not_found",
                    "The upstream provider reported that this model is unavailable or not found",
                ));
            }
            None
        }
        402 | 429 => {
            if code == "insufficient_quota"
                || code == "billing_hard_limit_reached"
                || err_type == "insufficient_quota"
                || msg.contains("insufficient_quota")
                || msg.contains("exceeded your current quota")
            {
                return Some((
                    "insufficient_quota",
                    "The upstream provider credential has insufficient quota for this request",
                ));
            }
            if status.as_u16() == 429 {
                return Some((
                    "rate_limit_exceeded",
                    "The upstream provider rate-limited this request. Retry shortly.",
                ));
            }
            None
        }
        503 => {
            if code == "overloaded_error"
                || code == "overloaded"
                || code == "unavailable"
                || err_type == "overloaded_error"
                || msg.contains("overloaded")
            {
                return Some((
                    "overloaded_error",
                    "The upstream provider is temporarily overloaded. Retry shortly.",
                ));
            }
            None
        }
        529 => Some((
            "overloaded_error",
            "The upstream provider is temporarily overloaded. Retry shortly.",
        )),
        _ => None,
    }
}

/// Read only a bounded error envelope and classify a known regional or allowlisted refusal.
/// Never expose the upstream message, metadata, URLs or credentials.
pub(super) async fn provider_rejection(response: reqwest::Response) -> ApiError {
    provider_rejection_for_base(response, None).await
}

pub(super) async fn provider_rejection_for_base(
    response: reqwest::Response,
    base: Option<&str>,
) -> ApiError {
    let status = response.status();
    let retry_after = parse_retry_after_seconds(response.headers());
    let body = crate::provider_rejections::bounded_body(response).await;
    if crate::provider_rejections::qiniu_chat_banned(base, status, &body) {
        return ApiError::upstream_account_restricted(
            crate::provider_rejections::QINIU_CHAT_BANNED,
        );
    }
    let regional = status == axum::http::StatusCode::FORBIDDEN
        && serde_json::from_slice::<Value>(&body)
            .ok()
            .is_some_and(|value| {
                value.pointer("/error/message").and_then(Value::as_str)
                    == Some("This model is not available in your region.")
            });
    if regional {
        tracing::warn!(
            upstream_status = status.as_u16(),
            regional = true,
            "Provider rejected inference request"
        );
        return ApiError::upstream_status(status, true);
    }
    if let Some((kind, message)) = classify_upstream_rejection(status, &body) {
        tracing::warn!(
            upstream_status = status.as_u16(),
            classified_kind = kind,
            retry_after_seconds = ?retry_after,
            "Provider rejected inference request"
        );
        return ApiError::upstream_classified(status, kind, message, retry_after);
    }
    tracing::warn!(
        upstream_status = status.as_u16(),
        regional = false,
        retry_after_seconds = ?retry_after,
        "Provider rejected inference request"
    );
    ApiError::upstream_status(status, false).with_retry_after(retry_after)
}

pub(super) async fn provider_json(mut response: reqwest::Response) -> Result<Value, ApiError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PROVIDER_JSON_BYTES as u64)
    {
        return Err(ApiError::upstream());
    }

    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ApiError::upstream())? {
        append_provider_json_chunk(&mut body, &chunk, MAX_PROVIDER_JSON_BYTES)
            .map_err(|_| ApiError::upstream())?;
    }
    serde_json::from_slice(&body).map_err(|_| ApiError::upstream())
}

fn append_provider_json_chunk(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), ()> {
    let next_length = body
        .len()
        .checked_add(chunk.len())
        .filter(|length| *length <= limit)
        .ok_or(())?;
    body.try_reserve(next_length - body.len()).map_err(|_| ())?;
    body.extend_from_slice(chunk);
    Ok(())
}

pub(super) fn strip_server_control_fields(body: &mut serde_json::Map<String, Value>) {
    body.retain(|name, _| {
        !matches!(
            name.to_ascii_lowercase().as_str(),
            "api_key"
                | "api_base"
                | "custom_llm_provider"
                | "extra_headers"
                | "headers"
                | "authorization"
                | "niu_api_key"
                | "x_niu_api_key"
        )
    });
}

pub(super) fn provider_reported_model(value: &Value) -> Option<String> {
    let model = value.get("model")?.as_str()?.trim();
    (!model.is_empty() && model.len() <= 200 && model.chars().all(|value| !value.is_control()))
        .then(|| model.to_owned())
}

static LIVE_INPUT_SLOTS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| {
        let slots = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(4)
            .saturating_mul(2)
            .max(16);
        std::sync::Arc::new(tokio::sync::Semaphore::new(slots))
    });

static BUFFERED_OUTPUT_SLOTS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(64)));

static OBSERVED_OUTPUT_SLOTS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(64)));

// Optional inspection cannot consume mandatory inspection capacity.
static OBSERVED_INSPECTION_SLOTS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| {
        let slots = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(4)
            .saturating_mul(2)
            .max(16);
        std::sync::Arc::new(tokio::sync::Semaphore::new(slots))
    });

pub(super) async fn inspect_request_input(
    state: &AppState,
    principal: &niu_storage::Principal,
    public_model: &str,
    model: &crate::config::ModelConfig,
    protocol: crate::guardrails::input::Protocol,
    body: &mut Value,
) -> Result<niu_storage::GuardrailSnapshot, ApiError> {
    inspect_request_input_for_provider(
        state,
        principal,
        public_model,
        &model.provider,
        protocol,
        body,
    )
    .await
}

/// Shared inspection without requiring text-inference model configuration.
pub(super) async fn inspect_request_input_for_provider(
    state: &AppState,
    principal: &niu_storage::Principal,
    public_model: &str,
    provider: &str,
    protocol: crate::guardrails::input::Protocol,
    body: &mut Value,
) -> Result<niu_storage::GuardrailSnapshot, ApiError> {
    inspect_request_input_with_image_requirements(
        state,
        principal,
        public_model,
        provider,
        protocol,
        body,
        false,
    )
    .await
}

fn parse_cached_policy_draft(
    cache_key: Option<(uuid::Uuid, i64, i64)>,
    stored: &Value,
) -> Result<std::sync::Arc<crate::guardrails::PolicyDraft>, ()> {
    use serde::Deserialize;
    type ParsedPolicyDraftCache = std::sync::Mutex<
        std::collections::HashMap<
            (uuid::Uuid, i64, i64),
            std::sync::Arc<crate::guardrails::PolicyDraft>,
        >,
    >;
    static PARSED_POLICY_DRAFT_CACHE: std::sync::LazyLock<ParsedPolicyDraftCache> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(key) = cache_key
        && let Ok(cache) = PARSED_POLICY_DRAFT_CACHE.lock()
        && let Some(cached) = cache.get(&key)
    {
        return Ok(cached.clone());
    }
    let parsed =
        std::sync::Arc::new(crate::guardrails::PolicyDraft::deserialize(stored).map_err(|_| ())?);
    if let Some(key) = cache_key
        && let Ok(mut cache) = PARSED_POLICY_DRAFT_CACHE.lock()
    {
        if cache.len() >= 512
            && let Some(evict_key) = cache.keys().next().copied()
        {
            cache.remove(&evict_key);
        }
        cache.insert(key, parsed.clone());
    }
    Ok(parsed)
}

/// Only the video admission pipeline may retain image requirements while it
/// inspects a text projection. Images still require separate runtime approvals.
pub(super) async fn inspect_request_input_with_image_requirements(
    state: &AppState,
    principal: &niu_storage::Principal,
    public_model: &str,
    provider: &str,
    protocol: crate::guardrails::input::Protocol,
    body: &mut Value,
    allow_image_requirements: bool,
) -> Result<niu_storage::GuardrailSnapshot, ApiError> {
    if allow_image_requirements && protocol != crate::guardrails::input::Protocol::VideoText {
        return Err(ApiError::forbidden());
    }
    let scope = principal.scope();
    let mut snapshot = state
        .store
        .guardrail_snapshot(scope, principal.key_id())
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::forbidden)?;
    let mut rules = Vec::new();
    let mut detectors = Vec::new();
    let mut output_rule_count = 0usize;
    for (cache_key, stored) in [
        (
            snapshot
                .workspace_revision
                .map(|rev| (scope.project_id, 0_i64, rev)),
            &snapshot.workspace_policy,
        ),
        (
            snapshot
                .key_assignment_revision
                .zip(snapshot.key_policy_revision)
                .map(|(assign, rev)| (principal.key_id(), assign, rev)),
            &snapshot.key_policy,
        ),
    ] {
        let Some(stored) = stored.as_ref() else {
            continue;
        };
        let policy = parse_cached_policy_draft(cache_key, stored);
        let reason = match policy {
            Ok(policy)
                if policy.validate_shape().is_ok()
                    && policy.media_detectors.is_empty()
                    && (policy.image_detectors.is_empty() || allow_image_requirements)
                    && !(matches!(protocol, crate::guardrails::input::Protocol::VideoText)
                        && (!policy.input_detectors.is_empty() || policy.output.is_some())) =>
            {
                rules.extend(policy.input_rules.iter().cloned());
                detectors.extend(policy.input_detectors.iter().cloned());
                output_rule_count += policy
                    .output
                    .as_ref()
                    .map_or(0, |output| output.rules.len());
                if !crate::guardrails::EffectiveAccess::compose([policy.models.clone()])
                    .permits(public_model)
                {
                    Some("model_denied")
                } else if !crate::guardrails::EffectiveAccess::compose([policy.providers.clone()])
                    .permits(provider)
                {
                    Some("provider_denied")
                } else {
                    None
                }
            }
            _ => Some("unsupported_policy"),
        };
        if let Some(reason) = reason {
            state
                .store
                .record_guardrail_preparation_denial(scope, principal.key_id(), &snapshot, reason)
                .await
                .map_err(ApiError::from_store)?;
            return Err(ApiError::guardrail_denied());
        }
    }
    if output_rule_count > 0
        && (output_rule_count > 32
            || matches!(
                protocol,
                crate::guardrails::input::Protocol::Embeddings
                    | crate::guardrails::input::Protocol::VideoText
            )
            || (body.get("stream").and_then(Value::as_bool) == Some(true)
                && body.get("n").is_some_and(|n| n.as_u64() != Some(1))))
    {
        state
            .store
            .record_guardrail_preparation_denial(
                scope,
                principal.key_id(),
                &snapshot,
                "output_incompatible",
            )
            .await
            .map_err(ApiError::from_store)?;
        return Err(ApiError::guardrail_denied());
    }
    if !rules.is_empty() {
        let started = std::time::Instant::now();
        let original = body.clone();
        let inspected =
            crate::guardrails::input::run_bounded(LIVE_INPUT_SLOTS.clone(), move || {
                crate::guardrails::input::CompiledInputPolicy::compile(&rules)
                    .and_then(|policy| policy.inspect(protocol, &original))
            })
            .await;
        let reason = match inspected {
            Ok(Ok(transformed)) => {
                snapshot.input_outcome = Some(
                    if transformed == *body {
                        "allowed"
                    } else {
                        "redacted"
                    }
                    .to_owned(),
                );
                snapshot.input_elapsed_ms =
                    Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX));
                *body = transformed;
                None
            }
            Ok(Err(crate::guardrails::input::InspectionError::Blocked)) => Some("input_blocked"),
            Ok(Err(crate::guardrails::input::InspectionError::UnsupportedContent)) => {
                Some("input_unsupported")
            }
            Ok(Err(_)) => Some("input_resource_limit"),
            Err(_) => Some("input_unavailable"),
        };
        if let Some(reason) = reason {
            state
                .store
                .record_guardrail_preparation_denial(scope, principal.key_id(), &snapshot, reason)
                .await
                .map_err(ApiError::from_store)?;
            return Err(ApiError::guardrail_denied());
        }
    }
    if !detectors.is_empty() {
        if detectors.len() > 8 {
            return Err(ApiError::forbidden());
        }
        let text = crate::guardrails::input::detector_text(protocol, body);
        let evaluated = futures_util::future::join_all(detectors.iter().map(|binding| {
            let text_ref = &text;
            let state_ref = state;
            async move {
                let started = std::time::Instant::now();
                let result = match text_ref {
                    Err(crate::guardrails::input::InspectionError::ResourceLimit) => {
                        crate::guardrails::detector::InspectionResult {
                            outcome: crate::guardrails::detector::Outcome::Indeterminate,
                            reason: "resource_limit",
                        }
                    }
                    Err(_) => crate::guardrails::detector::InspectionResult {
                        outcome: crate::guardrails::detector::Outcome::Indeterminate,
                        reason: "unsupported_content",
                    },
                    Ok(text) => match state_ref.detectors.get(&binding.detector) {
                        Some(runtime) if runtime.permits_live(scope.project_id, binding) => {
                            runtime.inspect(text).await
                        }
                        _ => crate::guardrails::detector::InspectionResult {
                            outcome: crate::guardrails::detector::Outcome::Indeterminate,
                            reason: "configuration_unavailable",
                        },
                    },
                };
                let decision = json!({
                    "detector": binding.detector,
                    "configuration_fingerprint": binding.configuration_fingerprint,
                    "outcome": result.outcome,
                    "reason": result.reason,
                    "elapsed_ms": i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)
                });
                (result, decision)
            }
        }))
        .await;

        let mut decisions_to_record = Vec::with_capacity(evaluated.len());
        let mut first_failure = None;
        for (result, decision) in evaluated {
            decisions_to_record.push(decision);
            if result.outcome != crate::guardrails::detector::Outcome::Clear {
                first_failure = Some(result);
                break;
            }
        }
        let ids = state
            .store
            .record_input_detector_decisions_batch(
                scope,
                principal.key_id(),
                &snapshot,
                &decisions_to_record,
            )
            .await
            .map_err(ApiError::from_store)?;
        snapshot.input_detector_decision_ids.extend(ids);
        if let Some(result) = first_failure {
            let reason = if result.outcome == crate::guardrails::detector::Outcome::Matched {
                "detector_blocked"
            } else if result.reason == "unsupported_content" {
                "detector_unsupported"
            } else {
                "detector_unavailable"
            };
            state
                .store
                .record_guardrail_preparation_denial(scope, principal.key_id(), &snapshot, reason)
                .await
                .map_err(ApiError::from_store)?;
            return Err(ApiError::guardrail_denied());
        }
    }
    Ok(snapshot)
}

pub(super) struct AttemptRequest<'a> {
    pub headers: &'a HeaderMap,
    pub route_generation: Option<i64>,
    pub managed_route: Option<&'a niu_storage::ManagedRouteSnapshot>,
    pub personal_route: Option<&'a niu_storage::VendorRoute>,
    pub public_model: &'a str,
    pub model: &'a crate::config::ModelConfig,
    pub completion_bound: Option<i64>,
    pub task_id: Option<&'a str>,
    pub snapshot: niu_storage::GuardrailSnapshot,
    pub request_body: &'a Value,
    pub protocol: crate::guardrails::input::Protocol,
}

fn request_token_bound(body: &Value, protocol: &crate::guardrails::input::Protocol) -> Option<i64> {
    use crate::guardrails::input::Protocol;
    let output = match protocol {
        Protocol::VideoText => return None,
        Protocol::Messages => {
            let messages = body.get("messages")?.as_array()?;
            if messages.iter().any(|message| {
                message
                    .get("content")
                    .and_then(Value::as_array)
                    .is_some_and(|parts| {
                        parts.iter().any(|part| {
                            let kind = part.get("type").and_then(Value::as_str);
                            matches!(kind, Some("image" | "document"))
                                || (kind == Some("tool_result")
                                    && part.get("content").and_then(Value::as_array).is_some_and(
                                        |nested| {
                                            nested.iter().any(|item| {
                                                matches!(
                                                    item.get("type").and_then(Value::as_str),
                                                    Some("image" | "document")
                                                )
                                            })
                                        },
                                    ))
                        })
                    })
            }) {
                return None;
            }
            body.get("max_tokens")?.as_i64()?
        }
        Protocol::GenerateContent => {
            let has_inline_data = body
                .get("contents")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .chain(body.get("systemInstruction"))
                .any(|content| {
                    content
                        .get("parts")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| part.get("inlineData").is_some())
                        })
                });
            if has_inline_data {
                return None;
            }
            body.pointer("/generationConfig/maxOutputTokens")?
                .as_i64()?
        }
        Protocol::Chat => {
            let unsupported_modalities = body
                .get("modalities")
                .filter(|value| !value.is_null())
                .is_some_and(|value| {
                    value.as_array().is_none_or(|items| {
                        items.is_empty()
                            || !items
                                .iter()
                                .all(|item| matches!(item.as_str(), Some("text" | "image")))
                    })
                });
            if body
                .get("n")
                .is_some_and(|n| !n.is_null() && n.as_u64() != Some(1))
                || ["functions", "function_call", "audio"]
                    .iter()
                    .any(|field| body.get(*field).is_some_and(|v| !v.is_null()))
                || unsupported_modalities
                || body
                    .get("messages")?
                    .as_array()?
                    .iter()
                    .any(|message| !super::priced_chat::text_message(message))
                || (body.get("max_tokens").is_some_and(|v| !v.is_null())
                    && body
                        .get("max_completion_tokens")
                        .is_some_and(|v| !v.is_null()))
            {
                return None;
            }
            body.get("max_completion_tokens")
                .filter(|v| !v.is_null())
                .or_else(|| body.get("max_tokens").filter(|v| !v.is_null()))?
                .as_i64()?
        }
        Protocol::Responses => {
            let input = body.get("input")?;
            if input.is_string() {
                if input.as_str().is_none_or(str::is_empty) {
                    return None;
                }
            } else {
                let items = input.as_array().filter(|items| !items.is_empty())?;
                let has_vision = items.iter().any(|item| {
                    item.get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                part.get("type").and_then(Value::as_str) == Some("input_image")
                            })
                        })
                });
                if has_vision {
                    return None;
                }
            }
            body.get("max_output_tokens")?.as_i64()?
        }
        Protocol::Embeddings => {
            let input = body.get("input")?;
            let valid_input = input.is_string()
                || input.as_array().is_some_and(|items| {
                    !items.is_empty()
                        && (items.iter().all(Value::is_string)
                            || items.iter().all(Value::is_u64)
                            || items.iter().all(|row| {
                                row.as_array().is_some_and(|toks| {
                                    !toks.is_empty() && toks.iter().all(Value::is_u64)
                                })
                            }))
                });
            if !valid_input {
                return None;
            }
            0
        }
    };
    if !(0..=1_000_000).contains(&output) {
        return None;
    }
    i64::try_from(crate::inference_schema::json_serialized_len(body).ok()?)
        .ok()?
        .checked_add(output)
}

pub(super) async fn begin_attempt(
    state: &AppState,
    principal: &niu_storage::Principal,
    request: AttemptRequest<'_>,
) -> Result<DispatchContext, ApiError> {
    begin_retry_attempt(state, principal, request, None).await
}

pub(super) async fn begin_retry_attempt(
    state: &AppState,
    principal: &niu_storage::Principal,
    request: AttemptRequest<'_>,
    retry: Option<(Uuid, niu_storage::GatewayRetryAdmission)>,
) -> Result<DispatchContext, ApiError> {
    let AttemptRequest {
        headers,
        route_generation,
        managed_route,
        personal_route,
        public_model,
        model,
        completion_bound,
        task_id,
        snapshot,
        request_body,
        protocol,
    } = request;
    // Every shared route needs an explicit cost bound, including first attempts
    // and non-prepaid workspaces. Personal credentials and workspace-private
    // Codex OAuth connections remain owner-funded.
    let is_private_codex = model.provider == "codex" && public_model.starts_with("codex/");
    if personal_route.is_none() && model.pricing.is_none() && !is_private_codex {
        return Err(ApiError::from_store(
            niu_storage::StoreError::ProcurementUnavailable,
        ));
    }
    let evaluation = request_evaluation_binding(headers, protocol, request_body)?;
    let has_media_input = match protocol {
        crate::guardrails::input::Protocol::Chat => {
            super::priced_chat::has_image_input(request_body)
        }
        crate::guardrails::input::Protocol::Messages => request_body
            .get("messages")
            .and_then(Value::as_array)
            .is_some_and(|messages| {
                messages.iter().any(|message| {
                    message
                        .get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                let kind = part.get("type").and_then(Value::as_str);
                                matches!(kind, Some("image" | "document"))
                                    || (kind == Some("tool_result")
                                        && part
                                            .get("content")
                                            .and_then(Value::as_array)
                                            .is_some_and(|nested| {
                                                nested.iter().any(|item| {
                                                    matches!(
                                                        item.get("type").and_then(Value::as_str),
                                                        Some("image" | "document")
                                                    )
                                                })
                                            }))
                            })
                        })
                })
            }),
        crate::guardrails::input::Protocol::GenerateContent => request_body
            .get("contents")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .chain(request_body.get("systemInstruction"))
            .any(|content| {
                content
                    .get("parts")
                    .and_then(Value::as_array)
                    .is_some_and(|parts| {
                        parts.iter().any(|part| {
                            part.get("inlineData").is_some()
                                || part.get("inline_data").is_some()
                                || part.get("fileData").is_some()
                                || part.get("file_data").is_some()
                        })
                    })
            }),
        crate::guardrails::input::Protocol::Responses => request_body
            .get("input")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.iter().any(|item| {
                    item.get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                matches!(
                                    part.get("type").and_then(Value::as_str),
                                    Some("input_image" | "input_file")
                                )
                            })
                        })
                        || item
                            .get("output")
                            .and_then(Value::as_array)
                            .is_some_and(|parts| {
                                parts.iter().any(|part| {
                                    matches!(
                                        part.get("type").and_then(Value::as_str),
                                        Some("input_image" | "input_file")
                                    )
                                })
                            })
                })
            }),
        _ => false,
    };
    let (token_bound, token_bound_estimator) = if has_media_input && model.pricing.is_some() {
        // Media URLs, PDFs, and compressed bytes do not bound vision tokens 1:1.
        // Reserve the operator-attested input ceiling used for monetary admission.
        let bound = model.pricing.as_ref().and_then(|price| {
            price
                .max_input_tokens
                .checked_add(completion_bound.unwrap_or(price.max_output_tokens))
        });
        (
            bound,
            niu_storage::TokenBoundEstimator::RouteInputLimitPlusOutput,
        )
    } else {
        (
            request_token_bound(request_body, &protocol),
            niu_storage::TokenBoundEstimator::SerializedUtf8PlusOutput,
        )
    };
    let scope = principal.scope();
    let retained_input = [&snapshot.workspace_policy, &snapshot.key_policy]
        .into_iter()
        .flatten()
        .any(|policy| {
            policy
                .get("input_rules")
                .and_then(Value::as_array)
                .is_some_and(|rules| !rules.is_empty())
        })
        .then(|| request_body.clone());
    let mut output_rules = Vec::new();
    let mut output_observe_rules = Vec::new();
    for (cache_key, policy) in [
        (
            snapshot
                .workspace_revision
                .map(|rev| (principal.scope().project_id, 0_i64, rev)),
            &snapshot.workspace_policy,
        ),
        (
            snapshot
                .key_assignment_revision
                .zip(snapshot.key_policy_revision)
                .map(|(assign, rev)| (principal.key_id(), assign, rev)),
            &snapshot.key_policy,
        ),
    ] {
        let Some(policy) = policy.as_ref() else {
            continue;
        };
        let policy =
            parse_cached_policy_draft(cache_key, policy).map_err(|_| ApiError::forbidden())?;
        if let Some(output) = &policy.output {
            match output.mode {
                crate::guardrails::OutputMode::BufferedFull => {
                    output_rules.extend(output.rules.iter().cloned())
                }
                crate::guardrails::OutputMode::ObserveOnly => {
                    output_observe_rules.extend(output.rules.iter().cloned())
                }
            }
        }
    }
    // Bound concurrent full-stream memory before creating a durable attempt or
    // reserving paid capacity. Collection retains it through inspection and replay
    // construction; this is not a bound on slow-client network delivery.
    let buffered_stream_slot = if request_body.get("stream").and_then(Value::as_bool) == Some(true)
        && !output_rules.is_empty()
    {
        Some(std::sync::Arc::new(
            BUFFERED_OUTPUT_SLOTS
                .clone()
                .try_acquire_owned()
                .map_err(|_| ApiError::guardrail_output_busy())?,
        ))
    } else {
        None
    };
    // Observation pressure never turns into a request refusal. With no slot,
    // only an indeterminate observation is recorded; no content is collected.
    let stream_observation_enabled = request_body.get("stream").and_then(Value::as_bool)
        == Some(true)
        && !output_observe_rules.is_empty();
    let observed_stream_slot = stream_observation_enabled
        .then(|| {
            OBSERVED_OUTPUT_SLOTS
                .clone()
                .try_acquire_owned()
                .ok()
                .map(std::sync::Arc::new)
        })
        .flatten();
    let revision = route_revision(model);
    let (operation, attempt) = if let Some(route) = personal_route {
        if model.pricing.is_some() {
            return Err(ApiError::invalid_request(
                "Personal routes cannot use commercial pricing",
            ));
        }
        let (operation, attempt) = state
            .store
            .prepare_personal_gateway_attempt_with_retry(
                principal,
                niu_storage::GatewayAdmission {
                    evaluation: evaluation.clone(),
                    route_generation,
                    managed_route: managed_route.cloned(),
                    token_bound,
                    token_bound_estimator,
                    inspected_guardrails: Some(snapshot),
                    operation_id: retry.map_or_else(Uuid::new_v4, |(operation, _)| operation),
                    attempt_id: Uuid::new_v4(),
                    scope,
                    key_id: principal.key_id(),
                    model: public_model.to_owned(),
                    upstream_model: model.upstream_model.clone(),
                    dispatch_provider: model.provider.clone(),
                    api_base: model.api_base.clone(),
                    task_id: task_id.map(str::to_owned),
                    revision: revision.clone(),
                },
                route,
                retry.map(|(_, policy)| policy),
            )
            .await
            .map_err(ApiError::from_inference_store)?;
        state
            .store
            .mark_dispatched(principal, attempt)
            .await
            .map_err(ApiError::from_store)?;
        (operation, attempt)
    } else if let Some(price) = &model.pricing {
        let price_id = state
            .publish_price_revision(
                scope,
                public_model,
                &revision,
                niu_storage::PriceInput {
                    resource_id: public_model,
                    offer_revision: &revision,
                    currency: &price.currency,
                    api_equivalent: niu_storage::TokenRates {
                        prompt: price.api_prompt_rate,
                        completion: price.api_completion_rate,
                    },
                    cash: niu_storage::TokenRates {
                        prompt: price.cash_prompt_rate,
                        completion: price.cash_completion_rate,
                    },
                },
            )
            .await
            .map_err(ApiError::from_inference_store)?;
        state
            .store
            .admit_priced_gateway_with_retry(
                principal,
                niu_storage::GatewayAdmission {
                    evaluation: evaluation.clone(),
                    route_generation,
                    managed_route: managed_route.cloned(),
                    token_bound,
                    token_bound_estimator,
                    inspected_guardrails: Some(snapshot),
                    operation_id: retry.map_or_else(Uuid::new_v4, |(operation, _)| operation),
                    attempt_id: Uuid::new_v4(),
                    scope,
                    key_id: principal.key_id(),
                    model: public_model.to_owned(),
                    upstream_model: model.upstream_model.clone(),
                    dispatch_provider: model.provider.clone(),
                    api_base: model.api_base.clone(),
                    task_id: task_id.map(str::to_owned),
                    revision: revision.clone(),
                },
                &niu_storage::GatewayReservation {
                    price_revision_id: price_id,
                    resource_id: public_model.to_owned(),
                    offer_revision: revision.clone(),
                    prompt_bound: price.max_input_tokens,
                    completion_bound: completion_bound.unwrap_or(price.max_output_tokens),
                    token_usage: niu_storage::GatewayTokenUsageCapabilities {
                        cached_input: !matches!(
                            protocol,
                            crate::guardrails::input::Protocol::Embeddings
                        ),
                        cache_write_input: !matches!(
                            protocol,
                            crate::guardrails::input::Protocol::Embeddings
                                | crate::guardrails::input::Protocol::VideoText
                                | crate::guardrails::input::Protocol::GenerateContent
                        ),
                        reasoning_output: matches!(
                            protocol,
                            crate::guardrails::input::Protocol::Responses
                                | crate::guardrails::input::Protocol::GenerateContent
                        ) || (protocol
                            == crate::guardrails::input::Protocol::Chat
                            && model.protocol().is_openai_compatible()),
                    },
                },
                retry.map(|(_, policy)| policy),
            )
            .await
            .map_err(ApiError::from_inference_store)?
    } else if is_private_codex {
        state
            .gateway_writes
            .admit_unpriced(
                principal,
                crate::admission::UnpricedAdmissionRequest {
                    evaluation,
                    route_generation,
                    managed_route: managed_route.cloned(),
                    token_bound,
                    token_bound_estimator,
                    inspected_guardrails: snapshot,
                    scope,
                    model: public_model,
                    upstream_model: &model.upstream_model,
                    provider: &model.provider,
                    api_base: model.api_base.as_deref(),
                    task_id,
                    revision: &revision,
                },
            )
            .await
            .map_err(|error| match error {
                crate::admission::AdmissionError::EvaluationBindingMismatch => {
                    ApiError::from_store(niu_storage::StoreError::EvaluationBindingMismatch)
                }
                crate::admission::AdmissionError::EvaluationGrantRequired => {
                    ApiError::from_store(niu_storage::StoreError::EvaluationGrantRequired)
                }
                crate::admission::AdmissionError::TokenRateExceeded => {
                    ApiError::from_store(niu_storage::StoreError::KeyTokenRateExceeded)
                }
                crate::admission::AdmissionError::TokenBoundRequired => {
                    ApiError::from_store(niu_storage::StoreError::KeyTokenBoundRequired)
                }
                crate::admission::AdmissionError::ConcurrencyExceeded => {
                    ApiError::from_store(niu_storage::StoreError::KeyConcurrencyExceeded)
                }
                crate::admission::AdmissionError::VendorRequestRateExceeded => {
                    ApiError::from_store(niu_storage::StoreError::VendorRequestRateExceeded)
                }
                crate::admission::AdmissionError::RequestRateExceeded => {
                    ApiError::from_store(niu_storage::StoreError::KeyRequestRateExceeded)
                }
                crate::admission::AdmissionError::RequestRateDisabled => {
                    ApiError::from_store(niu_storage::StoreError::KeyRequestRateDisabled)
                }
                crate::admission::AdmissionError::VendorRequestRateDisabled => {
                    ApiError::from_store(niu_storage::StoreError::VendorRequestRateDisabled)
                }
                crate::admission::AdmissionError::Unauthorized => ApiError::unauthorized(),
                crate::admission::AdmissionError::ManagedRouteChanged => {
                    ApiError::from_store(niu_storage::StoreError::ManagedRouteChanged)
                }
                crate::admission::AdmissionError::GuardrailAdmissionConflict => {
                    ApiError::from_store(niu_storage::StoreError::GuardrailAdmissionConflict)
                }
                crate::admission::AdmissionError::Conflict => {
                    ApiError::from_store(niu_storage::StoreError::Conflict)
                }
                crate::admission::AdmissionError::AccountUnavailable => {
                    ApiError::from_store(niu_storage::StoreError::AccountUnavailable)
                }
                crate::admission::AdmissionError::StorageUnavailable => {
                    ApiError::storage_unavailable()
                }
            })?
    } else {
        // Shared commercial routes must never fall back to unpriced admission.
        return Err(ApiError::from_store(
            niu_storage::StoreError::ProcurementUnavailable,
        ));
    };
    let buffered_stream_output = buffered_stream_slot.map(|slot| {
        let state = state.clone();
        let rules = output_rules.clone();
        crate::streaming::output_policy::BufferedOutputPolicy {
            slot,
            inspect: std::sync::Arc::new(move |original| {
                let state = state.clone();
                let rules = rules.clone();
                Box::pin(async move {
                    inspect_required_output(
                        &state,
                        scope,
                        attempt,
                        protocol,
                        RequiredOutputInput::Stream(original),
                        &rules,
                        std::time::Instant::now(),
                    )
                    .await
                })
            }),
        }
    });
    let stream_output_observation = stream_observation_enabled.then(|| {
        let state = state.clone();
        let rules = output_observe_rules.clone();
        crate::streaming::output_policy::StreamOutputObservation {
            slot: observed_stream_slot,
            observe: std::sync::Arc::new(move |original| {
                let state = state.clone();
                let rules = rules.clone();
                Box::pin(async move {
                    observe_complete_output(
                        &state,
                        scope,
                        attempt,
                        protocol,
                        original.as_ref().map_err(|error| *error),
                        &rules,
                        std::time::Instant::now(),
                    )
                    .await;
                })
            }),
        }
    });
    crate::request_timings::dispatched(&state.store, attempt);
    Ok(DispatchContext {
        buffered_stream_output,
        stream_output_observation,
        retained_input,
        output_rules,
        output_observe_rules,
        protocol,
        scope,
        operation,
        attempt,
        priced: model.pricing.is_some(),
        pending_cancellation: Some(PendingDispatchAttempt {
            store: state.store.clone(),
            diagnostic_writes: state.diagnostic_writes.clone(),
            failures: state.failures.clone(),
            scope,
            attempt,
            disarmed: false,
        }),
    })
}

fn request_evaluation_binding(
    headers: &HeaderMap,
    protocol: crate::guardrails::input::Protocol,
    body: &Value,
) -> Result<Option<niu_storage::EvaluationBinding>, ApiError> {
    let values = headers
        .get_all("x-niu-evaluation")
        .iter()
        .collect::<Vec<_>>();
    if values.is_empty() {
        return Ok(None);
    }
    let invalid = || {
        ApiError::invalid_request(
            "Use one x-niu-evaluation header: evaluation-slug@revision/sample-reference",
        )
    };
    if values.len() != 1 {
        return Err(invalid());
    }
    let value = values[0].to_str().map_err(|_| invalid())?;
    let (slug, rest) = value.split_once('@').ok_or_else(invalid)?;
    let (revision, sample) = rest.split_once('/').ok_or_else(invalid)?;
    if !niu_storage::is_valid_pool_slug(slug)
        || sample.is_empty()
        || sample.len() > 100
        || !sample
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        || !revision.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid());
    }
    let revision = revision
        .parse::<i64>()
        .ok()
        .filter(|value| (1..=9_007_199_254_740_991).contains(value))
        .ok_or_else(invalid)?;
    let protocol = match protocol {
        crate::guardrails::input::Protocol::Chat => "chat",
        crate::guardrails::input::Protocol::Responses => "responses",
        crate::guardrails::input::Protocol::Messages => "messages",
        crate::guardrails::input::Protocol::Embeddings => "embeddings",
        crate::guardrails::input::Protocol::GenerateContent => "generate_content",
        _ => return Err(invalid()),
    };
    let request_sha256 = niu_storage::evaluation_request_fingerprint(protocol, body)
        .map_err(ApiError::from_store)?;
    Ok(Some(niu_storage::EvaluationBinding {
        evaluation_slug: slug.into(),
        evaluation_revision: revision,
        sample: sample.into(),
        protocol: protocol.into(),
        request_sha256,
    }))
}

/// An optional opaque correlation key lets an agent group all of its model
/// requests for one task. It is metadata only and is never forwarded upstream.
pub(super) fn request_task_id(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get("x-niu-task-id") else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| ApiError::invalid_request("x-niu-task-id must be printable ASCII"))?;
    if value.is_empty() || value.len() > 200 || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ApiError::invalid_request(
            "x-niu-task-id must contain 1 to 200 printable ASCII characters",
        ));
    }
    Ok(Some(value.to_owned()))
}

pub(super) fn route_revision(model: &crate::config::ModelConfig) -> String {
    use sha2::{Digest, Sha256};

    #[derive(serde::Serialize)]
    struct RoutePricingPayload<'a> {
        api_completion_rate: i64,
        api_prompt_rate: i64,
        cash_completion_rate: i64,
        cash_prompt_rate: i64,
        currency: &'a str,
        max_input_tokens: i64,
        max_output_tokens: i64,
    }

    #[derive(serde::Serialize)]
    struct RouteRevisionPayload<'a> {
        credential_reference: &'a str,
        endpoint: &'a Option<String>,
        model: &'a str,
        pricing: Option<RoutePricingPayload<'a>>,
        provider: &'a str,
        supports_embedding_base64: bool,
        supports_embedding_dimensions: bool,
        supports_embeddings: bool,
        supports_generate_content: bool,
        supports_generate_content_streaming: bool,
        supports_messages: bool,
        supports_messages_streaming: bool,
        supports_messages_streaming_tools: bool,
        supports_messages_tools: bool,
        supports_responses: bool,
        supports_streaming_tool_calls: bool,
        supports_structured_output: bool,
        supports_tool_calls: bool,
    }

    let mut hasher = Sha256::new();
    let _ = serde_json::to_writer(
        &mut hasher,
        &RouteRevisionPayload {
            credential_reference: &model.api_key_env,
            endpoint: &model.api_base,
            model: &model.upstream_model,
            pricing: model.pricing.as_ref().map(|p| RoutePricingPayload {
                api_completion_rate: p.api_completion_rate,
                api_prompt_rate: p.api_prompt_rate,
                cash_completion_rate: p.cash_completion_rate,
                cash_prompt_rate: p.cash_prompt_rate,
                currency: &p.currency,
                max_input_tokens: p.max_input_tokens,
                max_output_tokens: p.max_output_tokens,
            }),
            provider: &model.provider,
            supports_embedding_base64: model.supports_embedding_base64,
            supports_embedding_dimensions: model.supports_embedding_dimensions,
            supports_embeddings: model.supports_embeddings,
            supports_generate_content: model.supports_generate_content,
            supports_generate_content_streaming: model.supports_generate_content_streaming,
            supports_messages: model.supports_messages,
            supports_messages_streaming: model.supports_messages_streaming,
            supports_messages_streaming_tools: model.supports_messages_streaming_tools,
            supports_messages_tools: model.supports_messages_tools,
            supports_responses: model.supports_responses,
            supports_streaming_tool_calls: model.supports_streaming_tool_calls,
            supports_structured_output: model.supports_structured_output,
            supports_tool_calls: model.supports_tool_calls,
        },
    );
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::append_provider_json_chunk;

    #[tokio::test]
    async fn qiniu_rejection_is_actionable_without_exposing_upstream_body() {
        use axum::{Router, http::StatusCode, response::IntoResponse, routing::get};
        let app = Router::new().route("/", get(|| async {
            (StatusCode::FORBIDDEN, r#"{"error":{"code":"account_chat_banned","message":"private-provider-secret"}}"#)
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for (base, expected_specific) in [
            (Some("https://api.qnaigc.com/v1"), true),
            (Some("https://other.example/v1"), false),
        ] {
            let upstream = client
                .get(format!("http://{address}/"))
                .send()
                .await
                .unwrap();
            let response = super::provider_rejection_for_base(upstream, base)
                .await
                .into_response();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                response
                    .extensions()
                    .get::<niu_storage::RequestFailure>()
                    .unwrap()
                    .kind,
                if expected_specific {
                    niu_storage::RequestFailureKind::UpstreamAccountRestricted
                } else {
                    niu_storage::RequestFailureKind::UpstreamHttpError
                }
            );
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();
            assert_eq!(body.contains("account_chat_banned"), expected_specific);
            assert!(!body.contains("private-provider-secret"));
        }
        server.abort();
    }

    #[test]
    fn provider_json_limit_is_enforced_across_chunks() {
        let mut body = Vec::new();
        append_provider_json_chunk(&mut body, b"{\"ok\":", 11).unwrap();
        append_provider_json_chunk(&mut body, b"true}", 11).unwrap();
        assert_eq!(body, b"{\"ok\":true}");

        assert!(append_provider_json_chunk(&mut body, b" ", 11).is_err());
        assert_eq!(body, b"{\"ok\":true}");
    }

    #[test]
    fn provider_json_limit_rejects_length_overflow() {
        let mut body = vec![b'x'; 8];
        assert!(append_provider_json_chunk(&mut body, b"xx", 9).is_err());
        assert_eq!(body.len(), 8);
    }
}

#[derive(Clone)]
pub(super) struct BufferedJsonOutput(pub(super) Value);

pub(super) fn buffered_json_response(value: Value) -> Response {
    let mut response = Response::new(axum::body::Body::empty());
    response.extensions_mut().insert(BufferedJsonOutput(value));
    response
}

fn materialize_json_response(mut parts: axum::http::response::Parts, value: Value) -> Response {
    let (json_parts, body) = axum::Json(value).into_response().into_parts();
    for (name, header_value) in json_parts.headers {
        if let Some(name) = name {
            parts.headers.insert(name, header_value);
        }
    }
    Response::from_parts(parts, body)
}

async fn inspect_output_rules(
    protocol: crate::guardrails::input::Protocol,
    original: &Value,
    rules: &[crate::guardrails::input::RuleConfig],
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<(Value, bool), crate::guardrails::input::InspectionError> {
    inspect_output_rules_owned(protocol, original.clone(), rules, slots).await
}

async fn inspect_output_rules_owned(
    protocol: crate::guardrails::input::Protocol,
    original: Value,
    rules: &[crate::guardrails::input::RuleConfig],
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<(Value, bool), crate::guardrails::input::InspectionError> {
    use crate::guardrails::input::{CompiledInputPolicy, InspectionError};
    let rules = rules.to_vec();
    crate::guardrails::input::run_bounded(slots, move || {
        CompiledInputPolicy::compile(&rules)
            .and_then(|policy| policy.inspect_output(protocol, &original))
            .map(|transformed| {
                let changed = transformed != original;
                (transformed, changed)
            })
    })
    .await
    .unwrap_or(Err(InspectionError::InvalidPattern))
}

async fn inspect_complete_output(
    state: &AppState,
    dispatch: &DispatchContext,
    response: Response,
) -> Response {
    use crate::guardrails::input::InspectionError;
    let started = std::time::Instant::now();
    let (mut parts, body) = response.into_parts();
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    if let Some(BufferedJsonOutput(original)) = parts.extensions.remove::<BufferedJsonOutput>() {
        if !dispatch.output_observe_rules.is_empty() {
            observe_complete_output(
                state,
                dispatch.scope,
                dispatch.attempt,
                dispatch.protocol,
                Ok(&original),
                &dispatch.output_observe_rules,
                started,
            )
            .await;
        }
        if dispatch.output_rules.is_empty() {
            return materialize_json_response(parts, original);
        }
        return match inspect_required_output(
            state,
            dispatch.scope,
            dispatch.attempt,
            dispatch.protocol,
            RequiredOutputInput::Buffered(Ok(original)),
            &dispatch.output_rules,
            started,
        )
        .await
        {
            Ok(value) => materialize_json_response(parts, value),
            Err(()) => ApiError::guardrail_output_withheld().into_response(),
        };
    }
    // Provider JSON is already bounded at 16 MiB. Allow serialization overhead
    // here, while inspection itself retains its separate 1 MiB bound.
    let bytes = axum::body::to_bytes(body, MAX_PROVIDER_JSON_BYTES + 64 * 1024).await;
    let original = bytes
        .as_ref()
        .map_err(|_| InspectionError::ResourceLimit)
        .and_then(|bytes| {
            serde_json::from_slice::<Value>(bytes).map_err(|_| InspectionError::UnsupportedContent)
        });
    if !dispatch.output_observe_rules.is_empty() {
        observe_complete_output(
            state,
            dispatch.scope,
            dispatch.attempt,
            dispatch.protocol,
            original.as_ref().map_err(|error| *error),
            &dispatch.output_observe_rules,
            started,
        )
        .await;
    }
    if dispatch.output_rules.is_empty() {
        return match bytes {
            Ok(bytes) => Response::from_parts(parts, axum::body::Body::from(bytes)),
            Err(_) => ApiError::upstream().into_response(),
        };
    }
    match inspect_required_output(
        state,
        dispatch.scope,
        dispatch.attempt,
        dispatch.protocol,
        RequiredOutputInput::Buffered(original),
        &dispatch.output_rules,
        started,
    )
    .await
    {
        Ok(value) => materialize_json_response(parts, value),
        Err(()) => ApiError::guardrail_output_withheld().into_response(),
    }
}

/// Matching and indeterminate observation results never transform or withhold
/// output. Stream callers do not await this work on the delivery path.
async fn observe_complete_output(
    state: &AppState,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    protocol: crate::guardrails::input::Protocol,
    original: Result<&Value, crate::guardrails::input::InspectionError>,
    rules: &[crate::guardrails::input::RuleConfig],
    started: std::time::Instant,
) {
    use crate::guardrails::input::InspectionError;
    let observation = match original {
        Ok(original) => {
            inspect_output_rules(protocol, original, rules, OBSERVED_INSPECTION_SLOTS.clone()).await
        }
        Err(InspectionError::ResourceLimit) => Err(InspectionError::ResourceLimit),
        Err(_) => Err(InspectionError::UnsupportedContent),
    };
    let (outcome, reason) = match observation {
        Ok((_, false)) => ("clear", "inspected_text"),
        Ok((_, true)) | Err(InspectionError::Blocked) => ("matched", "pattern_match"),
        Err(InspectionError::UnsupportedContent) => ("indeterminate", "unsupported_content"),
        Err(InspectionError::ResourceLimit) => ("indeterminate", "resource_limit"),
        Err(InspectionError::InvalidPattern) => ("indeterminate", "inspection_unavailable"),
    };
    let elapsed = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    if state
        .store
        .record_output_guardrail_observation(scope, attempt, outcome, reason, elapsed)
        .await
        .is_err()
    {
        // Observation must never become an implicit output blocking rule.
        tracing::error!(attempt_id = %attempt, "output observation could not be saved");
    }
}

/// Both buffered JSON and fully retained streams share inspection and durable
/// decision semantics, without inventing a second completion.
enum RequiredOutputInput {
    Buffered(Result<Value, crate::guardrails::input::InspectionError>),
    Stream(Result<Value, crate::guardrails::input::InspectionError>),
}

async fn inspect_required_output(
    state: &AppState,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    protocol: crate::guardrails::input::Protocol,
    original: RequiredOutputInput,
    rules: &[crate::guardrails::input::RuleConfig],
    started: std::time::Instant,
) -> Result<Value, ()> {
    use crate::guardrails::input::InspectionError;
    let (original, stream_replay) = match original {
        RequiredOutputInput::Buffered(original) => (original, false),
        RequiredOutputInput::Stream(original) => (original, true),
    };
    let inspected = match original {
        Ok(original) => {
            inspect_output_rules_owned(protocol, original, rules, LIVE_INPUT_SLOTS.clone()).await
        }
        Err(error) => Err(error),
    }
    .and_then(|(value, changed)| {
        if stream_replay
            && matches!(
                protocol,
                crate::guardrails::input::Protocol::Chat
                    | crate::guardrails::input::Protocol::Responses
            )
        {
            crate::streaming::output_policy::validate_filtered_replay(
                &value,
                protocol == crate::guardrails::input::Protocol::Responses,
            )?;
        }
        Ok((value, changed))
    });
    let (outcome, reason) = match &inspected {
        Ok((_, false)) => ("allowed", "inspected_text"),
        Ok((_, true)) => ("redacted", "inspected_text"),
        Err(InspectionError::Blocked) => ("blocked", "pattern_denial"),
        Err(InspectionError::UnsupportedContent) => ("indeterminate", "unsupported_content"),
        Err(InspectionError::ResourceLimit) => ("indeterminate", "resource_limit"),
        Err(InspectionError::InvalidPattern) => ("indeterminate", "inspection_unavailable"),
    };
    let elapsed = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    if state
        .store
        .record_output_guardrail_decision(scope, attempt, outcome, reason, elapsed)
        .await
        .is_err()
    {
        return Err(());
    }
    inspected.map(|(value, _)| value).map_err(|_| ())
}

pub(super) async fn finalize_response(
    state: &AppState,
    mut dispatch: DispatchContext,
    result: Result<ProviderResponse, ApiError>,
) -> Response {
    let mut response = match result {
        Ok(mut result) if result.completed => {
            if !dispatch.output_rules.is_empty() || !dispatch.output_observe_rules.is_empty() {
                result.response = inspect_complete_output(state, &dispatch, result.response).await;
            } else if let Some(BufferedJsonOutput(value)) = result
                .response
                .extensions_mut()
                .remove::<BufferedJsonOutput>()
            {
                let (parts, _) = result.response.into_parts();
                result.response = materialize_json_response(parts, value);
            }
            if let Some(mut guard) = dispatch.pending_cancellation.take() {
                guard.disarmed = true;
            }
            let gateway_writes = state.gateway_writes.clone();
            let scope = dispatch.scope;
            let attempt_id = dispatch.attempt;
            let priced = dispatch.priced;
            let finish_reasons = result.finish_reasons.take();
            let token_categories = result.token_categories;
            let usage = result.usage;
            let provider_model = result.provider_model;
            let _ = state
                .diagnostic_writes
                .spawn(async move {
                    if priced {
                        if gateway_writes
                            .complete_priced(crate::admission::PricedGatewayCompletion {
                                finish_reasons,
                                token_categories,
                                scope,
                                attempt_id,
                                usage,
                                provider_model,
                            })
                            .await
                            .is_err()
                        {
                            tracing::error!(
                                attempt_id = %attempt_id,
                                "priced gateway completion writer is unavailable; the durable reservation remains unresolved"
                            );
                        }
                    } else if gateway_writes
                        .complete_unpriced(niu_storage::GatewayCompletion {
                            finish_reasons,
                            token_categories,
                            scope,
                            attempt_id,
                            usage,
                            provider_model,
                        })
                        .await
                        .is_err()
                    {
                        tracing::error!(
                            attempt_id = %attempt_id,
                            "unpriced completion writer is unavailable; the durable request remains unresolved"
                        );
                    }
                })
                .await;
            result.response
        }
        Ok(mut result) => {
            if let Some(BufferedJsonOutput(value)) = result
                .response
                .extensions_mut()
                .remove::<BufferedJsonOutput>()
            {
                let (parts, _) = result.response.into_parts();
                result.response = materialize_json_response(parts, value);
            }
            if let Some(mut guard) = dispatch.pending_cancellation.take() {
                guard.disarmed = true;
            }
            result.response
        }
        Err(error) => {
            if let Some(mut guard) = dispatch.pending_cancellation.take() {
                guard.disarmed = true;
            }
            error.into_response()
        }
    };
    if let Some(failure) = response
        .extensions()
        .get::<niu_storage::RequestFailure>()
        .copied()
    {
        let store = state.store.clone();
        let scope = dispatch.scope;
        let attempt = dispatch.attempt;
        let _ = state
            .diagnostic_writes
            .spawn(async move {
                if store
                    .save_request_failure(scope, attempt, failure)
                    .await
                    .is_err()
                {
                    tracing::error!(
                        attempt_id = %attempt,
                        failure_kind = failure.kind.as_str(),
                        upstream_http_status = ?failure.upstream_http_status,
                        "request failure persistence or reservation release requires retry"
                    );
                }
            })
            .await;
    }
    if let Some(input) = dispatch.retained_input.take() {
        response
            .extensions_mut()
            .insert(crate::request_payloads::InspectedRequestPayload(input));
    }
    if let Ok(value) = HeaderValue::from_str(&dispatch.operation.to_string()) {
        response.headers_mut().insert("x-niu-operation-id", value);
    }
    if let Ok(value) = HeaderValue::from_str(&dispatch.attempt.to_string()) {
        response.headers_mut().insert("x-niu-attempt-id", value);
    }
    response
}

pub(super) struct PendingDispatchAttempt {
    store: niu_storage::Store,
    diagnostic_writes: tokio_util::task::TaskTracker,
    failures: std::sync::Arc<std::sync::atomic::AtomicU64>,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    disarmed: bool,
}

impl Drop for PendingDispatchAttempt {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        let store = self.store.clone();
        let failures = self.failures.clone();
        let scope = self.scope;
        let attempt = self.attempt;
        self.diagnostic_writes.spawn(async move {
            failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if store
                .save_request_failure(
                    scope,
                    attempt,
                    niu_storage::RequestFailure {
                        kind: niu_storage::RequestFailureKind::ResponseStreamCancelled,
                        upstream_http_status: None,
                        transport_phase: None,
                    },
                )
                .await
                .is_err()
            {
                tracing::error!(
                    attempt_id = %attempt,
                    "cancelled request failure observation could not be saved"
                );
            }
        });
    }
}

pub(super) struct DispatchContext {
    pub(super) stream_output_observation:
        Option<crate::streaming::output_policy::StreamOutputObservation>,
    pub(super) buffered_stream_output:
        Option<crate::streaming::output_policy::BufferedOutputPolicy>,
    output_rules: Vec<crate::guardrails::input::RuleConfig>,
    output_observe_rules: Vec<crate::guardrails::input::RuleConfig>,
    protocol: crate::guardrails::input::Protocol,
    retained_input: Option<Value>,
    pub(super) scope: niu_storage::TenantScope,
    pub(super) operation: Uuid,
    pub(super) attempt: Uuid,
    pub(super) priced: bool,
    pending_cancellation: Option<PendingDispatchAttempt>,
}

impl DispatchContext {
    pub(super) fn buffered_stream_policy(
        &self,
        state: &AppState,
    ) -> Result<Option<crate::streaming::output_policy::BufferedOutputPolicy>, ApiError> {
        if let Some(existing) = self.buffered_stream_output.clone() {
            return Ok(Some(existing));
        }
        if self.output_rules.is_empty() {
            return Ok(None);
        }
        let slot = std::sync::Arc::new(
            BUFFERED_OUTPUT_SLOTS
                .clone()
                .try_acquire_owned()
                .map_err(|_| ApiError::guardrail_output_busy())?,
        );
        let state = state.clone();
        let rules = self.output_rules.clone();
        let scope = self.scope;
        let attempt = self.attempt;
        let protocol = self.protocol;
        Ok(Some(
            crate::streaming::output_policy::BufferedOutputPolicy {
                slot,
                inspect: std::sync::Arc::new(move |original| {
                    let state = state.clone();
                    let rules = rules.clone();
                    Box::pin(async move {
                        inspect_required_output(
                            &state,
                            scope,
                            attempt,
                            protocol,
                            RequiredOutputInput::Stream(original),
                            &rules,
                            std::time::Instant::now(),
                        )
                        .await
                    })
                }),
            },
        ))
    }
}

pub(super) struct ProviderResponse {
    pub(super) finish_reasons: Option<Vec<niu_storage::RequestChoiceFinish>>,
    pub(super) token_categories: Option<niu_storage::RequestTokenCategories>,
    pub(super) response: Response,
    pub(super) completed: bool,
    pub(super) usage: Option<(u64, u64)>,
    pub(super) provider_model: Option<String>,
}

#[cfg(test)]
mod upstream_rejection_tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn parses_and_bounds_integer_retry_after_headers() {
        let mut headers = HeaderMap::new();
        assert_eq!(parse_retry_after_seconds(&headers), None);

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("42"),
        );
        assert_eq!(parse_retry_after_seconds(&headers), Some(42));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("999"),
        );
        assert_eq!(parse_retry_after_seconds(&headers), Some(300));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("0"),
        );
        assert_eq!(parse_retry_after_seconds(&headers), None);

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT"),
        );
        assert_eq!(parse_retry_after_seconds(&headers), None);
    }

    #[test]
    fn classifies_allowlisted_upstream_errors_without_leaking_raw_text() {
        let secret = "SECRET_UPSTREAM_INTERNAL_URL_123";
        let ctx_body = format!(
            r#"{{"error":{{"code":"context_length_exceeded","message":"maximum context length exceeded {secret}"}}}}"#
        );
        let (kind, msg) =
            classify_upstream_rejection(StatusCode::BAD_REQUEST, ctx_body.as_bytes()).unwrap();
        assert_eq!(kind, "context_length_exceeded");
        assert!(!msg.contains(secret));

        let rl_body = format!(r#"{{"error":{{"message":"too fast {secret}"}}}}"#);
        let (kind, msg) =
            classify_upstream_rejection(StatusCode::TOO_MANY_REQUESTS, rl_body.as_bytes()).unwrap();
        assert_eq!(kind, "rate_limit_exceeded");
        assert!(!msg.contains(secret));

        let overloaded =
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let (kind, _) =
            classify_upstream_rejection(StatusCode::SERVICE_UNAVAILABLE, overloaded.as_bytes())
                .unwrap();
        assert_eq!(kind, "overloaded_error");

        let quota = r#"{"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#;
        let (kind, _) =
            classify_upstream_rejection(StatusCode::TOO_MANY_REQUESTS, quota.as_bytes()).unwrap();
        assert_eq!(kind, "insufficient_quota");

        // Generic 502 stays unclassified so callers preserve upstream_error semantics.
        assert_eq!(
            classify_upstream_rejection(StatusCode::BAD_GATEWAY, b"bad gateway"),
            None
        );
    }
}
