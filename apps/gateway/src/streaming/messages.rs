//! Native text/client-tool SSE state machine. Output is projected, never passed through.
use super::{PendingStreamAttempt, StreamAttempt, StreamCompletion, persist_stream_failure};
use axum::body::{Body, Bytes};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};

const USAGE_FIELDS: [&str; 4] = [
    "input_tokens",
    "output_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
];

const MAX_CITATIONS_PER_BLOCK: usize = 256;
const MAX_CITED_TEXT_BYTES: usize = 65_536;
const MAX_DOCUMENT_TITLE_BYTES: usize = 512;
const MAX_DOCUMENT_INDEX: u64 = 10_000;

/// Allowlist-project one Anthropic document citation object so no arbitrary
/// upstream metadata can cross the customer boundary.
pub(crate) fn sanitize_citation(value: &Value) -> Option<Value> {
    let obj = value.as_object()?;
    let kind = obj.get("type")?.as_str()?;
    let cited_text = obj
        .get("cited_text")?
        .as_str()
        .filter(|s| s.len() <= MAX_CITED_TEXT_BYTES)?;
    let document_index = obj
        .get("document_index")?
        .as_u64()
        .filter(|index| *index <= MAX_DOCUMENT_INDEX)?;
    let document_title = match obj.get("document_title") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(title)) if title.len() <= MAX_DOCUMENT_TITLE_BYTES => {
            Value::String(title.clone())
        }
        Some(_) => return None,
    };
    match kind {
        "char_location" => {
            if !obj.keys().all(|k| {
                [
                    "type",
                    "cited_text",
                    "document_index",
                    "document_title",
                    "start_char_index",
                    "end_char_index",
                ]
                .contains(&k.as_str())
            }) {
                return None;
            }
            let start = obj.get("start_char_index")?.as_u64()?;
            let end = obj.get("end_char_index")?.as_u64()?;
            if end < start {
                return None;
            }
            Some(json!({
                "type": "char_location",
                "cited_text": cited_text,
                "document_index": document_index,
                "document_title": document_title,
                "start_char_index": start,
                "end_char_index": end,
            }))
        }
        "page_location" => {
            if !obj.keys().all(|k| {
                [
                    "type",
                    "cited_text",
                    "document_index",
                    "document_title",
                    "start_page_number",
                    "end_page_number",
                ]
                .contains(&k.as_str())
            }) {
                return None;
            }
            let start = obj.get("start_page_number")?.as_u64()?;
            let end = obj.get("end_page_number")?.as_u64()?;
            if start == 0 || end < start {
                return None;
            }
            Some(json!({
                "type": "page_location",
                "cited_text": cited_text,
                "document_index": document_index,
                "document_title": document_title,
                "start_page_number": start,
                "end_page_number": end,
            }))
        }
        "content_block_location" => {
            if !obj.keys().all(|k| {
                [
                    "type",
                    "cited_text",
                    "document_index",
                    "document_title",
                    "start_block_index",
                    "end_block_index",
                ]
                .contains(&k.as_str())
            }) {
                return None;
            }
            let start = obj.get("start_block_index")?.as_u64()?;
            let end = obj.get("end_block_index")?.as_u64()?;
            if end < start {
                return None;
            }
            Some(json!({
                "type": "content_block_location",
                "cited_text": cited_text,
                "document_index": document_index,
                "document_title": document_title,
                "start_block_index": start,
                "end_block_index": end,
            }))
        }
        _ => None,
    }
}

pub(crate) fn sanitize_citations(value: &Value) -> Option<Vec<Value>> {
    if value.is_null() {
        return Some(Vec::new());
    }
    let items = value.as_array()?;
    if items.len() > MAX_CITATIONS_PER_BLOCK {
        return None;
    }
    items.iter().map(sanitize_citation).collect()
}

struct Messages {
    public_model: String,
    tools: Option<crate::native_messages_tools::StreamTools>,
    tool: Option<(Value, String)>,
    thinking: bool,
    tool_ids: std::collections::BTreeSet<String>,
    tool_names: Vec<String>,
    tool_bytes: usize,
    provider_model: Option<String>,
    line: Vec<u8>,
    data: Vec<u8>,
    event: Option<String>,
    event_bytes: usize,
    skip_lf: bool,
    first_line: bool,
    started: bool,
    blocks: u64,
    active: bool,
    stop: Option<String>,
    counts: [Option<u64>; 4],
    invalid_usage: bool,
    done: bool,
    has_output: bool,
}

impl Messages {
    fn new(public_model: String, tools: Option<crate::native_messages_tools::StreamTools>) -> Self {
        Self {
            public_model,
            tools,
            tool: None,
            thinking: false,
            tool_ids: Default::default(),
            tool_names: Vec::new(),
            tool_bytes: 0,
            provider_model: None,
            line: vec![],
            data: vec![],
            event: None,
            event_bytes: 0,
            skip_lf: false,
            first_line: true,
            started: false,
            blocks: 0,
            active: false,
            stop: None,
            counts: [None; 4],
            invalid_usage: false,
            done: false,
            has_output: false,
        }
    }

    fn usage(&mut self, value: &Value) -> Value {
        let mut output = serde_json::Map::new();
        for (index, field) in USAGE_FIELDS.iter().enumerate() {
            if let Some(value) = value.get(field) {
                let next = value.as_u64().filter(|n| *n <= 9_007_199_254_740_991);
                if (!value.is_null() && next.is_none())
                    || self.counts[index]
                        .zip(next)
                        .is_some_and(|(old, new)| new < old)
                {
                    self.invalid_usage = true;
                }
                if let Some(next) = next {
                    self.counts[index] = Some(next);
                }
                output.insert((*field).to_owned(), json!(next));
            }
        }
        Value::Object(output)
    }

    fn observe(&mut self, value: Value) -> Result<Value, &'static str> {
        let kind = value["type"].as_str().ok_or("Messages event has no type")?;
        if self.event.as_deref().is_some_and(|event| event != kind) {
            return Err("Messages event type mismatch");
        }
        match kind {
            "ping" => Ok(json!({"type":"ping"})),
            "message_start" if !self.started => {
                let message = &value["message"];
                let id = message["id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
                    .ok_or("Invalid Messages identity")?;
                let model = message["model"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
                    .ok_or("Invalid Messages model")?;
                if message["type"] != "message"
                    || message["role"] != "assistant"
                    || message["content"].as_array().is_none_or(|a| !a.is_empty())
                    || !message["stop_reason"].is_null()
                {
                    return Err("Invalid Messages start");
                }
                self.started = true;
                self.provider_model = Some(model.to_owned());
                let usage = self.usage(&message["usage"]);
                Ok(
                    json!({"type":kind,"message":{"id":id,"type":"message","role":"assistant","model":self.public_model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":usage}}),
                )
            }
            "content_block_start"
                if self.started && !self.active && self.stop.is_none() && self.blocks < 128 =>
            {
                if value["index"].as_u64() != Some(self.blocks) {
                    return Err("Invalid Messages block order");
                }
                let block_type = value["content_block"]["type"].as_str();
                if block_type == Some("tool_use") {
                    let safe = self
                        .tools
                        .as_ref()
                        .and_then(|t| t.start(&value["content_block"]))
                        .ok_or("Unsupported Messages tool start")?;
                    let id = safe["id"]
                        .as_str()
                        .ok_or("Invalid Messages tool identity")?
                        .to_owned();
                    if !self.tool_ids.insert(id) {
                        return Err("Duplicate Messages tool identity");
                    }
                    self.tool_names.push(
                        safe["name"]
                            .as_str()
                            .ok_or("Invalid Messages tool name")?
                            .to_owned(),
                    );
                    self.active = true;
                    self.has_output = true;
                    self.tool = Some((safe.clone(), String::new()));
                    return Ok(json!({"type":kind,"index":self.blocks,"content_block":safe}));
                }
                if block_type == Some("thinking") {
                    let thinking = value["content_block"]["thinking"]
                        .as_str()
                        .ok_or("Invalid Messages thinking block")?;
                    let signature = match value["content_block"].get("signature") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(sig)) => Some(sig.as_str()),
                        Some(_) => return Err("Invalid Messages thinking signature"),
                    };
                    self.active = true;
                    self.thinking = true;
                    self.has_output |= !thinking.is_empty();
                    let mut block = json!({"type":"thinking","thinking":thinking});
                    if let Some(sig) = signature {
                        block["signature"] = json!(sig);
                    }
                    return Ok(json!({"type":kind,"index":self.blocks,"content_block":block}));
                }
                if block_type == Some("redacted_thinking") {
                    let data = value["content_block"]["data"]
                        .as_str()
                        .ok_or("Invalid Messages redacted thinking block")?;
                    self.active = true;
                    self.thinking = true;
                    self.has_output = true;
                    return Ok(
                        json!({"type":kind,"index":self.blocks,"content_block":{"type":"redacted_thinking","data":data}}),
                    );
                }
                if block_type != Some("text") || !value["content_block"]["text"].is_string() {
                    return Err("Unsupported Messages block");
                }
                let citations = match value["content_block"].get("citations") {
                    None => Vec::new(),
                    Some(raw) => sanitize_citations(raw).ok_or("Unsupported Messages block")?,
                };
                self.active = true;
                self.has_output |= value["content_block"]["text"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                    || !citations.is_empty();
                let mut block = json!({"type":"text","text":value["content_block"]["text"]});
                if !citations.is_empty() {
                    block["citations"] = Value::Array(citations);
                }
                Ok(json!({"type":kind,"index":self.blocks,"content_block":block}))
            }
            "content_block_delta" if self.active && self.stop.is_none() => {
                if value["index"].as_u64() != Some(self.blocks) {
                    return Err("Invalid Messages block order");
                }
                if let Some((_, input)) = &mut self.tool {
                    if value["delta"]["type"] != "input_json_delta" {
                        return Err("Invalid Messages tool delta");
                    }
                    let part = value["delta"]["partial_json"]
                        .as_str()
                        .ok_or("Invalid Messages tool JSON fragment")?;
                    if input.len().saturating_add(part.len()) > 65_536
                        || self.tool_bytes.saturating_add(part.len()) > 262_144
                    {
                        return Err("Messages tool JSON exceeds inspection limit");
                    }
                    input.push_str(part);
                    self.tool_bytes += part.len();
                    return Ok(
                        json!({"type":kind,"index":self.blocks,"delta":{"type":"input_json_delta","partial_json":part}}),
                    );
                }
                if self.thinking {
                    match value["delta"]["type"].as_str() {
                        Some("thinking_delta") => {
                            let thinking = value["delta"]["thinking"]
                                .as_str()
                                .ok_or("Invalid Messages thinking delta")?;
                            self.has_output |= !thinking.is_empty();
                            return Ok(
                                json!({"type":kind,"index":self.blocks,"delta":{"type":"thinking_delta","thinking":thinking}}),
                            );
                        }
                        Some("signature_delta") => {
                            let signature = value["delta"]["signature"]
                                .as_str()
                                .ok_or("Invalid Messages signature delta")?;
                            return Ok(
                                json!({"type":kind,"index":self.blocks,"delta":{"type":"signature_delta","signature":signature}}),
                            );
                        }
                        _ => return Err("Invalid Messages thinking delta"),
                    }
                }
                if value["delta"]["type"] == "citations_delta" {
                    let delta_obj = value["delta"]
                        .as_object()
                        .ok_or("Unsupported Messages delta")?;
                    if !delta_obj
                        .keys()
                        .all(|k| ["type", "citation"].contains(&k.as_str()))
                    {
                        return Err("Unsupported Messages delta");
                    }
                    let citation = sanitize_citation(&value["delta"]["citation"])
                        .ok_or("Unsupported Messages citation")?;
                    self.has_output = true;
                    return Ok(json!({
                        "type": kind,
                        "index": self.blocks,
                        "delta": {
                            "type": "citations_delta",
                            "citation": citation
                        }
                    }));
                }
                if value["delta"]["type"] != "text_delta" || !value["delta"]["text"].is_string() {
                    return Err("Unsupported Messages delta");
                }
                self.has_output |= value["delta"]["text"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty());
                Ok(
                    json!({"type":kind,"index":self.blocks,"delta":{"type":"text_delta","text":value["delta"]["text"]}}),
                )
            }
            "content_block_stop" if self.active => {
                if value["index"].as_u64() != Some(self.blocks) {
                    return Err("Invalid Messages block order");
                }
                if let Some((start, input)) = self.tool.take() {
                    let input = if input.is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(&input).map_err(|_| "Invalid Messages tool JSON")?
                    };
                    if !self
                        .tools
                        .as_ref()
                        .is_some_and(|tools| tools.complete(&start, input))
                    {
                        return Err("Invalid Messages tool arguments");
                    }
                }
                self.thinking = false;
                let index = self.blocks;
                self.blocks += 1;
                self.active = false;
                Ok(json!({"type":kind,"index":index}))
            }
            "message_delta" if self.started && !self.active => {
                let stop = value["delta"]["stop_reason"]
                    .as_str()
                    .filter(|s| ["end_turn", "max_tokens", "stop_sequence", "tool_use"].contains(s))
                    .ok_or("Invalid Messages finish reason")?;
                if !self.tools.as_ref().map_or(stop != "tool_use", |tools| {
                    tools.finish(stop, &self.tool_names)
                }) {
                    return Err("Invalid Messages tool selection or finish");
                }
                if self.stop.as_deref().is_some_and(|old| old != stop) {
                    return Err("Conflicting Messages finish reason");
                }
                let sequence = &value["delta"]["stop_sequence"];
                if !sequence.is_null() && sequence.as_str().is_none_or(|s| s.len() > 512) {
                    return Err("Invalid Messages stop sequence");
                }
                self.stop = Some(stop.to_owned());
                let usage = self.usage(&value["usage"]);
                Ok(
                    json!({"type":kind,"delta":{"stop_reason":stop,"stop_sequence":sequence},"usage":usage}),
                )
            }
            "message_stop" if self.started && !self.active && self.stop.is_some() => {
                self.done = true;
                Ok(json!({"type":kind}))
            }
            _ => Err("Unsupported or out-of-order Messages event"),
        }
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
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
            if self.event_bytes > 262_144 {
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
                    output.extend_from_slice(
                        format!(
                            "event: {}\ndata: {}\n\n",
                            safe["type"].as_str().unwrap_or("message"),
                            safe
                        )
                        .as_bytes(),
                    );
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
            provider_model: self.provider_model.clone(),
            invalid_output: false,
            finish_reasons: Some(vec![niu_storage::RequestChoiceFinish {
                index: 0,
                reason: if self.stop.as_deref() == Some("tool_use") {
                    niu_storage::RequestFinishReason::ToolCalls
                } else if self.stop.as_deref() == Some("max_tokens") {
                    niu_storage::RequestFinishReason::Length
                } else {
                    niu_storage::RequestFinishReason::Stop
                },
            }]),
        }
    }
}

pub fn tracked_messages_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    tools: Option<crate::native_messages_tools::StreamTools>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let state = (
        Box::pin(upstream),
        Messages::new(public_model, tools),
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
                    if let Some(context) = attempt.take() {
                        persist_stream_failure(context, kind).await;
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
        let mut messages = Messages::new("anthropic/claude-sonnet-4".to_owned(), None);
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
    fn messages_stream_projects_sanitized_document_citations_and_rejects_extra_fields() {
        let mut messages = Messages::new("anthropic/claude-sonnet-4".to_owned(), None);
        let stream = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_cit\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-sonnet-4-20250514\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":30,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\",\"citations\":[]}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"citations_delta\",\"citation\":{\"type\":\"page_location\",\"cited_text\":\"Section 2 states...\",\"document_index\":0,\"document_title\":\"Spec.pdf\",\"start_page_number\":2,\"end_page_number\":2}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"According to page 2...\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":10}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let out = messages
            .feed(stream.as_bytes())
            .expect("valid citation stream");
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\"type\":\"citations_delta\""));
        assert!(text.contains("\"type\":\"page_location\""));
        assert!(text.contains("\"cited_text\":\"Section 2 states...\""));
        assert!(messages.done);
        assert_eq!(messages.completion().usage, Some((30, 10)));

        // Unknown nested metadata inside a citation must be rejected.
        let mut bad = Messages::new("anthropic/claude-sonnet-4".to_owned(), None);
        let bad_stream = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_bad\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-sonnet-4-20250514\",\"content\":[],\"stop_reason\":null,\"stop_sequence\":null,\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"citations_delta\",\"citation\":{\"type\":\"char_location\",\"cited_text\":\"hi\",\"document_index\":0,\"document_title\":null,\"start_char_index\":0,\"end_char_index\":2,\"provider_cost\":\"0.01\"}}}\n\n"
        );
        assert!(bad.feed(bad_stream.as_bytes()).is_err());
    }
}
