//! Subscription SSE transport behind Niu's Responses and Chat text APIs.
use super::common::*;
use crate::{codex, error::ApiError, state::AppState};
use axum::{
    Json,
    body::{Body, Bytes},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Protocol {
    Chat,
    Responses,
}

struct PreDispatchCodexLeaseGuard {
    store: niu_storage::Store,
    diagnostic_writes: tokio_util::task::TaskTracker,
    scope: niu_storage::TenantScope,
    account_id: Uuid,
    owner: Uuid,
    armed: bool,
}

impl Drop for PreDispatchCodexLeaseGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let store = self.store.clone();
        let scope = self.scope;
        let account_id = self.account_id;
        let owner = self.owner;
        self.diagnostic_writes.spawn(async move {
            let _ = store
                .finish_codex_lease(scope, account_id, owner, "ready", 0)
                .await;
        });
    }
}

async fn finish_lease_durable(
    state: &AppState,
    scope: niu_storage::TenantScope,
    account_id: Uuid,
    owner: Uuid,
    health: &'static str,
    cooldown: i32,
) -> Result<(), ApiError> {
    let store = state.store.clone();
    state
        .diagnostic_writes
        .spawn(async move {
            store
                .finish_codex_lease(scope, account_id, owner, health, cooldown)
                .await
        })
        .await
        .map_err(|_| ApiError::storage_unavailable())?
        .map_err(ApiError::from_store)
}

pub(super) async fn infer(
    state: AppState,
    headers: HeaderMap,
    mut body: Value,
    principal: niu_storage::Principal,
    protocol: Protocol,
) -> Result<Response, ApiError> {
    let alias = body
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(ApiError::not_found)?
        .to_owned();
    let slug = alias
        .strip_prefix("codex/")
        .filter(|s| codex::valid_slug(s))
        .ok_or_else(ApiError::not_found)?;
    if !codex::private_models(&state, principal.scope())
        .await?
        .contains_key(&alias)
    {
        return Err(ApiError::not_found());
    }
    let model = codex::model(slug);
    let guard_protocol = match protocol {
        Protocol::Chat => crate::guardrails::input::Protocol::Chat,
        Protocol::Responses => crate::guardrails::input::Protocol::Responses,
    };
    let snapshot = inspect_request_input(
        &state,
        &principal,
        &alias,
        &model,
        guard_protocol,
        &mut body,
    )
    .await?;
    let (request, client_stream) = upstream_body(&body, slug, protocol)?;
    let task_id = request_task_id(&headers)?;
    let timeout = std::time::Duration::from_secs(state.config.server.request_timeout_seconds);
    let endpoint = format!("{}/responses", codex::inference_base(&state));
    let client = crate::upstream::client_for_endpoint(&endpoint, timeout)
        .await
        .map_err(ApiError::from_endpoint)?;
    let scope = principal.scope();
    let owner = Uuid::new_v4();
    let secret = state
        .store
        .claim_codex_connection(scope, slug, owner)
        .await
        .map_err(ApiError::from_store)?;
    let credentials = match codex::decrypt(&state, &secret) {
        Ok(credentials) => credentials,
        Err(error) => {
            finish_lease_durable(
                &state,
                scope,
                secret.account_id,
                owner,
                "authentication_expired",
                0,
            )
            .await?;
            return Err(error);
        }
    };
    let credentials = codex::refresh(&state, scope, &secret, owner, credentials).await?;
    let mut lease_guard = PreDispatchCodexLeaseGuard {
        store: state.store.clone(),
        diagnostic_writes: state.diagnostic_writes.clone(),
        scope,
        account_id: secret.account_id,
        owner,
        armed: true,
    };
    let dispatch = match begin_attempt(
        &state,
        &principal,
        AttemptRequest {
            headers: &headers,
            route_generation: None,
            managed_route: None,
            personal_route: None,
            public_model: &alias,
            model: &model,
            completion_bound: None,
            task_id: task_id.as_deref(),
            snapshot,
            request_body: &body,
            protocol: guard_protocol,
        },
    )
    .await
    {
        Ok(dispatch) => dispatch,
        Err(error) => {
            // Admission failed before any upstream execution was initiated.
            lease_guard.armed = false;
            finish_lease_durable(&state, scope, secret.account_id, owner, "ready", 0).await?;
            return Err(error);
        }
    };
    state
        .requests
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Err(error) = state
        .store
        .bind_codex_attempt(scope, secret.account_id, owner, dispatch.attempt)
        .await
    {
        lease_guard.armed = false;
        finish_lease_durable(&state, scope, secret.account_id, owner, "ready", 0).await?;
        return Ok(finalize_response(&state, dispatch, Err(ApiError::from_store(error))).await);
    }
    lease_guard.armed = false;
    let usage_attempt = state.usage.begin();
    let buffered_stream_policy = dispatch.buffered_stream_output.clone();
    let result = async {
        // No retries or fallback after dispatch: completion may be uncertain.
        let upstream = client
            .post(endpoint)
            .bearer_auth(&credentials.access_token)
            .timeout(timeout)
            .json(&request)
            .send()
            .await
            .map_err(|_| ApiError::upstream())?;
        if upstream.status().is_client_error() {
            let health = if upstream.status() == reqwest::StatusCode::UNAUTHORIZED
                || upstream.status() == reqwest::StatusCode::FORBIDDEN
            {
                "authentication_expired"
            } else if upstream.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                "cooldown"
            } else {
                "ready"
            };
            let cooldown = if health == "cooldown" {
                upstream
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(60)
                    .clamp(1, 86400)
            } else {
                0
            };
            finish_lease_durable(&state, scope, secret.account_id, owner, health, cooldown).await?;
            return Err(ApiError::upstream());
        }
        if !upstream.status().is_success()
            || !upstream
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with("text/event-stream"))
        {
            return Err(ApiError::upstream());
        }

        // Live real-time SSE streaming when requested and no buffered output
        // guardrail policy requires whole-response inspection first.
        if client_stream && buffered_stream_policy.is_none() {
            let mut stream_response = Response::new(codex_sse_body(
                upstream.bytes_stream(),
                CodexStreamContext {
                    state: state.clone(),
                    scope,
                    account_id: secret.account_id,
                    owner,
                    attempt_id: dispatch.attempt,
                    alias: alias.clone(),
                    protocol,
                    usage_attempt,
                },
            ));
            stream_response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/event-stream"),
            );
            stream_response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-transform"),
            );
            if let Ok(val) = HeaderValue::from_str(&alias) {
                stream_response.headers_mut().insert("x-niu-model", val);
            }
            return Ok(ProviderResponse {
                finish_reasons: None,
                response: stream_response,
                completed: false,
                usage: None,
                provider_model: None,
                token_categories: None,
            });
        }

        let terminal = read_terminal(upstream).await?;
        // A well-formed terminal event proves provider execution ended.
        let (health, cooldown) = if terminal.limit {
            ("cooldown", 60)
        } else {
            ("ready", 0)
        };
        finish_lease_durable(&state, scope, secret.account_id, owner, health, cooldown).await?;
        let mut response = terminal.response.ok_or_else(ApiError::upstream)?;
        if !super::responses::valid_responses_response(&response) {
            return Err(ApiError::upstream());
        }
        let provider_model = provider_reported_model(&response);
        let usage = super::responses::responses_usage(&response);
        if let Some((input, output)) = usage {
            usage_attempt.report(&json!({"prompt_tokens":input,"completion_tokens":output}));
        }
        let token_categories = usage.and_then(|totals| {
            niu_storage::RequestTokenCategories::from_responses_usage(&response["usage"], totals)
        });
        response["model"] = json!(alias);
        let (mut value, finish_reasons) = map_terminal_payload(response, &alias, usage, protocol);
        crate::customer_response::sanitize(&mut value);
        if client_stream && let Some(policy) = buffered_stream_policy {
            let responses = matches!(protocol, Protocol::Responses);
            let state_clone = state.clone();
            let attempt_id = dispatch.attempt;
            let provider_model_c = provider_model.clone();
            let finish_reasons_c = finish_reasons.clone();
            let body = Body::from_stream(futures_util::stream::once(async move {
                let _ = state_clone
                    .gateway_writes
                    .complete_unpriced(niu_storage::GatewayCompletion {
                        finish_reasons: finish_reasons_c,
                        scope,
                        attempt_id,
                        usage,
                        provider_model: provider_model_c,
                        token_categories,
                    })
                    .await;
                let _permit = &policy.slot;
                let out = match (policy.inspect)(Ok(value)).await {
                    Ok(filtered) => crate::streaming::output_policy::replay(filtered, responses)
                        .unwrap_or_else(|_| crate::streaming::output_policy::withheld()),
                    Err(()) => crate::streaming::output_policy::withheld(),
                };
                Ok::<Bytes, std::io::Error>(Bytes::from(out))
            }));
            let mut stream_response = Response::new(body);
            stream_response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/event-stream"),
            );
            stream_response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-transform"),
            );
            return Ok(ProviderResponse {
                finish_reasons: None,
                response: stream_response,
                completed: false,
                usage: None,
                provider_model: None,
                token_categories: None,
            });
        }
        Ok(ProviderResponse {
            finish_reasons,
            response: Json(value).into_response(),
            completed: true,
            usage,
            provider_model,
            token_categories,
        })
    }
    .await;
    if result.is_err() {
        state
            .failures
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(finalize_response(&state, dispatch, result).await)
}

fn map_terminal_payload(
    response: Value,
    alias: &str,
    usage: Option<(u64, u64)>,
    protocol: Protocol,
) -> (Value, Option<Vec<niu_storage::RequestChoiceFinish>>) {
    match protocol {
        Protocol::Responses => {
            let finish_reasons =
                niu_storage::RequestChoiceFinish::from_responses_response(&response);
            (response, finish_reasons)
        }
        Protocol::Chat => {
            let output_items = response["output"].as_array();
            let mut text = String::new();
            let mut refusal = String::new();
            let mut reasoning = String::new();
            let mut tool_calls = Vec::new();
            if let Some(items) = output_items {
                for item in items {
                    match item.get("type").and_then(Value::as_str) {
                        Some("function_call") => {
                            let id = item
                                .get("call_id")
                                .or_else(|| item.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or("call_0");
                            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                            let arguments = item
                                .get("arguments")
                                .and_then(Value::as_str)
                                .unwrap_or("{}");
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": { "name": name, "arguments": arguments }
                            }));
                        }
                        Some("reasoning") => {
                            if let Some(summary) = item.get("summary").and_then(Value::as_array) {
                                for part in summary {
                                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                                        reasoning.push_str(t);
                                    }
                                }
                            }
                        }
                        _ => {
                            if let Some(parts) = item.get("content").and_then(Value::as_array) {
                                for part in parts {
                                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                                        text.push_str(t);
                                    }
                                    if let Some(r) = part.get("refusal").and_then(Value::as_str) {
                                        refusal.push_str(r);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let finish_reason = if response["status"] == "incomplete" {
                if response
                    .pointer("/incomplete_details/reason")
                    .and_then(Value::as_str)
                    == Some("content_filter")
                {
                    "content_filter"
                } else {
                    "length"
                }
            } else if !tool_calls.is_empty() {
                "tool_calls"
            } else {
                "stop"
            };
            let content_val = if text.is_empty() && (!refusal.is_empty() || !tool_calls.is_empty())
            {
                Value::Null
            } else {
                json!(text)
            };
            let mut message = json!({"role":"assistant","content":content_val});
            if !refusal.is_empty() {
                message["refusal"] = json!(refusal);
            }
            if !reasoning.is_empty() {
                message["reasoning_content"] = json!(reasoning);
            }
            if !tool_calls.is_empty() {
                message["tool_calls"] = Value::Array(tool_calls);
            }
            let mut chat = json!({
                "id": format!("chatcmpl-{}", Uuid::new_v4()),
                "object": "chat.completion",
                "created": codex::now(),
                "model": alias,
                "choices": [{"index": 0, "message": message, "finish_reason": finish_reason}]
            });
            if let Some((input, output)) = usage {
                let mut chat_usage = json!({
                    "prompt_tokens": input,
                    "completion_tokens": output,
                    "total_tokens": input + output
                });
                if let Some(details) = response.pointer("/usage/input_tokens_details") {
                    chat_usage["prompt_tokens_details"] = details.clone();
                }
                if let Some(details) = response.pointer("/usage/output_tokens_details") {
                    chat_usage["completion_tokens_details"] = details.clone();
                }
                chat["usage"] = chat_usage;
            }
            let finish_reasons = niu_storage::RequestChoiceFinish::from_chat_response(&chat);
            (chat, finish_reasons)
        }
    }
}

struct CodexStreamContext {
    state: AppState,
    scope: niu_storage::TenantScope,
    account_id: Uuid,
    owner: Uuid,
    attempt_id: Uuid,
    alias: String,
    protocol: Protocol,
    usage_attempt: crate::usage::UsageAttempt,
}

struct CodexSseTranslator {
    alias: String,
    protocol: Protocol,
    chat_id: String,
    created: u64,
    sent_role: bool,
    emitted_text: bool,
    tool_indices: BTreeMap<usize, usize>,
    next_tool_index: usize,
    saw_tool_calls: bool,
    line: Vec<u8>,
    data: Vec<u8>,
    total: usize,
    terminal: Option<Terminal>,
}

impl CodexSseTranslator {
    fn new(alias: String, protocol: Protocol) -> Self {
        Self {
            alias,
            protocol,
            chat_id: format!("chatcmpl-{}", Uuid::new_v4()),
            created: codex::now(),
            sent_role: false,
            emitted_text: false,
            tool_indices: BTreeMap::new(),
            next_tool_index: 0,
            saw_tool_calls: false,
            line: Vec::new(),
            data: Vec::new(),
            total: 0,
            terminal: None,
        }
    }

    fn push_chat_chunk(&self, out: &mut Vec<u8>, choices: Value, usage: Option<Value>) {
        let mut chunk = json!({
            "id": self.chat_id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.alias,
            "choices": choices,
        });
        if let Some(u) = usage {
            chunk["usage"] = u;
        }
        out.extend_from_slice(format!("data: {chunk}\n\n").as_bytes());
    }

    fn ensure_chat_role(&mut self, out: &mut Vec<u8>) {
        if !self.sent_role {
            self.sent_role = true;
            self.push_chat_chunk(
                out,
                json!([{"index": 0, "delta": {"role": "assistant"}, "finish_reason": null}]),
                None,
            );
        }
    }

    fn handle_event(&mut self, mut event: Value, out: &mut Vec<u8>) -> Result<(), &'static str> {
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if kind == "error" {
            return Err("upstream returned an SSE error event");
        }
        if kind == "response.failed" {
            if event["response"]["object"] != "response" || event["response"]["status"] != "failed"
            {
                return Err("invalid response.failed event");
            }
            let code = event
                .pointer("/response/error/code")
                .and_then(Value::as_str);
            self.terminal = Some(Terminal {
                response: None,
                limit: matches!(
                    code,
                    Some(
                        "subscription_sharing_usage_limit_exceeded"
                            | "subscription_sharing_usage_unavailable"
                    )
                ),
            });
            return Err("codex response failed");
        }
        if matches!(kind.as_str(), "response.completed" | "response.incomplete") {
            let expected_status = if kind == "response.completed" {
                "completed"
            } else {
                "incomplete"
            };
            let response = event
                .get("response")
                .filter(|r| r["object"] == "response" && r["status"] == expected_status)
                .cloned()
                .ok_or("invalid terminal Responses event")?;
            self.terminal = Some(Terminal {
                response: Some(response.clone()),
                limit: false,
            });
            match self.protocol {
                Protocol::Responses => {
                    if let Some(resp) = event.get_mut("response").and_then(Value::as_object_mut) {
                        resp.insert("model".into(), json!(self.alias));
                    }
                    crate::customer_response::sanitize(&mut event);
                    out.extend_from_slice(format!("event: {kind}\ndata: {event}\n\n").as_bytes());
                }
                Protocol::Chat => {
                    self.ensure_chat_role(out);
                    // Handle single-shot completion payloads that did not stream individual deltas.
                    if let Some(items) = response.get("output").and_then(Value::as_array) {
                        for (oi, item) in items.iter().enumerate() {
                            if item.get("type").and_then(Value::as_str) == Some("function_call")
                                && !self.tool_indices.contains_key(&oi)
                            {
                                let idx = self.next_tool_index;
                                self.next_tool_index += 1;
                                self.tool_indices.insert(oi, idx);
                                self.saw_tool_calls = true;
                                let id = item
                                    .get("call_id")
                                    .or_else(|| item.get("id"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("call_0");
                                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                                let arguments = item
                                    .get("arguments")
                                    .and_then(Value::as_str)
                                    .unwrap_or("{}");
                                self.push_chat_chunk(
                                    out,
                                    json!([{
                                        "index": 0,
                                        "delta": {
                                            "tool_calls": [{
                                                "index": idx,
                                                "id": id,
                                                "type": "function",
                                                "function": {"name": name, "arguments": arguments}
                                            }]
                                        },
                                        "finish_reason": null
                                    }]),
                                    None,
                                );
                            } else if !self.emitted_text
                                && let Some(parts) = item.get("content").and_then(Value::as_array)
                            {
                                for part in parts {
                                    if let Some(t) = part.get("text").and_then(Value::as_str)
                                        && !t.is_empty()
                                    {
                                        self.emitted_text = true;
                                        self.push_chat_chunk(
                                            out,
                                            json!([{"index": 0, "delta": {"content": t}, "finish_reason": null}]),
                                            None,
                                        );
                                    }
                                    if let Some(r) = part.get("refusal").and_then(Value::as_str)
                                        && !r.is_empty()
                                    {
                                        self.push_chat_chunk(
                                            out,
                                            json!([{"index": 0, "delta": {"refusal": r}, "finish_reason": null}]),
                                            None,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    let finish_reason = if expected_status == "incomplete" {
                        if response
                            .pointer("/incomplete_details/reason")
                            .and_then(Value::as_str)
                            == Some("content_filter")
                        {
                            "content_filter"
                        } else {
                            "length"
                        }
                    } else if self.saw_tool_calls {
                        "tool_calls"
                    } else {
                        "stop"
                    };
                    self.push_chat_chunk(
                        out,
                        json!([{"index": 0, "delta": {}, "finish_reason": finish_reason}]),
                        None,
                    );
                    if let Some((input, output)) = super::responses::responses_usage(&response) {
                        let mut chat_usage = json!({
                            "prompt_tokens": input,
                            "completion_tokens": output,
                            "total_tokens": input + output
                        });
                        if let Some(details) = response.pointer("/usage/input_tokens_details") {
                            chat_usage["prompt_tokens_details"] = details.clone();
                        }
                        if let Some(details) = response.pointer("/usage/output_tokens_details") {
                            chat_usage["completion_tokens_details"] = details.clone();
                        }
                        self.push_chat_chunk(out, json!([]), Some(chat_usage));
                    }
                    out.extend_from_slice(b"data: [DONE]\n\n");
                }
            }
            return Ok(());
        }

        // Non-terminal events
        match self.protocol {
            Protocol::Responses => {
                if let Some(resp) = event.get_mut("response").and_then(Value::as_object_mut)
                    && resp.contains_key("model")
                {
                    resp.insert("model".into(), json!(self.alias));
                }
                crate::customer_response::sanitize(&mut event);
                if !kind.is_empty() {
                    out.extend_from_slice(format!("event: {kind}\ndata: {event}\n\n").as_bytes());
                } else {
                    out.extend_from_slice(format!("data: {event}\n\n").as_bytes());
                }
            }
            Protocol::Chat => match kind.as_str() {
                "response.output_text.delta" => {
                    if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                        self.ensure_chat_role(out);
                        self.emitted_text = true;
                        self.push_chat_chunk(
                            out,
                            json!([{"index": 0, "delta": {"content": delta}, "finish_reason": null}]),
                            None,
                        );
                    }
                }
                "response.refusal.delta" => {
                    if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                        self.ensure_chat_role(out);
                        self.push_chat_chunk(
                            out,
                            json!([{"index": 0, "delta": {"refusal": delta}, "finish_reason": null}]),
                            None,
                        );
                    }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                        self.ensure_chat_role(out);
                        self.push_chat_chunk(
                            out,
                            json!([{"index": 0, "delta": {"reasoning_content": delta}, "finish_reason": null}]),
                            None,
                        );
                    }
                }
                "response.output_item.added" => {
                    if let Some(item) = event.get("item")
                        && item.get("type").and_then(Value::as_str) == Some("function_call")
                    {
                        let oi = event
                            .get("output_index")
                            .and_then(Value::as_u64)
                            .unwrap_or(self.next_tool_index as u64)
                            as usize;
                        let idx = *self.tool_indices.entry(oi).or_insert_with(|| {
                            let assigned = self.next_tool_index;
                            self.next_tool_index += 1;
                            assigned
                        });
                        self.saw_tool_calls = true;
                        self.ensure_chat_role(out);
                        let id = item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("call_0");
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                        self.push_chat_chunk(
                            out,
                            json!([{
                                "index": 0,
                                "delta": {
                                    "tool_calls": [{
                                        "index": idx,
                                        "id": id,
                                        "type": "function",
                                        "function": {"name": name, "arguments": ""}
                                    }]
                                },
                                "finish_reason": null
                            }]),
                            None,
                        );
                    }
                }
                "response.function_call_arguments.delta" => {
                    if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                        let oi = event
                            .get("output_index")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as usize;
                        let idx = self.tool_indices.get(&oi).copied().unwrap_or(0);
                        self.saw_tool_calls = true;
                        self.ensure_chat_role(out);
                        self.push_chat_chunk(
                            out,
                            json!([{
                                "index": 0,
                                "delta": {
                                    "tool_calls": [{
                                        "index": idx,
                                        "function": {"arguments": delta}
                                    }]
                                },
                                "finish_reason": null
                            }]),
                            None,
                        );
                    }
                }
                _ => {}
            },
        }
        Ok(())
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        self.total = self
            .total
            .checked_add(bytes.len())
            .filter(|size| *size <= 64 * 1024 * 1024)
            .ok_or("codex stream exceeded limit")?;
        let mut out = Vec::new();
        for &byte in bytes {
            if self.terminal.is_some() {
                break;
            }
            if byte != b'\n' {
                self.line.push(byte);
                if self.line.len() > 16 * 1024 * 1024 {
                    return Err("codex SSE line exceeded limit");
                }
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() {
                if self.data.is_empty() {
                    continue;
                }
                let event: Value =
                    serde_json::from_slice(&self.data).map_err(|_| "invalid upstream SSE JSON")?;
                self.data.clear();
                self.handle_event(event, &mut out)?;
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                let data = data.strip_prefix(b" ").unwrap_or(data);
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                if self.data.len() + data.len() > 16 * 1024 * 1024 {
                    return Err("codex SSE data exceeded limit");
                }
                self.data.extend_from_slice(data);
            }
            self.line.clear();
        }
        Ok(out)
    }
}

fn codex_sse_body<S>(upstream: S, ctx: CodexStreamContext) -> Body
where
    S: futures_util::Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let translator = CodexSseTranslator::new(ctx.alias.clone(), ctx.protocol);
    let state = (Box::pin(upstream), translator, Some(ctx), false);
    Body::from_stream(futures_util::stream::unfold(
        state,
        |(mut upstream, mut translator, mut ctx, stopped)| async move {
            if stopped {
                return None;
            }
            loop {
                match upstream.next().await {
                    Some(Ok(bytes)) => match translator.feed(&bytes) {
                        Ok(out) => {
                            if let Some(terminal) = translator.terminal.take() {
                                if let Some(c) = ctx.take() {
                                    let (health, cooldown) = if terminal.limit {
                                        ("cooldown", 60)
                                    } else {
                                        ("ready", 0)
                                    };
                                    let _ = finish_lease_durable(
                                        &c.state,
                                        c.scope,
                                        c.account_id,
                                        c.owner,
                                        health,
                                        cooldown,
                                    )
                                    .await;
                                    if let Some(resp) = terminal.response {
                                        let provider_model = provider_reported_model(&resp);
                                        let usage = super::responses::responses_usage(&resp);
                                        if let Some((input, output)) = usage {
                                            c.usage_attempt.report(&json!({
                                                "prompt_tokens": input,
                                                "completion_tokens": output
                                            }));
                                        }
                                        let token_categories = usage.and_then(|totals| {
                                            niu_storage::RequestTokenCategories::from_responses_usage(
                                                &resp["usage"],
                                                totals,
                                            )
                                        });
                                        let finish_reasons = niu_storage::RequestChoiceFinish::from_responses_response(&resp);
                                        let _ = c
                                            .state
                                            .gateway_writes
                                            .complete_unpriced(niu_storage::GatewayCompletion {
                                                finish_reasons,
                                                scope: c.scope,
                                                attempt_id: c.attempt_id,
                                                usage,
                                                provider_model,
                                                token_categories,
                                            })
                                            .await;
                                    }
                                }
                                if out.is_empty() {
                                    return None;
                                }
                                return Some((
                                    Ok::<_, std::io::Error>(Bytes::from(out)),
                                    (upstream, translator, ctx, true),
                                ));
                            }
                            if out.is_empty() {
                                continue;
                            }
                            return Some((
                                Ok::<_, std::io::Error>(Bytes::from(out)),
                                (upstream, translator, ctx, false),
                            ));
                        }
                        Err(reason) => {
                            if let Some(c) = ctx.take() {
                                // Only release lease when a well-formed response.failed arrived.
                                if let Some(terminal) = translator.terminal.take() {
                                    let (health, cooldown) = if terminal.limit {
                                        ("cooldown", 60)
                                    } else {
                                        ("ready", 0)
                                    };
                                    let _ = finish_lease_durable(
                                        &c.state,
                                        c.scope,
                                        c.account_id,
                                        c.owner,
                                        health,
                                        cooldown,
                                    )
                                    .await;
                                }
                                c.state
                                    .failures
                                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let _ = c
                                    .state
                                    .store
                                    .save_request_failure(
                                        c.scope,
                                        c.attempt_id,
                                        niu_storage::RequestFailure {
                                            kind: niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                            upstream_http_status: None,
                                            transport_phase: None,
                                        },
                                    )
                                    .await;
                            }
                            return Some((
                                Err(std::io::Error::other(reason)),
                                (upstream, translator, ctx, true),
                            ));
                        }
                    },
                    Some(Err(error)) => {
                        if let Some(c) = ctx.take() {
                            // Mid-stream interruption: keep lease busy to preserve uncertainty.
                            c.state
                                .failures
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let kind = if error.is_timeout() {
                                niu_storage::RequestFailureKind::UpstreamTimeout
                            } else {
                                niu_storage::RequestFailureKind::UpstreamTransportError
                            };
                            let _ = c
                                .state
                                .store
                                .save_request_failure(
                                    c.scope,
                                    c.attempt_id,
                                    niu_storage::RequestFailure {
                                        kind,
                                        upstream_http_status: None,
                                        transport_phase: None,
                                    },
                                )
                                .await;
                        }
                        return Some((
                            Err(std::io::Error::other("upstream stream interrupted")),
                            (upstream, translator, ctx, true),
                        ));
                    }
                    None => {
                        // Upstream closed without a terminal event: preserve uncertainty (keep lease busy).
                        if let Some(c) = ctx.take() {
                            c.state
                                .failures
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let _ = c
                                .state
                                .store
                                .save_request_failure(
                                    c.scope,
                                    c.attempt_id,
                                    niu_storage::RequestFailure {
                                        kind: niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                        upstream_http_status: None,
                                        transport_phase: None,
                                    },
                                )
                                .await;
                        }
                        return Some((
                            Err(std::io::Error::other(
                                "upstream stream ended without a terminal event",
                            )),
                            (upstream, translator, ctx, true),
                        ));
                    }
                }
            }
        },
    ))
}

fn translate_chat_content_parts(parts: &[Value], role: &str) -> Result<Value, ApiError> {
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let obj = part
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("Message content part must be an object"))?;
        match obj.get("type").and_then(Value::as_str) {
            Some("text" | "input_text" | "output_text") => {
                let text = obj
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ApiError::invalid_request("Text part requires string text"))?;
                let part_type = if role == "assistant" {
                    "output_text"
                } else {
                    "input_text"
                };
                out.push(json!({"type": part_type, "text": text}));
            }
            Some("image_url") => {
                let image_url = match obj.get("image_url") {
                    Some(Value::String(u)) => u.clone(),
                    Some(Value::Object(map)) => map
                        .get("url")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            ApiError::invalid_request("image_url object requires url string")
                        })?
                        .to_owned(),
                    _ => {
                        return Err(ApiError::invalid_request(
                            "image_url must be a string or object with url",
                        ));
                    }
                };
                let mut img = json!({"type": "input_image", "image_url": image_url});
                if let Some(detail) = part.pointer("/image_url/detail").and_then(Value::as_str) {
                    img["detail"] = json!(detail);
                }
                out.push(img);
            }
            Some("input_image" | "input_file") => out.push(part.clone()),
            _ => out.push(part.clone()),
        }
    }
    Ok(Value::Array(out))
}

fn translate_chat_tools(tools: &[Value]) -> Result<Value, ApiError> {
    let mut out = Vec::with_capacity(tools.len());
    for tool in tools {
        let obj = tool
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("Tool definition must be an object"))?;
        let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if kind != "function" {
            return Err(ApiError::invalid_request(
                "Codex connections only support client function tools; hosted server tools are not supported",
            ));
        }
        if let Some(func) = obj.get("function").and_then(Value::as_object) {
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| ApiError::invalid_request("Function tool requires name"))?;
            let mut flat = json!({"type": "function", "name": name});
            for field in ["description", "parameters", "strict"] {
                if let Some(v) = func.get(field).filter(|v| !v.is_null()) {
                    flat[field] = v.clone();
                }
            }
            out.push(flat);
        } else if obj
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| !n.is_empty())
        {
            out.push(tool.clone());
        } else {
            return Err(ApiError::invalid_request(
                "Function tool requires function.name or name",
            ));
        }
    }
    Ok(Value::Array(out))
}

fn translate_chat_response_format(fmt: &Value) -> Result<Value, ApiError> {
    let obj = fmt
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("response_format must be an object"))?;
    match obj.get("type").and_then(Value::as_str) {
        Some("text") => Ok(json!({"format": {"type": "text"}})),
        Some("json_object") => Ok(json!({"format": {"type": "json_object"}})),
        Some("json_schema") => {
            let schema_obj = obj
                .get("json_schema")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    ApiError::invalid_request(
                        "json_schema response_format requires json_schema object",
                    )
                })?;
            let mut mapped = serde_json::Map::new();
            mapped.insert("type".into(), json!("json_schema"));
            for (k, v) in schema_obj {
                mapped.insert(k.clone(), v.clone());
            }
            Ok(json!({"format": Value::Object(mapped)}))
        }
        _ => Err(ApiError::invalid_request(
            "Unsupported response_format type",
        )),
    }
}

fn upstream_body(body: &Value, slug: &str, protocol: Protocol) -> Result<(Value, bool), ApiError> {
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    for (forbidden, msg) in [
        ("api_base", "Codex field 'api_base' is not supported"),
        ("api_key", "Codex field 'api_key' is not supported"),
        (
            "upstream_url",
            "Codex field 'upstream_url' is not supported",
        ),
        ("endpoint", "Codex field 'endpoint' is not supported"),
        (
            "provider_url",
            "Codex field 'provider_url' is not supported",
        ),
        (
            "previous_response_id",
            "Codex field 'previous_response_id' is not supported",
        ),
        (
            "conversation",
            "Codex field 'conversation' is not supported",
        ),
        ("background", "Codex field 'background' is not supported"),
        ("prompt", "Codex field 'prompt' is not supported"),
    ] {
        if object.get(forbidden).is_some_and(|v| !v.is_null()) {
            return Err(ApiError::invalid_request(msg));
        }
    }
    let client_stream = match object.get("stream") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(ApiError::invalid_request("stream must be a boolean")),
    };
    if object
        .get("store")
        .is_some_and(|v| !v.is_null() && v != false)
    {
        return Err(ApiError::invalid_request(
            "Codex subscription requests require store: false.",
        ));
    }

    let mut request = json!({"model": slug, "store": false, "stream": true});
    match protocol {
        Protocol::Responses => {
            match object.get("input") {
                Some(Value::String(s)) if !s.is_empty() => {
                    request["input"] = json!([{ "role": "user", "content": s }]);
                }
                Some(Value::Array(items)) if !items.is_empty() && items.len() <= 8192 => {
                    let mut mapped_items = Vec::with_capacity(items.len());
                    for item in items {
                        if !item.is_object() {
                            return Err(ApiError::invalid_request(
                                "Responses input items must be objects",
                            ));
                        }
                        let mut cloned = item.clone();
                        if cloned.get("role").and_then(Value::as_str) == Some("system") {
                            cloned["role"] = json!("developer");
                        }
                        mapped_items.push(cloned);
                    }
                    request["input"] = Value::Array(mapped_items);
                }
                _ => {
                    return Err(ApiError::invalid_request(
                        "input must be a non-empty string or array of input items",
                    ));
                }
            }
            if let Some(instructions) = object.get("instructions").filter(|v| !v.is_null()) {
                if !instructions.is_string() {
                    return Err(ApiError::invalid_request("instructions must be a string"));
                }
                request["instructions"] = instructions.clone();
            }
            if let Some(tools_val) = object.get("tools").filter(|v| !v.is_null()) {
                let tools = tools_val
                    .as_array()
                    .ok_or_else(|| ApiError::invalid_request("tools must be an array"))?;
                if !tools.is_empty() {
                    request["tools"] = translate_chat_tools(tools)?;
                }
            }
            if let Some(tc) = object.get("tool_choice").filter(|v| !v.is_null()) {
                request["tool_choice"] = tc.clone();
            }
            if let Some(ptc) = object.get("parallel_tool_calls").filter(|v| !v.is_null()) {
                if !ptc.is_boolean() {
                    return Err(ApiError::invalid_request(
                        "parallel_tool_calls must be a boolean",
                    ));
                }
                request["parallel_tool_calls"] = ptc.clone();
            }
            if let Some(reasoning) = object.get("reasoning").filter(|v| !v.is_null()) {
                if !reasoning.is_object() {
                    return Err(ApiError::invalid_request("reasoning must be an object"));
                }
                request["reasoning"] = reasoning.clone();
            } else if let Some(effort) = object
                .get("reasoning_effort")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                request["reasoning"] = json!({"effort": effort});
            }
            if let Some(max_out) = object
                .get("max_output_tokens")
                .or_else(|| object.get("max_tokens"))
                .filter(|v| !v.is_null())
            {
                let limit = max_out
                    .as_u64()
                    .filter(|n| (1..=1_000_000).contains(n))
                    .ok_or_else(|| {
                        ApiError::invalid_request("max_output_tokens must be between 1 and 1000000")
                    })?;
                request["max_output_tokens"] = json!(limit);
            }
            if let Some(text) = object.get("text").filter(|v| !v.is_null()) {
                if !text.is_object() {
                    return Err(ApiError::invalid_request("text must be an object"));
                }
                request["text"] = text.clone();
            } else if let Some(fmt) = object.get("response_format").filter(|v| !v.is_null()) {
                request["text"] = translate_chat_response_format(fmt)?;
            }
            for field in [
                "include",
                "truncation",
                "metadata",
                "user",
                "prompt_cache_key",
                "prompt_cache_retention",
                "service_tier",
                "safety_identifier",
                "max_tool_calls",
                "top_logprobs",
            ] {
                if let Some(val) = object.get(field).filter(|v| !v.is_null()) {
                    request[field] = val.clone();
                }
            }
        }
        Protocol::Chat => {
            let messages = object
                .get("messages")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty() && a.len() <= 8192)
                .ok_or_else(|| {
                    ApiError::invalid_request("messages must contain at least one message")
                })?;
            let mut input = Vec::new();
            for message in messages {
                let mobj = message
                    .as_object()
                    .ok_or_else(|| ApiError::invalid_request("Each message must be an object"))?;
                let role = mobj
                    .get("role")
                    .and_then(Value::as_str)
                    .filter(|r| {
                        matches!(*r, "system" | "developer" | "user" | "assistant" | "tool")
                    })
                    .ok_or_else(|| {
                        ApiError::invalid_request("Codex messages require a supported role")
                    })?;
                if role == "tool" {
                    let call_id = mobj
                        .get("tool_call_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            ApiError::invalid_request("tool message requires tool_call_id")
                        })?;
                    let output = match mobj.get("content") {
                        Some(Value::String(s)) => json!(s),
                        Some(Value::Array(parts)) => translate_chat_content_parts(parts, "user")?,
                        Some(Value::Null) | None => json!(""),
                        _ => {
                            return Err(ApiError::invalid_request(
                                "tool message content must be string or array",
                            ));
                        }
                    };
                    input.push(json!({
                        "type": "function_call_output",
                        "call_id": call_id,
                        "output": output
                    }));
                    continue;
                }
                let mapped_role = if role == "system" { "developer" } else { role };
                match mobj.get("content") {
                    Some(Value::String(s)) if !s.is_empty() || mobj.get("tool_calls").is_none() => {
                        input.push(json!({"role": mapped_role, "content": s}));
                    }
                    Some(Value::Array(parts)) if !parts.is_empty() => {
                        let translated = translate_chat_content_parts(parts, mapped_role)?;
                        input.push(json!({"role": mapped_role, "content": translated}));
                    }
                    Some(Value::Null) | None if role == "assistant" => {}
                    Some(Value::String(_)) => {}
                    _ => {
                        return Err(ApiError::invalid_request(
                            "Codex message content must be a string or array of parts",
                        ));
                    }
                }
                if let Some(calls) = mobj.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let call_id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| ApiError::invalid_request("tool_call requires id"))?;
                        let name = call
                            .pointer("/function/name")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                ApiError::invalid_request("tool_call requires function.name")
                            })?;
                        let arguments = call
                            .pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        input.push(json!({
                            "type": "function_call",
                            "call_id": call_id,
                            "name": name,
                            "arguments": arguments
                        }));
                    }
                }
            }
            request["input"] = Value::Array(input);
            if let Some(tools_val) = object.get("tools").filter(|v| !v.is_null()) {
                let tools = tools_val
                    .as_array()
                    .ok_or_else(|| ApiError::invalid_request("tools must be an array"))?;
                if !tools.is_empty() {
                    request["tools"] = translate_chat_tools(tools)?;
                }
            }
            if let Some(tc) = object.get("tool_choice").filter(|v| !v.is_null()) {
                if tc.is_string() {
                    request["tool_choice"] = tc.clone();
                } else if let Some(name) = tc.pointer("/function/name").and_then(Value::as_str) {
                    request["tool_choice"] = json!({"type": "function", "name": name});
                } else if tc.is_object() {
                    request["tool_choice"] = tc.clone();
                } else {
                    return Err(ApiError::invalid_request("Invalid tool_choice"));
                }
            }
            if let Some(ptc) = object.get("parallel_tool_calls").filter(|v| !v.is_null()) {
                if !ptc.is_boolean() {
                    return Err(ApiError::invalid_request(
                        "parallel_tool_calls must be a boolean",
                    ));
                }
                request["parallel_tool_calls"] = ptc.clone();
            }
            if let Some(reasoning) = object.get("reasoning").filter(|v| !v.is_null()) {
                if !reasoning.is_object() {
                    return Err(ApiError::invalid_request("reasoning must be an object"));
                }
                request["reasoning"] = reasoning.clone();
            } else if let Some(effort) = object
                .get("reasoning_effort")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                request["reasoning"] = json!({"effort": effort});
            }
            if let Some(max_out) = object
                .get("max_completion_tokens")
                .or_else(|| object.get("max_tokens"))
                .filter(|v| !v.is_null())
            {
                let limit = max_out
                    .as_u64()
                    .filter(|n| (1..=1_000_000).contains(n))
                    .ok_or_else(|| {
                        ApiError::invalid_request("max_tokens must be between 1 and 1000000")
                    })?;
                request["max_output_tokens"] = json!(limit);
            }
            if let Some(fmt) = object.get("response_format").filter(|v| !v.is_null()) {
                request["text"] = translate_chat_response_format(fmt)?;
            } else if let Some(text) = object.get("text").filter(|v| !v.is_null()) {
                request["text"] = text.clone();
            }
            for field in ["user", "metadata", "service_tier"] {
                if let Some(val) = object.get(field).filter(|v| !v.is_null()) {
                    request[field] = val.clone();
                }
            }
        }
    }
    for (field, maximum, msg) in [
        ("temperature", 2.0, "Invalid temperature"),
        ("top_p", 1.0, "Invalid top_p"),
    ] {
        if let Some(val) = object.get(field).filter(|v| !v.is_null()) {
            let n = val
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=maximum).contains(n))
                .ok_or_else(|| ApiError::invalid_request(msg))?;
            request[field] = json!(n);
        }
    }
    Ok((request, client_stream))
}

struct Terminal {
    response: Option<Value>,
    limit: bool,
}
#[derive(Default)]
struct Events {
    line: Vec<u8>,
    data: Vec<u8>,
    total: usize,
}
impl Events {
    fn feed(&mut self, bytes: &[u8]) -> Result<Option<Terminal>, ApiError> {
        self.total = self
            .total
            .checked_add(bytes.len())
            .filter(|size| *size <= 32 * 1024 * 1024)
            .ok_or_else(ApiError::upstream)?;
        for &byte in bytes {
            if byte != b'\n' {
                self.line.push(byte);
                if self.line.len() > 16 * 1024 * 1024 {
                    return Err(ApiError::upstream());
                }
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() {
                if self.data.is_empty() {
                    continue;
                }
                let event: Value =
                    serde_json::from_slice(&self.data).map_err(|_| ApiError::upstream())?;
                self.data.clear();
                match event.get("type").and_then(Value::as_str) {
                    Some("response.completed" | "response.incomplete") => {
                        let expected_status = if event["type"] == "response.completed" {
                            "completed"
                        } else {
                            "incomplete"
                        };
                        let response = event
                            .get("response")
                            .filter(|r| r["object"] == "response" && r["status"] == expected_status)
                            .cloned()
                            .ok_or_else(ApiError::upstream)?;
                        return Ok(Some(Terminal {
                            response: Some(response),
                            limit: false,
                        }));
                    }
                    Some("response.failed") => {
                        if event["response"]["object"] != "response"
                            || event["response"]["status"] != "failed"
                        {
                            return Err(ApiError::upstream());
                        }
                        let code = event
                            .pointer("/response/error/code")
                            .and_then(Value::as_str);
                        return Ok(Some(Terminal {
                            response: None,
                            limit: matches!(
                                code,
                                Some(
                                    "subscription_sharing_usage_limit_exceeded"
                                        | "subscription_sharing_usage_unavailable"
                                )
                            ),
                        }));
                    }
                    Some("error") => return Err(ApiError::upstream()),
                    _ => {}
                }
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                let data = data.strip_prefix(b" ").unwrap_or(data);
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                if self.data.len() + data.len() > 16 * 1024 * 1024 {
                    return Err(ApiError::upstream());
                }
                self.data.extend_from_slice(data);
            }
            self.line.clear();
        }
        Ok(None)
    }
}
async fn read_terminal(mut upstream: reqwest::Response) -> Result<Terminal, ApiError> {
    let mut events = Events::default();
    while let Some(chunk) = upstream.chunk().await.map_err(|_| ApiError::upstream())? {
        if let Some(terminal) = events.feed(&chunk)? {
            return Ok(terminal);
        }
    }
    Err(ApiError::upstream())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_parser_handles_fragmented_unicode_and_crlf() {
        let response = json!({"type":"response.completed","response":{"object":"response","status":"completed","output":[{"text":"你好"}]}});
        let bytes = format!("event: response.completed\r\ndata: {response}\r\n\r\n").into_bytes();
        for split in 0..bytes.len() {
            let mut events = Events::default();
            assert!(events.feed(&bytes[..split]).unwrap().is_none());
            assert!(
                events
                    .feed(&bytes[split..])
                    .unwrap()
                    .unwrap()
                    .response
                    .is_some()
            );
        }
        assert!(Events::default().feed(b"data: {broken}\n\n").is_err());
        assert!(
            Events::default()
                .feed(b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn maps_streaming_tools_multiturn_and_sampling_options() {
        let chat_body = json!({
            "model": "codex/test",
            "stream": true,
            "temperature": 0.4,
            "top_p": 0.9,
            "max_tokens": 512,
            "reasoning_effort": "high",
            "response_format": {"type": "json_object"},
            "tools": [{"type": "function", "function": {"name": "read_file", "description": "Read", "parameters": {"type": "object"}}}],
            "tool_choice": {"type": "function", "function": {"name": "read_file"}},
            "messages": [
                {"role": "system", "content": "Be brief"},
                {"role": "user", "content": "Check Cargo.toml"},
                {"role": "assistant", "content": null, "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"Cargo.toml\"}"}}]},
                {"role": "tool", "tool_call_id": "call_1", "content": "[package]\nname=\"niu\""}
            ]
        });
        let (upstream, client_stream) = upstream_body(&chat_body, "test", Protocol::Chat).unwrap();
        assert!(client_stream);
        assert_eq!(upstream["stream"], true);
        assert_eq!(upstream["store"], false);
        assert_eq!(upstream["input"][0]["role"], "developer");
        assert_eq!(upstream["input"][2]["type"], "function_call");
        assert_eq!(upstream["input"][2]["call_id"], "call_1");
        assert_eq!(upstream["input"][3]["type"], "function_call_output");
        assert_eq!(upstream["tools"][0]["name"], "read_file");
        assert_eq!(upstream["tool_choice"]["name"], "read_file");
        assert_eq!(upstream["reasoning"]["effort"], "high");
        assert_eq!(upstream["max_output_tokens"], 512);
        assert_eq!(upstream["temperature"], 0.4);
        assert_eq!(upstream["text"]["format"]["type"], "json_object");

        // Multi-turn Responses array + stream: true + tools
        let resp_body = json!({
            "model": "codex/test",
            "stream": true,
            "instructions": "You are Codex",
            "reasoning": {"effort": "xhigh", "summary": "concise"},
            "max_output_tokens": 2048,
            "tools": [{"type": "function", "name": "shell", "parameters": {"type": "object"}}],
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "ls"}]},
                {"type": "function_call", "call_id": "c1", "name": "shell", "arguments": "{\"cmd\":\"ls\"}"},
                {"type": "function_call_output", "call_id": "c1", "output": "README.md"}
            ]
        });
        let (resp_up, resp_stream) =
            upstream_body(&resp_body, "test", Protocol::Responses).unwrap();
        assert!(resp_stream);
        assert_eq!(resp_up["input"].as_array().unwrap().len(), 3);
        assert_eq!(resp_up["reasoning"]["effort"], "xhigh");
        assert_eq!(resp_up["tools"][0]["name"], "shell");

        // Rejects server-control & stateful keys
        for field in ["api_base", "previous_response_id", "conversation"] {
            let mut bad = chat_body.clone();
            bad[field] = json!("bad");
            assert!(upstream_body(&bad, "test", Protocol::Chat).is_err());
        }
        let mut store_true = chat_body.clone();
        store_true["store"] = json!(true);
        assert!(upstream_body(&store_true, "test", Protocol::Chat).is_err());
    }

    #[test]
    fn chat_sse_translator_streams_text_reasoning_and_tool_calls() {
        let mut translator = CodexSseTranslator::new("codex/test".into(), Protocol::Chat);
        let wire = concat!(
            "event: response.reasoning_summary_text.delta\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"plan\"}\n\n",
            "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"read_file\"}}\n\n",
            "event: response.function_call_arguments.delta\ndata: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":1,\"delta\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}\n\n",
            "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"r1\",\"object\":\"response\",\"status\":\"completed\",\"model\":\"test\",\"output\":[{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}],\"usage\":{\"input_tokens\":5,\"output_tokens\":3,\"total_tokens\":8}}}\n\n"
        );
        let out = translator.feed(wire.as_bytes()).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\"reasoning_content\":\"plan\""));
        assert!(text.contains("\"name\":\"read_file\""));
        assert!(text.contains("\"finish_reason\":\"tool_calls\""));
        assert!(text.contains("data: [DONE]"));
        assert!(translator.terminal.is_some());
    }

    #[test]
    fn terminal_parser_preserves_incomplete_response_payload() {
        let event = json!({
            "type": "response.incomplete",
            "response": {
                "object": "response",
                "status": "incomplete",
                "incomplete_details": {"reason": "max_output_tokens"},
                "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "partial"}]}]
            }
        });
        let bytes = format!("event: response.incomplete\ndata: {event}\n\n").into_bytes();
        let terminal = Events::default()
            .feed(&bytes)
            .expect("valid event")
            .expect("terminal");
        assert!(!terminal.limit);
        let response = terminal.response.expect("incomplete response preserved");
        assert_eq!(response["status"], "incomplete");
    }
}
