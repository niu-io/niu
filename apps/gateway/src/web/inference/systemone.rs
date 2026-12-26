//! Native TypeSafe / Jev System One (`/v1/systemone`) structured-judgment endpoint.
//!
//! - Enforces full model and workspace `pool/` authorization under `Protocol::Decisions`,
//!   ensuring structured user payloads are never dispatched to ordinary chat sources that
//!   are not authorized for the decisions/System One protocol.
//! - Obeys the Gateway Pass-Through Charter on all real dispatched traffic: returns the
//!   upstream's exact HTTP status code, unmodified response body, and safe response headers
//!   (including HTTP `451` and any 2xx response regardless of schema or missing usage).
//! - Extracts optional upstream `model` and `usage` on a best-effort basis without ever
//!   confiscating a paid response; missing usage evidence leaves the attempt explicitly
//!   `reconciliation_required` / uncertain without re-dispatching.
//! - Bills shared `state` input ONCE per call via standard attempt admission, pre-dispatch
//!   procurement pinning, and settlement accounting.

use std::{sync::atomic::Ordering, time::Duration};

use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

use super::common::*;

const MAX_SYSTEMONE_PASSTHROUGH_BYTES: usize = 32 * 1024 * 1024;

/// Copy only safe, non-hop-by-hop, non-credential upstream response headers.
fn copy_safe_upstream_headers(upstream: &HeaderMap, target: &mut HeaderMap) {
    const SAFE_HEADERS: &[&str] = &[
        "content-type",
        "retry-after",
        "x-request-id",
        "cache-control",
        "content-language",
        "etag",
        "vary",
    ];
    for name in SAFE_HEADERS {
        let header_name = HeaderName::from_static(name);
        for value in upstream.get_all(&header_name) {
            if let Ok(cloned) = HeaderValue::from_bytes(value.as_bytes()) {
                target.append(header_name.clone(), cloned);
            }
        }
    }
}

/// Forward native TypeSafe request headers (e.g. `TypeSafe-Danger-Zone-Images`,
/// `TypeSafe-Danger-Zone-Long-Context`) verbatim to upstream while stripping credentials
/// and hop-by-hop headers.
fn collect_safe_systemone_request_headers(incoming: &HeaderMap) -> Vec<(HeaderName, HeaderValue)> {
    let mut forwarded = Vec::new();
    for (name, value) in incoming {
        let lower = name.as_str().to_ascii_lowercase();
        if lower.starts_with("typesafe-") && value.to_str().is_ok() {
            forwarded.push((name.clone(), value.clone()));
        }
    }
    forwarded
}

/// Validate client request shape BEFORE dispatch per official TypeSafe System One schema
/// (`SystemOneRequest`):
/// - `state`: string | object | array (non-null)
/// - `questions`: non-empty object where every value is a typed question object `{ type: string, ... }`
///   (never bare strings), with `choice` requiring an object `criteria` and `score` requiring an
///   array `criteria`. Unknown future `type` values and extra native fields are preserved verbatim.
/// - `assets`: optional non-empty object when present.
fn validate_systemone_request_object(
    object: &serde_json::Map<String, Value>,
) -> Result<(), ApiError> {
    match object.get("state") {
        Some(Value::String(_) | Value::Object(_) | Value::Array(_)) => {}
        _ => {
            return Err(ApiError::invalid_request(
                "System One requires state as a string, JSON object, or JSON array",
            ));
        }
    }
    let Some(questions) = object.get("questions").and_then(Value::as_object) else {
        return Err(ApiError::invalid_request(
            "System One requires a non-empty named questions object",
        ));
    };
    if questions.is_empty() {
        return Err(ApiError::invalid_request(
            "System One requires at least one named question",
        ));
    }
    for (name, question) in questions {
        if name.trim().is_empty() {
            return Err(ApiError::invalid_request(
                "Question names must be non-empty",
            ));
        }
        let Some(q_obj) = question.as_object() else {
            return Err(ApiError::invalid_request(
                "Each question in 'questions' must be an object with a 'type' field (e.g. {\"type\":\"noul\",\"instructions\":\"...\"})",
            ));
        };
        let Some(q_type) = q_obj
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            return Err(ApiError::invalid_request(
                "Each question must specify a non-empty string 'type' (noul, choice, score, or box)",
            ));
        };
        match q_type {
            "choice" => {
                let valid = q_obj
                    .get("criteria")
                    .and_then(Value::as_object)
                    .is_some_and(|c| !c.is_empty() && c.len() <= 255);
                if !valid {
                    return Err(ApiError::invalid_request(
                        "Choice questions require a non-empty criteria object (1-255 options)",
                    ));
                }
            }
            "score" => {
                let valid = q_obj
                    .get("criteria")
                    .and_then(Value::as_array)
                    .is_some_and(|c| !c.is_empty() && c.len() <= 10);
                if !valid {
                    return Err(ApiError::invalid_request(
                        "Score questions require a non-empty criteria array (1-10 levels)",
                    ));
                }
            }
            _ => {
                // noul, box, or future upstream question types pass through with native fields intact.
            }
        }
    }
    if let Some(assets) = object.get("assets")
        && !assets.is_null()
        && !assets.as_object().is_some_and(|a| !a.is_empty())
    {
        return Err(ApiError::invalid_request(
            "When supplied, assets must be a non-empty JSON object keyed by placeholder",
        ));
    }
    Ok(())
}

/// Best-effort extraction of provider-reported usage from a System One response body.
/// Never rejects or mutates the upstream body; missing or unparseable usage returns `None`
/// so the completed attempt is marked `reconciliation_required` without confiscating the result.
fn extract_systemone_usage_best_effort(value: &Value) -> Option<(u64, u64)> {
    let usage = value.get("usage")?.as_object()?;
    let prompt = usage
        .get("prompt_tokens")
        .or_else(|| usage.get("input_tokens"))
        .and_then(Value::as_u64)?;
    let completion = if let Some(explicit) = usage
        .get("completion_tokens")
        .or_else(|| usage.get("output_tokens"))
        .and_then(Value::as_u64)
    {
        explicit
    } else if let Some(total) = usage.get("total_tokens").and_then(Value::as_u64)
        && total >= prompt
    {
        total - prompt
    } else {
        return None;
    };
    Some((prompt, completion))
}

fn classify_systemone_failure(
    status: StatusCode,
    body_bytes: &[u8],
) -> niu_storage::RequestFailure {
    let preview = std::str::from_utf8(&body_bytes[..body_bytes.len().min(512)])
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = if status == StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
        || (status == StatusCode::FORBIDDEN
            && (preview.contains("region")
                || preview.contains("country")
                || preview.contains("territory")
                || preview.contains("unsupported_country")))
    {
        niu_storage::RequestFailureKind::UpstreamRegionUnavailable
    } else if status == StatusCode::FORBIDDEN {
        niu_storage::RequestFailureKind::UpstreamAccountRestricted
    } else {
        niu_storage::RequestFailureKind::UpstreamHttpError
    };
    niu_storage::RequestFailure {
        kind,
        upstream_http_status: Some(status.as_u16()),
        transport_phase: None,
    }
}

/// ```openapi
/// {
///   "path": "/v1/systemone",
///   "method": "post",
///   "operation": {
///     "operationId": "createSystemOne",
///     "summary": "Create a System One structured judgment response",
///     "description": "Native TypeSafe / Jev System One structured-judgment endpoint. Evaluates one or more named typed questions (`noul`, `choice`, `score`, `box`, or future native upstream question objects) against a shared `state` payload in a single upstream call so shared input tokens are billed once. Enforces workspace model and `pool/` authorization under the `decisions` protocol so structured payloads are never dispatched to ordinary chat sources. Obeys the Gateway Pass-Through Charter: every dispatched upstream response (including HTTP 451 region blocks and 2xx bodies with partial or missing usage metadata) is returned faithfully with its original status, unmodified body, and safe headers while missing billing evidence is marked for reconciliation rather than confiscating the result.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       {
///         "name": "TypeSafe-Danger-Zone-Images",
///         "in": "header",
///         "required": false,
///         "description": "Optional native TypeSafe opt-in header forwarded verbatim to enable image asset evaluation when supported by the upstream model.",
///         "schema": { "type": "string" }
///       },
///       {
///         "name": "TypeSafe-Danger-Zone-Long-Context",
///         "in": "header",
///         "required": false,
///         "description": "Optional native TypeSafe opt-in header forwarded verbatim to allow extended context windows when supported by the upstream model.",
///         "schema": { "type": "string" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": ["model", "state", "questions"],
///             "properties": {
///               "model": {
///                 "type": "string",
///                 "description": "Public model name or authorized `pool/<alias>` enabled for the `decisions` protocol (for example `typesafe/jev-1.14`)."
///               },
///               "state": {
///                 "description": "Shared input state evaluated across all questions (string, JSON object, or JSON array).",
///                 "oneOf": [
///                   { "type": "string" },
///                   { "type": "object", "additionalProperties": true },
///                   { "type": "array", "items": {} }
///                 ]
///               },
///               "questions": {
///                 "type": "object",
///                 "minProperties": 1,
///                 "description": "Named map of typed question objects (`type`: `noul`, `choice`, `score`, `box`, or native upstream extension).",
///                 "additionalProperties": {
///                   "type": "object",
///                   "required": ["type"],
///                   "properties": {
///                     "type": { "type": "string" },
///                     "instructions": { "type": "string" },
///                     "criteria": {
///                       "description": "For `choice`, a non-empty option map (1-255 entries). For `score`, a non-empty rubric array (1-10 levels)."
///                     }
///                   },
///                   "additionalProperties": true
///                 }
///               },
///               "assets": {
///                 "type": "object",
///                 "minProperties": 1,
///                 "description": "Optional named asset map keyed by placeholder referenced inside `state`.",
///                 "additionalProperties": true
///               }
///             },
///             "additionalProperties": true
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Faithful upstream System One structured judgment response",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "properties": {
///                 "id": { "type": "string" },
///                 "model": { "type": "string" },
///                 "answers": {
///                   "type": "object",
///                   "additionalProperties": {
///                     "type": "object",
///                     "properties": {
///                       "type": { "type": "string" },
///                       "answer": {},
///                       "confidence": { "type": "number" },
///                       "reasoning": { "type": "string" }
///                     },
///                     "additionalProperties": true
///                   }
///                 },
///                 "usage": {
///                   "type": "object",
///                   "properties": {
///                     "prompt_tokens": { "type": "integer" },
///                     "completion_tokens": { "type": "integer" },
///                     "total_tokens": { "type": "integer" },
///                     "input_tokens": { "type": "integer" },
///                     "output_tokens": { "type": "integer" }
///                   },
///                   "additionalProperties": true
///                 }
///               },
///               "additionalProperties": true
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid System One request payload or unsupported streaming flag" },
///       "401": { "description": "Authentication required" },
///       "402": { "description": "Insufficient balance, credit limit, or Credits units" },
///       "403": { "description": "Model, workspace, or decisions protocol not authorized" },
///       "404": { "description": "Model or pool not found" },
///       "429": { "description": "Rate limit or concurrency limit reached" },
///       "451": { "description": "Upstream region/legal restriction passed through verbatim" },
///       "502": { "description": "Upstream transport error before response" },
///       "503": { "description": "No qualified decisions upstream available" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn systemone(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut body): Json<Value>,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(&headers, "decisions")
        .await?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    if object
        .get("stream")
        .is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
    {
        return Err(ApiError::invalid_request(
            "System One structured judgment does not use chat streaming",
        ));
    }
    let mut public_model = object
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| ApiError::invalid_request("A model name is required"))?
        .to_owned();
    validate_systemone_request_object(object)?;

    let requirements = crate::config::ModelRequirements {
        project_id: Some(principal.scope().project_id),
        decisions: true,
        ..Default::default()
    };

    // Enforce full model / pool authorization BEFORE resolving or dispatching.
    // `Protocol::Decisions` + `requirements.decisions = true` guarantees that pool
    // selection only considers key-authorized candidates explicitly enabled for System One
    // and never routes structured user data to ordinary chat routes.
    let selection = if public_model.starts_with("pool/") {
        crate::web::workspace_pools::select_for_request(
            &state,
            &principal,
            &mut public_model,
            &mut body,
            crate::guardrails::input::Protocol::Decisions,
            &requirements,
            &headers,
        )
        .await?
    } else {
        if !principal.allows_model(&public_model) {
            return Err(ApiError::not_found());
        }
        None
    };

    let outcome = execute_systemone(
        &state,
        &principal,
        headers,
        body,
        &public_model,
        &requirements,
    )
    .await;
    if let Some(selection) = selection {
        crate::web::workspace_pools::finish_selection(&state, selection, outcome).await
    } else {
        outcome
    }
}

async fn execute_systemone(
    state: &AppState,
    principal: &niu_storage::Principal,
    headers: HeaderMap,
    mut body: Value,
    public_model: &str,
    requirements: &crate::config::ModelRequirements,
) -> Result<Response, ApiError> {
    let resolved = crate::vendors::resolve_scoped_model(
        state,
        principal.scope().organization_id,
        public_model,
        crate::guardrails::input::Protocol::Decisions,
        Some(requirements),
    )
    .await?;
    let model = &resolved.model;
    if !model.supports_decisions {
        return Err(ApiError::unsupported_message(
            "This model route is not authorized for System One structured decisions.",
        ));
    }

    let api_key = resolved.api_key;
    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
    let task_id = request_task_id(&headers)?;
    let base = model.endpoint_base().ok_or_else(ApiError::unavailable)?;
    let endpoint = format!("{}/systemone", base.trim_end_matches('/'));
    let client = crate::upstream::configured_client_for_endpoint(state, &endpoint, timeout)
        .await
        .map_err(ApiError::from_endpoint)?;
    state.requests.fetch_add(1, Ordering::Relaxed);

    let snapshot = super::common::inspect_request_input(
        state,
        principal,
        public_model,
        model,
        crate::guardrails::input::Protocol::Decisions,
        &mut body,
    )
    .await?;

    let dispatch = match begin_attempt(
        state,
        principal,
        AttemptRequest {
            headers: &headers,
            route_generation: resolved.route_generation,
            managed_route: resolved.managed_route.as_ref(),
            personal_route: resolved.personal_route.as_ref(),
            public_model,
            model,
            completion_bound: Some(0),
            task_id: task_id.as_deref(),
            snapshot,
            request_body: &body,
            protocol: crate::guardrails::input::Protocol::Decisions,
        },
    )
    .await
    {
        Ok(dispatch) => dispatch,
        Err(error) if error.is_key_rate_limited() => {
            let mut response = axum::response::IntoResponse::into_response(error);
            super::common::apply_key_rate_limit_headers(
                state,
                principal.scope(),
                principal.key_id(),
                response.headers_mut(),
            )
            .await;
            return Ok(response);
        }
        Err(error) => return Err(error),
    };

    if let Some(map) = body.as_object_mut() {
        strip_server_control_fields(map);
        map.insert("model".to_owned(), json!(model.upstream_model));
    }

    let vendor_id = resolved.managed_route.as_ref().map(|r| r.vendor_id);
    let vendor_revision = resolved.managed_route.as_ref().map(|r| r.vendor_revision);
    let managed_model_alias = resolved
        .managed_route
        .as_ref()
        .map(|r| r.model_alias.clone());

    let usage_attempt = state.usage.begin();
    let forwarded_headers = collect_safe_systemone_request_headers(&headers);
    let result = async {
        let mut req_builder = client
            .post(&endpoint)
            .header(header::AUTHORIZATION, format!("Bearer {api_key}"))
            .header(header::ACCEPT, "application/json")
            .timeout(timeout);
        for (hdr_name, hdr_val) in &forwarded_headers {
            req_builder = req_builder.header(hdr_name, hdr_val);
        }
        let mut upstream_resp = req_builder
            .json(&body)
            .send()
            .await
            .map_err(|error| ApiError::upstream_transport(&error))?;

        let status = upstream_resp.status();
        let upstream_headers = upstream_resp.headers().clone();

        // Read bounded raw upstream response body verbatim (never confiscate or rewrite).
        let mut raw_bytes = Vec::new();
        while let Some(chunk) = upstream_resp
            .chunk()
            .await
            .map_err(|error| ApiError::upstream_transport(&error))?
        {
            if raw_bytes.len().saturating_add(chunk.len()) > MAX_SYSTEMONE_PASSTHROUGH_BYTES {
                return Err(ApiError::upstream());
            }
            raw_bytes.extend_from_slice(&chunk);
        }

        let mut response = Response::builder()
            .status(status)
            .body(Body::from(raw_bytes.clone()))
            .map_err(|_| ApiError::upstream())?;
        copy_safe_upstream_headers(&upstream_headers, response.headers_mut());
        if !response.headers().contains_key(header::CONTENT_TYPE) {
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
        }
        if let Ok(model_hdr) = HeaderValue::from_str(public_model) {
            response.headers_mut().insert("x-niu-model", model_hdr);
        }

        if status.is_success() {
            // Best-effort evidence extraction ONLY. Missing usage, unknown keys, or
            // non-JSON 2xx payloads are NEVER rejected; missing usage flows through
            // `finalize_response` -> `usage_confidence = 'unknown'`, `reconciliation_required`.
            let parsed_json = serde_json::from_slice::<Value>(&raw_bytes).ok();
            let provider_model = parsed_json.as_ref().and_then(provider_reported_model);
            let usage = parsed_json
                .as_ref()
                .and_then(extract_systemone_usage_best_effort);
            if let Some((prompt_tokens, completion_tokens)) = usage {
                usage_attempt.report(&json!({
                    "prompt_tokens": prompt_tokens,
                    "completion_tokens": completion_tokens,
                }));
            }

            Ok(ProviderResponse {
                response,
                completed: true,
                usage,
                token_categories: None,
                provider_model,
                finish_reasons: None,
            })
        } else {
            // Non-2xx upstream response (including 451): faithfully return original status,
            // raw upstream body, and safe headers while recording failure classification
            // for hold release / health tracking without re-dispatching.
            state.failures.fetch_add(1, Ordering::Relaxed);
            let failure = classify_systemone_failure(status, &raw_bytes);
            if let Some(secs) = super::common::parse_retry_after_seconds(&upstream_headers) {
                response
                    .extensions_mut()
                    .insert(crate::error::UpstreamRetryAfterSeconds(secs));
            }
            response.extensions_mut().insert(failure);
            Ok(ProviderResponse {
                response,
                completed: false,
                usage: None,
                token_categories: None,
                provider_model: None,
                finish_reasons: None,
            })
        }
    }
    .await;

    let dispatch_scope = dispatch.scope;
    let dispatch_attempt = dispatch.attempt;
    let response = finalize_response(state, dispatch, result).await;
    let failure = response
        .extensions()
        .get::<niu_storage::RequestFailure>()
        .copied();
    let retry_after = response
        .extensions()
        .get::<crate::error::UpstreamRetryAfterSeconds>()
        .copied()
        .map(|secs| secs.0);
    let is_quota_exhausted = response.status() == axum::http::StatusCode::PAYMENT_REQUIRED;
    record_per_model_health_outcome(
        state,
        Some(dispatch_scope),
        Some(dispatch_attempt),
        vendor_id,
        vendor_revision,
        managed_model_alias.as_deref(),
        response.status().is_success(),
        Some(response.status().as_u16()),
        failure,
        retry_after,
        is_quota_exhausted,
    )
    .await;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_effort_usage_never_rejects_missing_or_partial_payloads() {
        assert_eq!(
            extract_systemone_usage_best_effort(&json!({
                "model": "jev-1.14",
                "answers": {"safe": true},
                "usage": {"prompt_tokens": 120, "completion_tokens": 0}
            })),
            Some((120, 0))
        );
        // Explicit total_tokens == prompt_tokens yields explicit 0 completion tokens.
        assert_eq!(
            extract_systemone_usage_best_effort(&json!({
                "usage": {"prompt_tokens": 88, "total_tokens": 88}
            })),
            Some((88, 0))
        );
        // Missing usage returns None -> marked reconciliation_required without confiscating 2xx!
        assert_eq!(
            extract_systemone_usage_best_effort(&json!({"answers": {"safe": true}})),
            None
        );
        assert_eq!(
            extract_systemone_usage_best_effort(&json!({"usage": {"prompt_tokens": 88}})),
            None
        );
    }

    #[test]
    fn safe_headers_filter_strips_hop_by_hop_and_secret_headers() {
        let mut upstream = HeaderMap::new();
        upstream.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        upstream.insert(header::RETRY_AFTER, HeaderValue::from_static("15"));
        upstream.insert("x-request-id", HeaderValue::from_static("req_123"));
        upstream.insert(
            header::SET_COOKIE,
            HeaderValue::from_static("session=secret"),
        );
        upstream.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer leak"),
        );
        upstream.insert(
            header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );

        let mut target = HeaderMap::new();
        copy_safe_upstream_headers(&upstream, &mut target);
        assert_eq!(
            target.get(header::CONTENT_TYPE).unwrap(),
            "application/json"
        );
        assert_eq!(target.get(header::RETRY_AFTER).unwrap(), "15");
        assert_eq!(target.get("x-request-id").unwrap(), "req_123");
        assert!(target.get(header::SET_COOKIE).is_none());
        assert!(target.get(header::AUTHORIZATION).is_none());
        assert!(target.get(header::TRANSFER_ENCODING).is_none());
    }

    #[test]
    fn classifies_451_distinct_from_401_and_403_without_mutating_body() {
        let f451 = classify_systemone_failure(
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            br#"{"error":"region_blocked","jurisdiction":"EU"}"#,
        );
        assert_eq!(
            f451.kind,
            niu_storage::RequestFailureKind::UpstreamRegionUnavailable
        );
        assert_eq!(f451.upstream_http_status, Some(451));

        let f401 = classify_systemone_failure(StatusCode::UNAUTHORIZED, br#"{"error":"bad key"}"#);
        assert_eq!(
            f401.kind,
            niu_storage::RequestFailureKind::UpstreamHttpError
        );
        assert_eq!(f401.upstream_http_status, Some(401));
    }

    #[test]
    fn validates_typed_question_objects_and_forwards_typesafe_native_headers() {
        // Bare string question MUST be rejected before dispatch.
        let bare = json!({
            "model": "jev-1.14.0",
            "state": "hello",
            "questions": {"is_ok": "Is it ok?"}
        });
        assert!(validate_systemone_request_object(bare.as_object().unwrap()).is_err());

        // Official typed noul + choice + score + box + assets + native extension fields pass!
        let valid = json!({
            "model": "jev-1.14.0",
            "state": {"message": "I was charged twice", "photo": "asset_1"},
            "questions": {
                "billing": {
                    "type": "noul",
                    "instructions": "Is this about billing?",
                    "criteria": {"true": "Mentions charge", "false": "General inquiry"}
                },
                "tone": {
                    "type": "choice",
                    "instructions": "What is the tone?",
                    "criteria": {"angry": "Hostile", "calm": "Polite"}
                },
                "urgency": {
                    "type": "score",
                    "instructions": "How urgent?",
                    "criteria": ["Low", "Medium", "High"]
                },
                "box_q": {
                    "type": "box",
                    "instructions": "Locate the logo."
                },
                "future_ext": {
                    "type": "custom_future_primitive",
                    "instructions": {"task": "structured"},
                    "vendor_option": 42
                }
            },
            "assets": {
                "asset_1": {"type": "image", "format": "png", "data_base64": "AAAA"}
            }
        });
        assert!(validate_systemone_request_object(valid.as_object().unwrap()).is_ok());

        // Choice without criteria object is rejected; score without criteria array is rejected.
        let bad_choice = json!({
            "state": "x",
            "questions": {"tone": {"type": "choice", "instructions": "Tone?"}}
        });
        assert!(validate_systemone_request_object(bad_choice.as_object().unwrap()).is_err());

        let mut incoming = HeaderMap::new();
        incoming.insert(
            HeaderName::from_static("typesafe-danger-zone-images"),
            HeaderValue::from_static("true"),
        );
        incoming.insert(
            HeaderName::from_static("typesafe-danger-zone-long-context"),
            HeaderValue::from_static("true"),
        );
        incoming.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer client"),
        );
        incoming.insert(header::COOKIE, HeaderValue::from_static("session=abc"));
        let forwarded = collect_safe_systemone_request_headers(&incoming);
        assert_eq!(forwarded.len(), 2);
        assert!(
            forwarded
                .iter()
                .all(|(k, _)| k.as_str().starts_with("typesafe-"))
        );
    }
}
