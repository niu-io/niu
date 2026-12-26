//! Native Anthropic Messages SSE pass-through state machine with accurate
//! usage tracking, commercial metadata sanitization, and optional buffered
//! output guardrail enforcement.
use super::{
    PendingStreamAttempt, StreamAttempt, StreamCompletion, observe_completion_id_slot,
    output_policy, persist_stream_failure, sanitize_upstream_completion_id,
};
use axum::body::{Body, Bytes};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const USAGE_FIELDS: [&str; 4] = [
    "input_tokens",
    "output_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
];

const MAX_EVENT_BYTES: usize = crate::customer_response::MAX_STRUCTURED_RESPONSE_BYTES;
const MAX_BUFFERED_STREAM_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn map_messages_finish_reason(stop: &str) -> niu_storage::RequestFinishReason {
    match stop {
        "tool_use" => niu_storage::RequestFinishReason::ToolCalls,
        "max_tokens" | "model_context_window_exceeded" => niu_storage::RequestFinishReason::Length,
        "refusal" => niu_storage::RequestFinishReason::ContentFilter,
        _ => niu_storage::RequestFinishReason::Stop,
    }
}

struct Messages {
    public_model: String,
    provider_model: Option<String>,
    line: Vec<u8>,
    data: Vec<u8>,
    event: Option<String>,
    event_bytes: usize,
    skip_lf: bool,
    first_line: bool,
    started: bool,
    stop: Option<String>,
    counts: [Option<u64>; 4],
    invalid_usage: bool,
    done: bool,
    has_output: bool,
    // Reconstructed message state used only when buffered output policy is active.
    collect_message: bool,
    buffered_wire_bytes: usize,
    message_id: Option<String>,
    conflicting_message_id: bool,
    stop_sequence: Value,
    blocks: BTreeMap<u64, Value>,
    partial_tool_json: BTreeMap<u64, String>,
}

impl Messages {
    fn new(public_model: String, collect_message: bool) -> Self {
        Self {
            public_model,
            provider_model: None,
            line: vec![],
            data: vec![],
            event: None,
            event_bytes: 0,
            skip_lf: false,
            first_line: true,
            started: false,
            stop: None,
            counts: [None; 4],
            invalid_usage: false,
            done: false,
            has_output: false,
            collect_message,
            buffered_wire_bytes: 0,
            message_id: None,
            conflicting_message_id: false,
            stop_sequence: Value::Null,
            blocks: BTreeMap::new(),
            partial_tool_json: BTreeMap::new(),
        }
    }

    fn observe_usage(&mut self, value: &Value) {
        if !value.is_object() {
            return;
        }
        for (index, field) in USAGE_FIELDS.iter().enumerate() {
            if let Some(raw) = value.get(field) {
                let next = raw.as_u64().filter(|n| *n <= 9_007_199_254_740_991);
                if (!raw.is_null() && next.is_none())
                    || self.counts[index]
                        .zip(next)
                        .is_some_and(|(old, new)| new < old)
                {
                    self.invalid_usage = true;
                }
                if let Some(next) = next {
                    self.counts[index] = Some(next);
                }
            }
        }
    }

    fn sanitize_event_value(&self, value: &mut Value) {
        crate::customer_response::sanitize(value);
        if let Some(message) = value.get_mut("message") {
            crate::customer_response::sanitize(message);
        }
    }

    fn observe(&mut self, mut value: Value) -> Result<Value, &'static str> {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or("Messages event has no type")?
            .to_owned();
        if self.event.as_deref().is_some_and(|event| event != kind) {
            return Err("Messages event type mismatch");
        }
        if kind == "error" {
            return Err("Upstream Messages returned an error event");
        }
        self.sanitize_event_value(&mut value);
        match kind.as_str() {
            "ping" => Ok(value),
            "message_start" if !self.started => {
                let message = value
                    .get_mut("message")
                    .and_then(Value::as_object_mut)
                    .ok_or("Invalid Messages start")?;
                let id = sanitize_upstream_completion_id(message.get("id").and_then(Value::as_str))
                    .ok_or("Invalid Messages identity")?;
                if let Some(model) = message
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
                {
                    self.provider_model = Some(model.to_owned());
                }
                if message.get("type").and_then(Value::as_str) != Some("message")
                    || message.get("role").and_then(Value::as_str) != Some("assistant")
                {
                    return Err("Invalid Messages start");
                }
                if let Some(usage) = message.get("usage") {
                    self.observe_usage(usage);
                }
                message.insert("model".into(), json!(self.public_model));
                self.started = true;
                observe_completion_id_slot(
                    &mut self.message_id,
                    &mut self.conflicting_message_id,
                    Some(&id),
                );
                Ok(value)
            }
            "content_block_start" if self.started => {
                let block = value
                    .get("content_block")
                    .ok_or("Missing Messages content_block")?;
                let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
                match block_type {
                    "text" => {
                        self.has_output |= block
                            .get("text")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty())
                            || block
                                .get("citations")
                                .and_then(Value::as_array)
                                .is_some_and(|c| !c.is_empty());
                    }
                    "thinking" => {
                        self.has_output |= block
                            .get("thinking")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty());
                    }
                    _ => {
                        self.has_output = true;
                    }
                }
                if self.collect_message
                    && let Some(index) = value.get("index").and_then(Value::as_u64)
                {
                    self.blocks.insert(index, block.clone());
                }
                Ok(value)
            }
            "content_block_delta" if self.started => {
                let delta = value.get("delta").ok_or("Missing Messages delta")?;
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                match delta_type {
                    "text_delta" => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            self.has_output |= !text.is_empty();
                            if self.collect_message
                                && let Some(index) = value.get("index").and_then(Value::as_u64)
                                && let Some(block) = self.blocks.get_mut(&index)
                                && let Some(existing) = block.get("text").and_then(Value::as_str)
                            {
                                let mut updated = existing.to_owned();
                                updated.push_str(text);
                                block["text"] = Value::String(updated);
                            }
                        }
                    }
                    "thinking_delta" => {
                        if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                            self.has_output |= !thinking.is_empty();
                            if self.collect_message
                                && let Some(index) = value.get("index").and_then(Value::as_u64)
                                && let Some(block) = self.blocks.get_mut(&index)
                                && let Some(existing) =
                                    block.get("thinking").and_then(Value::as_str)
                            {
                                let mut updated = existing.to_owned();
                                updated.push_str(thinking);
                                block["thinking"] = Value::String(updated);
                            }
                        }
                    }
                    "signature_delta" => {
                        if self.collect_message
                            && let Some(sig) = delta.get("signature").and_then(Value::as_str)
                            && let Some(index) = value.get("index").and_then(Value::as_u64)
                            && let Some(block) = self.blocks.get_mut(&index)
                        {
                            let mut updated = block
                                .get("signature")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned();
                            updated.push_str(sig);
                            block["signature"] = Value::String(updated);
                        }
                    }
                    "input_json_delta" => {
                        self.has_output = true;
                        if self.collect_message
                            && let Some(part) = delta.get("partial_json").and_then(Value::as_str)
                            && let Some(index) = value.get("index").and_then(Value::as_u64)
                        {
                            self.partial_tool_json
                                .entry(index)
                                .or_default()
                                .push_str(part);
                        }
                    }
                    "citations_delta" => {
                        self.has_output = true;
                        if self.collect_message
                            && let Some(citation) = delta.get("citation")
                            && let Some(index) = value.get("index").and_then(Value::as_u64)
                            && let Some(block) = self.blocks.get_mut(&index)
                        {
                            let list = block
                                .as_object_mut()
                                .map(|obj| {
                                    obj.entry("citations")
                                        .or_insert_with(|| Value::Array(vec![]))
                                })
                                .and_then(Value::as_array_mut);
                            if let Some(list) = list {
                                list.push(citation.clone());
                            }
                        }
                    }
                    // Pass through any newer Anthropic delta types faithfully.
                    _ => {
                        self.has_output = true;
                    }
                }
                Ok(value)
            }
            "content_block_stop" if self.started => {
                if self.collect_message
                    && let Some(index) = value.get("index").and_then(Value::as_u64)
                    && let Some(raw_json) = self.partial_tool_json.remove(&index)
                    && let Some(block) = self.blocks.get_mut(&index)
                    && let Ok(parsed) = serde_json::from_str::<Value>(&raw_json)
                {
                    block["input"] = parsed;
                }
                Ok(value)
            }
            "message_delta" if self.started => {
                if let Some(stop) = value
                    .pointer("/delta/stop_reason")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
                {
                    self.stop = Some(stop.to_owned());
                }
                if let Some(seq) = value.pointer("/delta/stop_sequence")
                    && !seq.is_null()
                {
                    self.stop_sequence = seq.clone();
                }
                if let Some(usage) = value.get("usage") {
                    self.observe_usage(usage);
                }
                Ok(value)
            }
            "message_stop" if self.started => {
                self.done = true;
                Ok(value)
            }
            // Pass through any newer non-error SSE event types faithfully, while
            // guarding against any conflicting upstream message identity.
            _ if self.started => {
                if let Some(id) = value.pointer("/message/id").and_then(Value::as_str) {
                    observe_completion_id_slot(
                        &mut self.message_id,
                        &mut self.conflicting_message_id,
                        Some(id),
                    );
                }
                Ok(value)
            }
            _ => Err("Unsupported or out-of-order Messages event"),
        }
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        if self.collect_message {
            self.buffered_wire_bytes = self
                .buffered_wire_bytes
                .checked_add(bytes.len())
                .filter(|n| *n <= MAX_BUFFERED_STREAM_BYTES)
                .ok_or("Messages stream buffer limit exceeded")?;
        }
        let mut output = Vec::new();
        for &byte in bytes {
            // Native message_stop is terminal. OpenRouter's extra [DONE] is not
            // forwarded and cannot supply additional billing evidence.
            if self.done {
                break;
            }
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            self.event_bytes += 1;
            if self.event_bytes > MAX_EVENT_BYTES {
                return Err("Messages event exceeds inspection limit");
            }
            if byte != b'\r' && byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            self.skip_lf = byte == b'\r';
            let raw = std::mem::take(&mut self.line);
            let raw = if self.first_line {
                raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw)
            } else {
                &raw
            };
            self.first_line = false;
            let line = std::str::from_utf8(raw).map_err(|_| "Invalid Messages UTF-8")?;
            if line.is_empty() {
                self.event_bytes = 0;
                if !self.data.is_empty() {
                    let value =
                        serde_json::from_slice(&self.data).map_err(|_| "Invalid Messages JSON")?;
                    let safe = self.observe(value)?;
                    if !self.collect_message {
                        output.extend_from_slice(
                            format!(
                                "event: {}\ndata: {}\n\n",
                                safe["type"].as_str().unwrap_or("message"),
                                safe
                            )
                            .as_bytes(),
                        );
                    }
                }
                self.data.clear();
                self.event = None;
            } else if let Some(data) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data
                    .extend_from_slice(data.strip_prefix(' ').unwrap_or(data).as_bytes());
            } else if let Some(event) = line.strip_prefix("event:") {
                if self.event.is_some() {
                    return Err("Duplicate Messages event field");
                }
                self.event = Some(event.trim().to_owned());
            }
        }
        Ok(output)
    }

    fn reconstructed_message(&self) -> Value {
        let mut usage = serde_json::Map::new();
        for (index, field) in USAGE_FIELDS.iter().enumerate() {
            usage.insert((*field).to_owned(), json!(self.counts[index]));
        }
        let content: Vec<Value> = self.blocks.values().cloned().collect();
        json!({
            "id": self.message_id.as_deref().unwrap_or("msg_stream"),
            "type": "message",
            "role": "assistant",
            "model": self.public_model,
            "content": content,
            "stop_reason": self.stop.as_deref().unwrap_or("end_turn"),
            "stop_sequence": self.stop_sequence,
            "usage": Value::Object(usage),
        })
    }

    fn completion_id(&self) -> Option<&str> {
        if self.conflicting_message_id {
            None
        } else {
            self.message_id.as_deref()
        }
    }

    fn completion(&self) -> StreamCompletion {
        let usage = if self.invalid_usage {
            None
        } else {
            (|| {
                Some((
                    self.counts[0]?
                        .checked_add(self.counts[2].unwrap_or(0))?
                        .checked_add(self.counts[3].unwrap_or(0))?,
                    self.counts[1]?,
                ))
            })()
        };
        let token_categories = usage.and_then(|_| {
            if self.counts[2].is_none() && self.counts[3].is_none() {
                None
            } else {
                Some(niu_storage::RequestTokenCategories {
                    cached_input_tokens: self.counts[3].map(|v| v as i64),
                    cache_write_input_tokens: self.counts[2].map(|v| v as i64),
                    reasoning_output_tokens: None,
                })
            }
        });
        StreamCompletion {
            usage,
            token_categories,
            modality_details: Vec::new(),
            provider_model: self.provider_model.clone(),
            completion_id: self.completion_id().map(str::to_owned),
            invalid_output: false,
            finish_reasons: Some(vec![niu_storage::RequestChoiceFinish {
                index: 0,
                reason: map_messages_finish_reason(self.stop.as_deref().unwrap_or("end_turn")),
            }]),
        }
    }
}

fn replay_messages_sse(message: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    let mut start_msg = message.clone();
    if let Some(obj) = start_msg.as_object_mut() {
        obj.insert("content".into(), json!([]));
        obj.insert("stop_reason".into(), Value::Null);
        obj.insert("stop_sequence".into(), Value::Null);
    }
    let start_event = json!({"type": "message_start", "message": start_msg});
    out.extend_from_slice(format!("event: message_start\ndata: {start_event}\n\n").as_bytes());
    if let Some(blocks) = message.get("content").and_then(Value::as_array) {
        for (index, block) in blocks.iter().enumerate() {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let mut start_block = block.clone();
                    start_block["text"] = json!("");
                    let ev = json!({"type": "content_block_start", "index": index, "content_block": start_block});
                    out.extend_from_slice(
                        format!("event: content_block_start\ndata: {ev}\n\n").as_bytes(),
                    );
                    if let Some(text) = block.get("text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        let ev = json!({"type": "content_block_delta", "index": index, "delta": {"type": "text_delta", "text": text}});
                        out.extend_from_slice(
                            format!("event: content_block_delta\ndata: {ev}\n\n").as_bytes(),
                        );
                    }
                    let ev = json!({"type": "content_block_stop", "index": index});
                    out.extend_from_slice(
                        format!("event: content_block_stop\ndata: {ev}\n\n").as_bytes(),
                    );
                }
                Some("thinking") => {
                    let mut start_block = json!({"type": "thinking", "thinking": ""});
                    if let Some(sig) = block.get("signature") {
                        start_block["signature"] = sig.clone();
                    }
                    let ev = json!({"type": "content_block_start", "index": index, "content_block": start_block});
                    out.extend_from_slice(
                        format!("event: content_block_start\ndata: {ev}\n\n").as_bytes(),
                    );
                    if let Some(thinking) = block.get("thinking").and_then(Value::as_str)
                        && !thinking.is_empty()
                    {
                        let ev = json!({"type": "content_block_delta", "index": index, "delta": {"type": "thinking_delta", "thinking": thinking}});
                        out.extend_from_slice(
                            format!("event: content_block_delta\ndata: {ev}\n\n").as_bytes(),
                        );
                    }
                    let ev = json!({"type": "content_block_stop", "index": index});
                    out.extend_from_slice(
                        format!("event: content_block_stop\ndata: {ev}\n\n").as_bytes(),
                    );
                }
                Some("tool_use") => {
                    let mut start_block = block.clone();
                    start_block["input"] = json!({});
                    let ev = json!({"type": "content_block_start", "index": index, "content_block": start_block});
                    out.extend_from_slice(
                        format!("event: content_block_start\ndata: {ev}\n\n").as_bytes(),
                    );
                    if let Some(input) = block.get("input") {
                        let serialized = input.to_string();
                        if !serialized.is_empty() && serialized != "{}" {
                            let ev = json!({"type": "content_block_delta", "index": index, "delta": {"type": "input_json_delta", "partial_json": serialized}});
                            out.extend_from_slice(
                                format!("event: content_block_delta\ndata: {ev}\n\n").as_bytes(),
                            );
                        }
                    }
                    let ev = json!({"type": "content_block_stop", "index": index});
                    out.extend_from_slice(
                        format!("event: content_block_stop\ndata: {ev}\n\n").as_bytes(),
                    );
                }
                _ => {
                    let ev = json!({"type": "content_block_start", "index": index, "content_block": block});
                    out.extend_from_slice(
                        format!("event: content_block_start\ndata: {ev}\n\n").as_bytes(),
                    );
                    let ev = json!({"type": "content_block_stop", "index": index});
                    out.extend_from_slice(
                        format!("event: content_block_stop\ndata: {ev}\n\n").as_bytes(),
                    );
                }
            }
        }
    }
    let delta_event = json!({
        "type": "message_delta",
        "delta": {
            "stop_reason": message.get("stop_reason").cloned().unwrap_or(json!("end_turn")),
            "stop_sequence": message.get("stop_sequence").cloned().unwrap_or(Value::Null),
        },
        "usage": message.get("usage").cloned().unwrap_or(json!({}))
    });
    out.extend_from_slice(format!("event: message_delta\ndata: {delta_event}\n\n").as_bytes());
    out.extend_from_slice(b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
    out
}

pub fn tracked_messages_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    output_policy: Option<output_policy::BufferedOutputPolicy>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    if let Some(policy) = output_policy {
        let mut pending = PendingStreamAttempt::new(attempt);
        let timing = crate::request_timings::current();
        return Body::from_stream(futures_util::stream::once(async move {
            let mut upstream = Box::pin(upstream);
            let mut evidence = Messages::new(public_model, true);
            loop {
                match upstream.next().await {
                    Some(Ok(bytes)) => match evidence.feed(&bytes) {
                        Ok(_) => {
                            pending.sync_completion_id(
                                evidence.completion_id(),
                                evidence.conflicting_message_id,
                            );
                            if !evidence.done {
                                let mut partial = evidence.completion();
                                partial.finish_reasons = None;
                                pending.record_partial_usage(partial);
                            }
                            if evidence.has_output
                                && let Some(timing) = &timing
                            {
                                timing.output();
                            }
                            if evidence.done {
                                if let Some(context) = pending.take() {
                                    context.complete(evidence.completion()).await;
                                }
                                let _permit = &policy.slot;
                                let complete = Ok(evidence.reconstructed_message());
                                let out = match (policy.inspect)(complete).await {
                                    Ok(value) => replay_messages_sse(&value),
                                    Err(()) => b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"permission_error\",\"message\":\"Output withheld by the required output policy\"}}\n\n".to_vec(),
                                };
                                return Ok::<Bytes, std::io::Error>(Bytes::from(out));
                            }
                        }
                        Err(_) => {
                            pending.sync_completion_id(
                                evidence.completion_id(),
                                evidence.conflicting_message_id,
                            );
                            if let Some((context, cid)) = pending.take_for_failure() {
                                persist_stream_failure(
                                    context,
                                    niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                    cid,
                                )
                                .await;
                            }
                            return Ok::<Bytes, std::io::Error>(Bytes::from_static(
                                b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Upstream Messages stream did not complete safely\"}}\n\n",
                            ));
                        }
                    },
                    Some(Err(error)) => {
                        let kind = if error.is_timeout() {
                            niu_storage::RequestFailureKind::UpstreamTimeout
                        } else {
                            niu_storage::RequestFailureKind::UpstreamTransportError
                        };
                        if let Some((context, cid)) = pending.take_for_failure() {
                            persist_stream_failure(context, kind, cid).await;
                        }
                        return Ok::<Bytes, std::io::Error>(Bytes::from_static(
                            b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Upstream Messages stream did not complete safely\"}}\n\n",
                        ));
                    }
                    None => {
                        if let Some((context, cid)) = pending.take_for_failure() {
                            persist_stream_failure(
                                context,
                                niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                cid,
                            )
                            .await;
                        }
                        return Ok::<Bytes, std::io::Error>(Bytes::from_static(
                            b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Upstream Messages stream did not complete safely\"}}\n\n",
                        ));
                    }
                }
            }
        }));
    }

    let state = (
        Box::pin(upstream),
        Messages::new(public_model, false),
        PendingStreamAttempt::new(attempt),
        false,
        crate::request_timings::current(),
    );
    Body::from_stream(futures_util::stream::unfold(
        state,
        |(mut upstream, mut evidence, mut attempt, stopped, timing)| async move {
            if stopped {
                return None;
            }
            let result = match upstream.next().await {
                Some(Ok(bytes)) => evidence
                    .feed(&bytes)
                    .map_err(|_| niu_storage::RequestFailureKind::UpstreamInvalidResponse),
                Some(Err(error)) => Err(if error.is_timeout() {
                    niu_storage::RequestFailureKind::UpstreamTimeout
                } else {
                    niu_storage::RequestFailureKind::UpstreamTransportError
                }),
                None => Err(niu_storage::RequestFailureKind::UpstreamInvalidResponse),
            };
            let (bytes, stopped) = match result {
                Ok(bytes) => {
                    attempt.sync_completion_id(
                        evidence.completion_id(),
                        evidence.conflicting_message_id,
                    );
                    if !evidence.done {
                        let mut partial = evidence.completion();
                        partial.finish_reasons = None;
                        attempt.record_partial_usage(partial);
                    }
                    if evidence.has_output
                        && let Some(timing) = &timing
                    {
                        timing.output();
                    }
                    if evidence.done
                        && let Some(context) = attempt.take()
                    {
                        context.complete(evidence.completion()).await;
                    }
                    (bytes, evidence.done)
                }
                Err(kind) => {
                    attempt.sync_completion_id(
                        evidence.completion_id(),
                        evidence.conflicting_message_id,
                    );
                    if let Some((context, cid)) = attempt.take_for_failure() {
                        persist_stream_failure(context, kind, cid).await;
                    }
                    (b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Upstream Messages stream did not complete safely\"}}\n\n".to_vec(),true)
                }
            };
            Some((
                Ok::<_, std::io::Error>(Bytes::from(bytes)),
                (upstream, evidence, attempt, stopped, timing),
            ))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_stream_accepts_thinking_blocks_and_omitted_cache_counters() {
        let mut messages = Messages::new("anthropic/claude-sonnet-4".to_owned(), false);
        let stream = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-sonnet-4-20250514\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":null}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Let me think...\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig_abc\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Done.\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":12}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let out = messages.feed(stream.as_bytes()).expect("valid stream");
        assert!(!out.is_empty());
        assert!(messages.done);
        let completion = messages.completion();
        assert_eq!(completion.usage, Some((25, 12)));
        assert!(completion.token_categories.is_none());
    }

    #[test]
    fn messages_stream_passes_through_large_tool_calls_all_stop_reasons_and_unknown_blocks() {
        let mut messages = Messages::new("anthropic/claude-sonnet-4".to_owned(), false);
        // Simulate a >128 KiB Write tool call (previously aborted at 64 KiB).
        let big_payload = "x".repeat(150_000);
        let start = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_big\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-sonnet-4\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":100,\"output_tokens\":1,\"cost\":0.42}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_big\",\"name\":\"Write\",\"input\":{}}}\n\n",
        );
        let out_start = messages.feed(start.as_bytes()).expect("start");
        let start_str = String::from_utf8(out_start).unwrap();
        assert!(!start_str.contains("\"cost\""));
        assert!(start_str.contains("anthropic/claude-sonnet-4"));

        let delta = format!(
            "event: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"input_json_delta\",\"partial_json\":\"{{\\\"content\\\":\\\"{big_payload}\\\"}}\"}}}}\n\n"
        );
        let out_delta = messages.feed(delta.as_bytes()).expect("large tool delta");
        assert!(out_delta.len() > 150_000);

        // Also test newer block type + stop_reason = pause_turn / model_context_window_exceeded / refusal.
        let rest = concat!(
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"compaction\",\"content\":\"summary\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"pause_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":250}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let out_rest = messages.feed(rest.as_bytes()).expect("rest");
        let rest_str = String::from_utf8(out_rest).unwrap();
        assert!(rest_str.contains("\"type\":\"compaction\""));
        assert!(rest_str.contains("\"stop_reason\":\"pause_turn\""));
        assert!(messages.done);
        assert_eq!(messages.completion().usage, Some((100, 250)));

        for stop_reason in ["refusal", "model_context_window_exceeded", "future_reason"] {
            let mut m = Messages::new("anthropic/claude-sonnet-4".to_owned(), false);
            let s = format!(
                "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"id\":\"msg_s\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude\",\"content\":[],\"stop_reason\":null,\"usage\":{{\"input_tokens\":5,\"output_tokens\":1}}}}}}\n\n\
                 event: message_delta\ndata: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"{stop_reason}\",\"stop_sequence\":null}},\"usage\":{{\"output_tokens\":4}}}}\n\n\
                 event: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
            );
            let out = m.feed(s.as_bytes()).expect(stop_reason);
            assert!(String::from_utf8(out).unwrap().contains(stop_reason));
            assert!(m.done);
            assert_eq!(m.completion().completion_id.as_deref(), Some("msg_s"));
        }
    }

    #[test]
    fn messages_stream_preserves_verified_message_id_and_guards_conflicts() {
        let mut messages = Messages::new("openai/qwen2.5-0.5b-instruct".to_owned(), false);
        let start = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_63682\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"qwen2.5-0.5b-instruct\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":44,\"output_tokens\":1}}}\n\n"
        );
        messages.feed(start.as_bytes()).unwrap();
        // Observed immediately after message_start so client disconnect preserves ID.
        assert_eq!(messages.completion_id(), Some("msg_63682"));
        assert_eq!(
            messages.completion().completion_id.as_deref(),
            Some("msg_63682")
        );

        let rest = concat!(
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"63682\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":6}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        messages.feed(rest.as_bytes()).unwrap();
        assert!(messages.done);
        let completion = messages.completion();
        assert_eq!(completion.usage, Some((44, 6)));
        assert_eq!(completion.completion_id.as_deref(), Some("msg_63682"));

        // Never fabricate `msg_stream` when message_start has not delivered an ID.
        let fresh = Messages::new("openai/qwen2.5-0.5b-instruct".to_owned(), false);
        assert_eq!(fresh.completion().completion_id, None);

        // Conflicting ID on a subsequent event clears completion_id instead of overwriting.
        let mut conflict = Messages::new("anthropic/claude-sonnet-4".to_owned(), false);
        conflict
            .feed(
                concat!(
                    "event: message_start\n",
                    "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_first\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n",
                    "event: message_meta\n",
                    "data: {\"type\":\"message_meta\",\"message\":{\"id\":\"msg_second\"}}\n\n",
                    "event: message_stop\n",
                    "data: {\"type\":\"message_stop\"}\n\n"
                )
                .as_bytes(),
            )
            .unwrap();
        assert!(conflict.conflicting_message_id);
        assert_eq!(conflict.completion().completion_id, None);
    }
}
