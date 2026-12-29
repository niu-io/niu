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

/// Parse an upstream `Retry-After` header (RFC 9110 §10.2.3), accepting either
/// non-negative integer delta-seconds or an HTTP-date (IMF-fixdate / RFC 850 /
/// asctime). Positive delays are preserved in full up to `MAX_RETRY_AFTER_SECONDS`
/// (including multi-hour / multi-day windows > 3600s) so Niu never retries early.
pub(crate) fn parse_retry_after_seconds(headers: &HeaderMap) -> Option<u32> {
    let now_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    parse_retry_after_seconds_at(headers, now_epoch)
}

fn parse_retry_after_seconds_at(headers: &HeaderMap, now_epoch: i64) -> Option<u32> {
    let raw = headers
        .get(axum::http::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    if raw.is_empty() {
        return None;
    }
    let max_secs = u64::try_from(niu_storage::MAX_RETRY_AFTER_SECONDS).unwrap_or(31_536_000);
    if let Ok(secs) = raw.parse::<u64>() {
        if secs == 0 {
            return None;
        }
        return Some(secs.min(max_secs) as u32);
    }
    let target_epoch = parse_http_date_epoch(raw)?;
    let delta = target_epoch.checked_sub(now_epoch)?;
    if delta <= 0 {
        return None;
    }
    Some((delta as u64).min(max_secs) as u32)
}

fn parse_http_month(mon: &str) -> Option<u32> {
    match mon {
        "Jan" => Some(1),
        "Feb" => Some(2),
        "Mar" => Some(3),
        "Apr" => Some(4),
        "May" => Some(5),
        "Jun" => Some(6),
        "Jul" => Some(7),
        "Aug" => Some(8),
        "Sep" => Some(9),
        "Oct" => Some(10),
        "Nov" => Some(11),
        "Dec" => Some(12),
        _ => None,
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_hms(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split(':');
    let h = parts.next()?.parse::<u32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let sec = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || h > 23 || m > 59 || sec > 60 {
        return None;
    }
    Some((h, m, sec.min(59)))
}

fn utc_ymdhms_to_epoch(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<i64> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
    {
        return None;
    }
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * m_adj + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    days.checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))
}

fn parse_http_date_epoch(raw: &str) -> Option<i64> {
    // 1. IMF-fixdate (RFC 9110 §5.6.7): "Wed, 21 Oct 2026 07:28:00 GMT"
    // 2. Obsolete RFC 850: "Wednesday, 21-Oct-26 07:28:00 GMT"
    if let Some((_weekday, rest)) = raw.split_once(',') {
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        if tokens.len() == 5 && matches!(tokens[4], "GMT" | "UTC" | "+0000") {
            let day = tokens[0].parse::<u32>().ok()?;
            let month = parse_http_month(tokens[1])?;
            let year = tokens[2].parse::<i64>().ok()?;
            let (h, m, s) = parse_hms(tokens[3])?;
            return utc_ymdhms_to_epoch(year, month, day, h, m, s);
        }
        if tokens.len() == 3 && matches!(tokens[2], "GMT" | "UTC") {
            let mut dmy = tokens[0].split('-');
            let day = dmy.next()?.parse::<u32>().ok()?;
            let month = parse_http_month(dmy.next()?)?;
            let yy = dmy.next()?.parse::<i64>().ok()?;
            if dmy.next().is_some() || !(0..=99).contains(&yy) {
                return None;
            }
            let year = 2000 + yy;
            let (h, m, s) = parse_hms(tokens[1])?;
            return utc_ymdhms_to_epoch(year, month, day, h, m, s);
        }
        return None;
    }
    // 3. ANSI C asctime: "Wed Oct 21 07:28:00 2026"
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.len() == 5 {
        let month = parse_http_month(tokens[1])?;
        let day = tokens[2].parse::<u32>().ok()?;
        let (h, m, s) = parse_hms(tokens[3])?;
        let year = tokens[4].parse::<i64>().ok()?;
        return utc_ymdhms_to_epoch(year, month, day, h, m, s);
    }
    None
}

pub(crate) fn is_regional_rejection(status: axum::http::StatusCode, body: &[u8]) -> bool {
    if status == axum::http::StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS {
        return true;
    }
    if status != axum::http::StatusCode::FORBIDDEN {
        return false;
    }
    let hay = if let Ok(value) = serde_json::from_slice::<Value>(body) {
        let mut parts = Vec::new();
        for ptr in [
            "/error/message",
            "/error/code",
            "/error/type",
            "/message",
            "/detail",
        ] {
            if let Some(s) = value.pointer(ptr).and_then(Value::as_str) {
                parts.push(s.to_ascii_lowercase());
            }
        }
        parts.join(" ")
    } else {
        String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase()
    };
    [
        "not available in your region",
        "unavailable in your region",
        "region is not supported",
        "country, region, or territory not supported",
        "unsupported_country_region_territory",
        "geographic restriction",
    ]
    .iter()
    .any(|needle| hay.contains(needle))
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

/// Extract a bounded, credential- and URL-free upstream diagnostic error message
/// for customer-actionable 4xx/429 rejections (e.g., invalid image dimensions,
/// context length exceeded, content safety refusal, invalid JSON schema).
/// Never exposes upstream credentials, supplier billing/account state, or URLs.
pub(super) fn sanitize_upstream_error_message(
    status: axum::http::StatusCode,
    body: &[u8],
) -> Option<String> {
    // Never reflect provider account/auth/rate-limit internal messages on 401/402/403/429
    // (supplier credential & quota boundary; 429 carries Retry-After cleanly instead).
    if matches!(status.as_u16(), 401..=403 | 429) {
        return None;
    }
    let parsed = serde_json::from_slice::<Value>(body).ok()?;
    let raw = parsed
        .pointer("/error/message")
        .or_else(|| parsed.get("message"))
        .or_else(|| parsed.get("detail"))
        .and_then(Value::as_str)?;
    let collapsed: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let lower = collapsed.to_ascii_lowercase();
    for forbidden in [
        "api key",
        "api_key",
        "apikey",
        "authorization",
        "bearer ",
        "credit balance",
        "insufficient credits",
        "insufficient funds",
        "billing",
        "openrouter",
        "qiniu",
        "babelark",
        "fastrouter",
        "deepseek.com",
        "private-upstream",
        "stack trace",
        "traceback",
        "sk-",
        "niu_",
        "aiza",
        "akia",
    ] {
        if lower.contains(forbidden) {
            return None;
        }
    }
    // Strip any URL tokens cleanly so internal upstream links never leak.
    let scrubbed = collapsed
        .split(' ')
        .filter(|token| {
            let t = token.to_ascii_lowercase();
            !(t.starts_with("http://") || t.starts_with("https://") || t.contains("://"))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = scrubbed.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bounded: String = trimmed.chars().take(400).collect();
    Some(bounded)
}

/// Read only a bounded error envelope and classify a known regional or allowlisted refusal,
/// preserving sanitized customer-actionable 4xx/429 diagnostic messages without exposing
/// credentials, supplier account info, or URLs.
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
    if is_regional_rejection(status, &body) {
        tracing::warn!(
            upstream_status = status.as_u16(),
            regional = true,
            "Provider rejected inference request"
        );
        return ApiError::upstream_status(status, true);
    }
    let sanitized_detail = sanitize_upstream_error_message(status, &body);
    if let Some((kind, fallback_message)) = classify_upstream_rejection(status, &body) {
        tracing::warn!(
            upstream_status = status.as_u16(),
            classified_kind = kind,
            retry_after_seconds = ?retry_after,
            "Provider rejected inference request"
        );
        let effective_message: std::borrow::Cow<'static, str> = match sanitized_detail {
            Some(detail) if matches!(status.as_u16(), 400 | 404 | 413 | 422 | 429) => {
                std::borrow::Cow::Owned(detail)
            }
            _ => std::borrow::Cow::Borrowed(fallback_message),
        };
        return ApiError::upstream_classified(status, kind, effective_message, retry_after);
    }
    tracing::warn!(
        upstream_status = status.as_u16(),
        regional = false,
        retry_after_seconds = ?retry_after,
        "Provider rejected inference request"
    );
    let mut err = ApiError::upstream_status(status, false).with_retry_after(retry_after);
    if let Some(detail) = sanitized_detail
        && matches!(status.as_u16(), 400 | 404 | 413 | 422)
    {
        err = err.with_message(detail);
    }
    err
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

pub(super) async fn inspect_request_input_with_prefetched(
    state: &AppState,
    principal: &niu_storage::Principal,
    public_model: &str,
    model: &crate::config::ModelConfig,
    protocol: crate::guardrails::input::Protocol,
    body: &mut Value,
    prefetched: Option<Result<Option<niu_storage::GuardrailSnapshot>, niu_storage::StoreError>>,
) -> Result<niu_storage::GuardrailSnapshot, ApiError> {
    inspect_request_input_inner(
        state,
        principal,
        public_model,
        &model.provider,
        protocol,
        body,
        false,
        prefetched,
    )
    .await
}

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
    inspect_request_input_inner(
        state,
        principal,
        public_model,
        provider,
        protocol,
        body,
        allow_image_requirements,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn inspect_request_input_inner(
    state: &AppState,
    principal: &niu_storage::Principal,
    public_model: &str,
    provider: &str,
    protocol: crate::guardrails::input::Protocol,
    body: &mut Value,
    allow_image_requirements: bool,
    prefetched: Option<Result<Option<niu_storage::GuardrailSnapshot>, niu_storage::StoreError>>,
) -> Result<niu_storage::GuardrailSnapshot, ApiError> {
    if allow_image_requirements && protocol != crate::guardrails::input::Protocol::VideoText {
        return Err(ApiError::permission_denied_message(
            "Image guardrail requirements are only supported on video text admission requests",
        ));
    }
    let scope = principal.scope();
    let fetched = match prefetched {
        Some(result) => result,
        None => {
            state
                .store
                .guardrail_snapshot(scope, principal.key_id())
                .await
        }
    };
    let mut snapshot = fetched.map_err(ApiError::from_store)?.ok_or_else(|| {
        ApiError::permission_denied_message(
            "This API key is no longer authorized for workspace inference",
        )
    })?;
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
                if policy.requires_output_gate() {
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
                    return Err(ApiError::permission_denied_message(
                        "Required output filtering is incompatible with pass-through delivery. No request was sent. Ask the workspace owner to review the policy.",
                    ));
                }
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
                    | crate::guardrails::input::Protocol::Decisions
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
            return Err(ApiError::permission_denied_message(
                "This workspace guardrail configuration exceeds the supported detector limit",
            ));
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

pub(crate) const DEFAULT_RESERVATION_COMPLETION_BOUND: i64 = 4_096;
const TOKENS_PER_MEDIA_ITEM: i64 = 2_000;
const PROMPT_SAFETY_MARGIN_TOKENS: i64 = 16;

fn walk_prompt_value(value: &Value, text_bytes: &mut usize, media_items: &mut usize) {
    match value {
        Value::Null | Value::Bool(_) => {}
        Value::Number(_) => {
            *text_bytes = text_bytes.saturating_add(3);
        }
        Value::String(s) => {
            *text_bytes = text_bytes.saturating_add(s.len());
        }
        Value::Array(items) => {
            for item in items {
                walk_prompt_value(item, text_bytes, media_items);
            }
        }
        Value::Object(map) => {
            if matches!(
                map.get("type").and_then(Value::as_str),
                Some(
                    "image_url"
                        | "input_image"
                        | "input_file"
                        | "input_audio"
                        | "image"
                        | "document"
                )
            ) {
                *media_items = media_items.saturating_add(1);
                return;
            }
            if map.contains_key("inlineData") || map.contains_key("fileData") {
                *media_items = media_items.saturating_add(1);
                for (key, child) in map {
                    if key != "inlineData" && key != "fileData" {
                        *text_bytes = text_bytes.saturating_add(key.len());
                        walk_prompt_value(child, text_bytes, media_items);
                    }
                }
                return;
            }
            for (key, child) in map {
                *text_bytes = text_bytes.saturating_add(key.len());
                walk_prompt_value(child, text_bytes, media_items);
            }
        }
    }
}

// Keep the separate accounting for embedding, decision and video payloads.
fn estimated_hold(body: &Value, protocol: crate::guardrails::input::Protocol) -> i64 {
    use crate::guardrails::input::Protocol;
    let mut text_bytes = 0usize;
    let mut media_items = 0usize;
    let fields: &[&str] = match protocol {
        Protocol::Embeddings => &["input"],
        Protocol::Decisions => &["state", "questions"],
        Protocol::VideoText => &[],
        Protocol::Chat | Protocol::Messages | Protocol::Responses | Protocol::GenerateContent => {
            if let Some(object) = body.as_object() {
                return crate::prompt_size::PromptSize::measure(object, protocol).hold_tokens();
            }
            &[]
        }
    };
    if fields.is_empty() || !body.is_object() {
        walk_prompt_value(body, &mut text_bytes, &mut media_items);
    } else {
        for field in fields {
            if let Some(value) = body.get(*field) {
                walk_prompt_value(value, &mut text_bytes, &mut media_items);
            }
        }
    }
    let text_tokens = i64::try_from(text_bytes.div_ceil(3)).unwrap_or(i64::MAX);
    let media_tokens = i64::try_from(media_items)
        .unwrap_or(i64::MAX)
        .saturating_mul(TOKENS_PER_MEDIA_ITEM);
    text_tokens
        .saturating_add(media_tokens)
        .saturating_add(PROMPT_SAFETY_MARGIN_TOKENS)
        .max(1)
}

/// Estimate prompt tokens from actual request text bytes and media attachments
/// instead of reserving the model's entire maximum context window. Base64 image
/// and document payloads are priced using a bounded per-item allowance rather
/// than raw byte length.
pub(crate) fn estimate_prompt_tokens(
    body: &Value,
    protocol: crate::guardrails::input::Protocol,
    max_input_tokens: Option<i64>,
) -> i64 {
    let estimated = estimated_hold(body, protocol);
    match max_input_tokens {
        Some(limit) if limit > 0 => estimated.clamp(1, limit),
        Some(0) => 0,
        _ => estimated.min(1_000_000),
    }
}

/// Estimate bounded completion tokens for balance reservation and TPM admission.
/// When callers omit `max_tokens` / `max_completion_tokens` / `max_output_tokens`,
/// reserve a bounded default (`min(max_output_tokens, 4_096)`) rather than the
/// model's entire maximum output window (e.g. 128k).
pub(crate) fn estimate_completion_tokens(
    body: &Value,
    protocol: crate::guardrails::input::Protocol,
    caller_completion_bound: Option<i64>,
    max_output_tokens: Option<i64>,
) -> i64 {
    if protocol == crate::guardrails::input::Protocol::Embeddings {
        return 0;
    }
    let default_cap = match max_output_tokens {
        Some(limit) if limit > 0 => limit.min(DEFAULT_RESERVATION_COMPLETION_BOUND),
        Some(0) => 0,
        _ => DEFAULT_RESERVATION_COMPLETION_BOUND,
    };
    let per_choice = match caller_completion_bound.filter(|&v| v > 0) {
        Some(explicit) => match max_output_tokens {
            Some(limit) if limit > 0 => explicit.min(limit),
            Some(0) => 0,
            _ => explicit.min(1_000_000),
        },
        None => default_cap,
    };
    let choices = if protocol == crate::guardrails::input::Protocol::Chat {
        body.get("n")
            .and_then(Value::as_i64)
            .filter(|&n| n > 1)
            .map_or(1, |n| n.min(16))
    } else {
        1
    };
    per_choice.saturating_mul(choices)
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
    let max_input = model.pricing.as_ref().map(|price| price.max_input_tokens);
    let max_output = model
        .pricing
        .as_ref()
        .map(|_| model.effective_max_output_tokens());
    let estimated_prompt = estimate_prompt_tokens(request_body, protocol, max_input);
    let reserved_completion =
        estimate_completion_tokens(request_body, protocol, completion_bound, max_output);
    let (token_bound, token_bound_estimator) =
        if protocol == crate::guardrails::input::Protocol::VideoText {
            (
                None,
                niu_storage::TokenBoundEstimator::SerializedUtf8PlusOutput,
            )
        } else {
            (
                estimated_prompt
                    .checked_add(reserved_completion)
                    .filter(|&total| total > 0),
                niu_storage::TokenBoundEstimator::EstimatedPromptPlusOutput,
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
        let policy = parse_cached_policy_draft(cache_key, policy).map_err(|_| {
            ApiError::permission_denied_message(
                "This workspace guardrail policy could not be evaluated for this API key",
            )
        })?;
        if let Some(output) = &policy.output {
            if policy.requires_output_gate() {
                return Err(ApiError::permission_denied_message(
                    "Required output filtering is incompatible with pass-through delivery. No request was sent.",
                ));
            }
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
    let revision = if managed_route.is_none() && personal_route.is_none() && !is_private_codex {
        static_route_revision(state, model).ok_or_else(ApiError::unavailable)?
    } else {
        route_revision(model)
    };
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
            .map_err(|err| {
                if matches!(err, niu_storage::StoreError::ManagedRouteChanged) {
                    crate::vendors::publication::invalidate_local_snapshot();
                }
                ApiError::from_inference_store(err)
            })?;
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
            .map_err(|err| {
                if matches!(err, niu_storage::StoreError::ManagedRouteChanged) {
                    crate::vendors::publication::invalidate_local_snapshot();
                }
                ApiError::from_inference_store(err)
            })?;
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
                    prompt_bound: estimated_prompt,
                    completion_bound: reserved_completion,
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
            .map_err(|err| {
                if matches!(err, niu_storage::StoreError::ManagedRouteChanged) {
                    crate::vendors::publication::invalidate_local_snapshot();
                }
                ApiError::from_inference_store(err)
            })?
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
    crate::filter_coordinator::mark_dispatched();
    crate::request_timings::dispatched(&state.store, attempt);
    Ok(DispatchContext {
        buffered_stream_output,
        stream_output_observation,
        retained_input,
        output_rules,
        output_observe_rules,
        protocol,
        scope,
        key_id: principal.key_id(),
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
        crate::guardrails::input::Protocol::Decisions => "decisions",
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

/// A rotated static credential must earn new evidence even if its environment
/// variable name stays the same. Persist only an opaque, route-specific revision.
pub(crate) fn static_route_revision(
    state: &AppState,
    model: &crate::config::ModelConfig,
) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"niu/static-route/v1");
    digest.update(route_revision(model));
    // Output modalities determine which provider endpoint receives an image request.
    digest.update([
        u8::from(
            model
                .catalog
                .output_modalities
                .iter()
                .any(|m| m.eq_ignore_ascii_case("image")),
        ),
        u8::from(
            model
                .catalog
                .output_modalities
                .iter()
                .any(|m| m.eq_ignore_ascii_case("text")),
        ),
    ]);
    digest.update(state.provider_key(&model.api_key_env)?.as_bytes());
    Some(format!("{:x}", digest.finalize()))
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
                max_output_tokens: model.effective_max_output_tokens(),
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
    if dispatch.output_rules.is_empty() {
        // Observe only a bounded, already-materialized copy. Never consume
        // the delivery body or make it wait for diagnostics storage.
        let Some(permit) = OBSERVED_OUTPUT_SLOTS.clone().try_acquire_owned().ok() else {
            tracing::warn!(attempt_id = %dispatch.attempt, "output observation at capacity");
            return response;
        };
        let original = response
            .extensions()
            .get::<BufferedJsonOutput>()
            .ok_or(InspectionError::UnsupportedContent)
            .and_then(|o| {
                crate::inference_schema::json_serialized_len_within(&o.0, 1024 * 1024)
                    .map(|_| o.0.clone())
                    .map_err(|_| InspectionError::ResourceLimit)
            });
        let state = state.clone();
        let (scope, attempt, protocol) = (dispatch.scope, dispatch.attempt, dispatch.protocol);
        let rules = dispatch.output_observe_rules.clone();
        state.diagnostic_writes.clone().spawn(async move {
            let _permit = permit;
            observe_complete_output(
                &state,
                scope,
                attempt,
                protocol,
                original.as_ref().map_err(|e| *e),
                &rules,
                started,
            )
            .await;
        });
        return response;
    }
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
            parts.extensions.insert(BufferedJsonOutput(original));
            return Response::from_parts(parts, axum::body::Body::empty());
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
            Ok(value) => {
                parts.extensions.insert(BufferedJsonOutput(value));
                Response::from_parts(parts, axum::body::Body::empty())
            }
            Err(()) => ApiError::guardrail_output_withheld().into_response(),
        };
    }
    // Provider JSON already has a transport bound. Allow serialization overhead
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
        Ok(value) => {
            parts.extensions.insert(BufferedJsonOutput(value));
            Response::from_parts(parts, axum::body::Body::empty())
        }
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

fn extract_completion_id(value: &Value) -> Option<String> {
    let valid = |key: &str| -> Option<&str> {
        let raw = value.get(key)?.as_str()?.trim();
        (!raw.is_empty() && raw.len() <= 200 && !raw.chars().any(char::is_control)).then_some(raw)
    };
    match (valid("id"), valid("responseId")) {
        (Some(id), Some(resp_id)) if id == resp_id => Some(id.to_owned()),
        (Some(_), Some(_)) => None, // Conflicting IDs: never overwrite or guess.
        (Some(id), None) => Some(id.to_owned()),
        (None, Some(resp_id)) => Some(resp_id.to_owned()),
        (None, None) => None,
    }
}

pub(super) async fn apply_key_rate_limit_headers(
    state: &AppState,
    scope: niu_storage::TenantScope,
    key_id: Uuid,
    headers: &mut HeaderMap,
) {
    let Ok(Ok(Some(snapshot))) = tokio::time::timeout(
        std::time::Duration::from_millis(150),
        state.store.key_rate_limit_snapshot(scope, key_id),
    )
    .await
    else {
        return;
    };
    if let Some(limit) = snapshot.requests_per_minute
        && let Ok(val) = HeaderValue::from_str(&limit.to_string())
    {
        headers.insert("x-ratelimit-limit-requests", val);
    }
    if let Some(remaining) = snapshot.remaining_requests
        && let Ok(val) = HeaderValue::from_str(&remaining.to_string())
    {
        headers.insert("x-ratelimit-remaining-requests", val);
    }
    if let Some(reset) = snapshot.reset_requests_seconds
        && let Ok(val) = HeaderValue::from_str(&format!("{reset}s"))
    {
        headers.insert("x-ratelimit-reset-requests", val);
    }
    if let Some(limit) = snapshot.tokens_per_minute
        && let Ok(val) = HeaderValue::from_str(&limit.to_string())
    {
        headers.insert("x-ratelimit-limit-tokens", val);
    }
    if let Some(remaining) = snapshot.remaining_tokens
        && let Ok(val) = HeaderValue::from_str(&remaining.to_string())
    {
        headers.insert("x-ratelimit-remaining-tokens", val);
    }
    if let Some(reset) = snapshot.reset_tokens_seconds
        && let Ok(val) = HeaderValue::from_str(&format!("{reset}s"))
    {
        headers.insert("x-ratelimit-reset-tokens", val);
    }
    if let Some(limit) = snapshot.max_concurrent_requests
        && let Ok(val) = HeaderValue::from_str(&limit.to_string())
    {
        headers.insert("x-ratelimit-limit-concurrency", val);
    }
    if let Some(remaining) = snapshot.remaining_concurrency
        && let Ok(val) = HeaderValue::from_str(&remaining.to_string())
    {
        headers.insert("x-ratelimit-remaining-concurrency", val);
    }
}

pub(super) async fn finalize_response(
    state: &AppState,
    mut dispatch: DispatchContext,
    result: Result<ProviderResponse, ApiError>,
) -> Response {
    let mut response = match result {
        Ok(mut result) if result.completed => {
            // Capture real upstream completion_id before output guardrails can
            // withhold or replace the response body so paid accounting evidence
            // is never lost.
            let modalities = result
                .response
                .extensions_mut()
                .remove::<Vec<niu_storage::ModalityTokenDetail>>()
                .unwrap_or_default();
            let pre_guardrail_completion_id = result
                .response
                .extensions()
                .get::<BufferedJsonOutput>()
                .and_then(|BufferedJsonOutput(value)| extract_completion_id(value));
            if !dispatch.output_rules.is_empty() || !dispatch.output_observe_rules.is_empty() {
                result.response = inspect_complete_output(state, &dispatch, result.response).await;
            }
            let mut buffered_value = result
                .response
                .extensions_mut()
                .remove::<BufferedJsonOutput>()
                .map(|BufferedJsonOutput(value)| value);
            let completion_id = pre_guardrail_completion_id
                .or_else(|| buffered_value.as_ref().and_then(extract_completion_id));
            if let Some(mut guard) = dispatch.pending_cancellation.take() {
                guard.disarmed = true;
            }
            let gateway_writes = state.gateway_writes.clone();
            let store = state.store.clone();
            let scope = dispatch.scope;
            let attempt_id = dispatch.attempt;
            let priced = dispatch.priced;
            let finish_reasons = result.finish_reasons.take();
            let token_categories = result.token_categories;
            let usage = result.usage;
            let provider_model = result.provider_model;
            let completion = state.diagnostic_writes.spawn(async move {
                gateway_writes
                    .persist_observation(
                        &store,
                        niu_storage::GatewayCompletion {
                            finish_reasons,
                            token_categories,
                            scope,
                            attempt_id,
                            usage,
                            provider_model,
                        },
                        completion_id,
                        modalities,
                        priced,
                        crate::admission::Observation::Buffered,
                    )
                    .await;
            });
            crate::admission::wait_for_completion(&state.diagnostic_writes, completion).await;
            if priced
                && let Ok(Ok(Some(charge))) = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    state.store.settled_customer_charge(scope, attempt_id),
                )
                .await
            {
                if let Some(value) = buffered_value.as_mut() {
                    crate::customer_response::inject_customer_cost(
                        value,
                        charge.amount_nanos,
                        &charge.currency,
                    );
                }
                if let Ok(currency) = HeaderValue::from_str(&charge.currency) {
                    result
                        .response
                        .headers_mut()
                        .insert("x-niu-billing-currency", currency.clone());
                    result
                        .response
                        .headers_mut()
                        .insert("x-niu-cost-currency", currency);
                }
                if let Ok(nanos) = HeaderValue::from_str(&charge.amount_nanos.to_string()) {
                    result
                        .response
                        .headers_mut()
                        .insert("x-niu-cost-nanos", nanos);
                }
            }
            if let Some(value) = buffered_value {
                let (parts, _) = result.response.into_parts();
                result.response = materialize_json_response(parts, value);
            }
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
            if dispatch.priced
                && let Some(tariff) =
                    crate::customer_response::response_tariff(&state.store, dispatch.attempt).await
                && let Ok(currency) = HeaderValue::from_str(&tariff.currency)
            {
                result
                    .response
                    .headers_mut()
                    .insert("x-niu-billing-currency", currency.clone());
                result
                    .response
                    .headers_mut()
                    .insert("x-niu-cost-currency", currency);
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
        response
            .headers_mut()
            .insert("x-niu-attempt-id", value.clone());
        response.headers_mut().insert("x-niu-generation-id", value);
    }
    apply_key_rate_limit_headers(
        state,
        dispatch.scope,
        dispatch.key_id,
        response.headers_mut(),
    )
    .await;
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
    pub(super) key_id: Uuid,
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

/// Update per-model upstream health on live inference outcomes without cooling
/// down healthy sibling models on the same upstream API key.
/// - Confirmed live completion (`2xx` with `attempts.execution = 'confirmed_completed'`
///   dispatched strictly after the latest failure): recovers isolated health/cooldown.
/// - Live `429` (`rate_limited`): isolates ONLY `(vendor_id, model_alias)` respecting
///   upstream `Retry-After` (up to 3600s), never cooling down sibling models.
/// - Live `402` or `429 insufficient_quota`: applies account-scoped credential cooldown.
/// - Live `451` / regional `403` (`region_unavailable`), `403` (`refused`), or
///   `404` (`not_found`): isolates `(vendor_id, model_alias)` until new valid
///   execution evidence is recorded after the failure.
#[allow(clippy::too_many_arguments)]
pub(super) async fn record_per_model_health_outcome(
    state: &AppState,
    scope: Option<niu_storage::TenantScope>,
    attempt_id: Option<uuid::Uuid>,
    vendor_id: Option<uuid::Uuid>,
    vendor_revision: Option<i64>,
    model_alias: Option<&str>,
    is_success: bool,
    http_status: Option<u16>,
    failure: Option<niu_storage::RequestFailure>,
    retry_after_seconds: Option<u32>,
    is_quota_exhausted: bool,
) {
    let (Some(vendor_id), Some(alias)) = (vendor_id, model_alias) else {
        return;
    };
    if is_success {
        if let (Some(scope), Some(attempt_id)) = (scope, attempt_id) {
            // A best-effort health update must not add another pool timeout
            // to a paid response. The store still requires a durable receipt.
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(250),
                state.store.record_verified_execution_recovery_from_attempt(
                    scope,
                    attempt_id,
                    vendor_id,
                    alias,
                    http_status.map(i32::from),
                ),
            )
            .await;
        }
        return;
    }
    if is_quota_exhausted {
        let _ = state
            .store
            .record_vendor_retry_after_cooldown_for_revision(
                vendor_id,
                vendor_revision,
                i64::from(retry_after_seconds.unwrap_or(60)),
                retry_after_seconds.is_some(),
                http_status.map(i32::from),
                Some("insufficient_quota"),
            )
            .await;
        return;
    }
    let Some(failure) = failure else {
        return;
    };
    let retry_after_i32 = retry_after_seconds.and_then(|s| i32::try_from(s).ok());
    let classification = match (failure.kind, failure.upstream_http_status) {
        (niu_storage::RequestFailureKind::UpstreamRegionUnavailable, status) => Some((
            "region_unavailable",
            status.map(i32::from).or(Some(451)),
            900_i64,
        )),
        (niu_storage::RequestFailureKind::UpstreamAccountRestricted, _) => {
            Some(("refused", Some(403), 30_i64))
        }
        (niu_storage::RequestFailureKind::UpstreamHttpError, Some(403)) => {
            Some(("refused", Some(403), 30_i64))
        }
        (niu_storage::RequestFailureKind::UpstreamHttpError, Some(404)) => {
            Some(("not_found", Some(404), 30_i64))
        }
        (niu_storage::RequestFailureKind::UpstreamHttpError, Some(429)) => {
            Some(("rate_limited", Some(429), 30_i64))
        }
        _ => None,
    };
    if let Some((status, recorded_http_status, base_backoff)) = classification {
        let _ = state
            .store
            .record_vendor_model_unhealthy_for_revision(
                vendor_id,
                vendor_revision,
                alias,
                status,
                recorded_http_status,
                base_backoff,
                retry_after_i32,
            )
            .await;
    }
}

#[cfg(test)]
mod upstream_rejection_tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn parses_and_preserves_integer_and_http_date_retry_after_headers() {
        let now = utc_ymdhms_to_epoch(2026, 10, 21, 7, 20, 0).unwrap();
        let mut headers = HeaderMap::new();
        assert_eq!(parse_retry_after_seconds_at(&headers, now), None);

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("42"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(42));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("999"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(999));

        // Multi-hour and multi-day Retry-After (> 3600s) MUST NOT be truncated to 3600s!
        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("7200"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(7200));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("86400"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(86400));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("0"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), None);

        // Future IMF-fixdate (8 minutes = 480s after `now`)
        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(480));

        // Future IMF-fixdate > 1 hour (4 hours 8 minutes = 14880s) MUST NOT be truncated to 3600s!
        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2026 11:28:00 GMT"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(14880));

        // Future RFC 850 and asctime HTTP-dates
        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wednesday, 21-Oct-26 09:20:00 GMT"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(7200));

        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wed Oct 21 08:20:00 2026"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), Some(3600));

        // Past HTTP-date returns None.
        headers.insert(
            axum::http::header::RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2026 07:10:00 GMT"),
        );
        assert_eq!(parse_retry_after_seconds_at(&headers, now), None);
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

    #[test]
    fn extracts_real_completion_ids_across_all_four_protocols_without_fabricating() {
        assert_eq!(
            extract_completion_id(&json!({"id": "chatcmpl-123"})).as_deref(),
            Some("chatcmpl-123")
        );
        assert_eq!(
            extract_completion_id(&json!({"id": "resp_456"})).as_deref(),
            Some("resp_456")
        );
        assert_eq!(
            extract_completion_id(&json!({"id": "msg_789"})).as_deref(),
            Some("msg_789")
        );
        assert_eq!(
            extract_completion_id(&json!({"responseId": "gem_resp_001"})).as_deref(),
            Some("gem_resp_001")
        );
        assert_eq!(
            extract_completion_id(&json!({"id": "same_id", "responseId": "same_id"})).as_deref(),
            Some("same_id")
        );
        // Conflicting IDs, control characters, empty, or absent -> None (never fabricate or overwrite).
        assert_eq!(
            extract_completion_id(&json!({"id": "id_a", "responseId": "id_b"})),
            None
        );
        assert_eq!(extract_completion_id(&json!({"id": "   "})), None);
        assert_eq!(extract_completion_id(&json!({"id": "bad\nid"})), None);
        assert_eq!(extract_completion_id(&json!({"choices": []})), None);
    }

    #[test]
    fn estimate_prompt_tokens_shares_protocol_footprint_for_holds() {
        use crate::guardrails::input::Protocol;

        let large_blob = "A".repeat(200_000);
        for (protocol, body) in [
            (
                Protocol::Chat,
                json!({"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":format!("data:image/png;base64,{large_blob}")}}]}]}),
            ),
            (
                Protocol::Responses,
                json!({"input":[{"type":"function_call_output","call_id":"c1","output":[{"type":"input_image","image_url":format!("data:image/png;base64,{large_blob}")}]}]}),
            ),
            (
                Protocol::Messages,
                json!({"messages":[{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":large_blob}}]}]}]}),
            ),
            (
                Protocol::GenerateContent,
                json!({"contents":[{"role":"user","parts":[{"functionResponse":{"name":"shot","response":{"ok":true},"parts":[{"inlineData":{"mimeType":"image/png","data":large_blob}}]}}]}]}),
            ),
        ] {
            let hold = estimate_prompt_tokens(&body, protocol, Some(31_744));
            assert!(
                (2_000..2_200).contains(&hold),
                "protocol {protocol:?} hold should exclude inline binary data, got {hold}"
            );
        }

        // Large text prompt is clamped by max_input_tokens when provided.
        let huge_chat = json!({"messages":[{"role":"user","content":"z".repeat(200_000)}]});
        assert_eq!(
            estimate_prompt_tokens(&huge_chat, Protocol::Chat, Some(31_744)),
            31_744
        );
        assert_eq!(
            estimate_prompt_tokens(&huge_chat, Protocol::Chat, Some(0)),
            0
        );
    }
}
