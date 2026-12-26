//! Complete bounded customer-stream assembly. Framing stays in CustomerSse;
//! policy compilation, inspection and durable decisions stay in its caller.
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::OwnedSemaphorePermit;

struct LimitedWriter<'a> {
    output: &'a mut Vec<u8>,
    limit: usize,
}
impl Write for LimitedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.output.len()) {
            return Err(io::Error::other("filtered output limit exceeded"));
        }
        self.output.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const TEXT_LIMIT: usize = crate::customer_response::MAX_STRUCTURED_RESPONSE_BYTES;
const EVENT_LIMIT: usize = 32 * 1024 * 1024;
type Inspection = dyn Fn(
        Result<Value, crate::guardrails::input::InspectionError>,
    ) -> BoxFuture<'static, Result<Value, ()>>
    + Send
    + Sync;

#[derive(Clone)]
pub struct BufferedOutputPolicy {
    pub inspect: Arc<Inspection>,
    /// Acquired before dispatch; clones share one permit until collection ends.
    pub slot: Arc<OwnedSemaphorePermit>,
}

type Observation = dyn Fn(Result<Value, crate::guardrails::input::InspectionError>) -> BoxFuture<'static, ()>
    + Send
    + Sync;

#[derive(Clone)]
pub struct StreamOutputObservation {
    pub observe: Arc<Observation>,
    pub slot: Option<Arc<OwnedSemaphorePermit>>,
}

pub(super) struct ObservationState {
    callback: Option<StreamOutputObservation>,
    tracker: tokio_util::task::TaskTracker,
    collector: Option<Collector>,
    error: Option<crate::guardrails::input::InspectionError>,
}
impl ObservationState {
    pub(super) fn new(
        responses: bool,
        callback: StreamOutputObservation,
        tracker: tokio_util::task::TaskTracker,
        collect: bool,
    ) -> Self {
        let capacity = callback.slot.is_some();
        Self {
            callback: Some(callback),
            tracker,
            collector: (capacity && collect).then(|| Collector::new(responses)),
            error: (!capacity).then_some(crate::guardrails::input::InspectionError::ResourceLimit),
        }
    }
    pub(super) fn finish_required(
        &mut self,
        original: &Result<Value, crate::guardrails::input::InspectionError>,
    ) {
        let result = if let Some(error) = self.error.take() {
            Err(error)
        } else {
            match original {
                Ok(value) => Ok(value.clone()),
                Err(crate::guardrails::input::InspectionError::ResourceLimit) => {
                    Err(crate::guardrails::input::InspectionError::ResourceLimit)
                }
                Err(crate::guardrails::input::InspectionError::InvalidPattern) => {
                    Err(crate::guardrails::input::InspectionError::InvalidPattern)
                }
                Err(crate::guardrails::input::InspectionError::Blocked) => {
                    Err(crate::guardrails::input::InspectionError::Blocked)
                }
                Err(crate::guardrails::input::InspectionError::UnsupportedContent) => {
                    Err(crate::guardrails::input::InspectionError::UnsupportedContent)
                }
            }
        };
        if let Some(callback) = self.callback.take() {
            spawn_observation(&self.tracker, callback, result);
        }
    }
    fn retain(&mut self, result: Result<(), &'static str>) {
        if let Err(reason) = result {
            self.collector = None;
            self.error = Some(classify(reason));
        }
    }
    fn account(&mut self, bytes: usize) {
        if let Some(collector) = &mut self.collector {
            let result = collector.account(bytes);
            self.retain(result);
        }
    }
    fn observe(&mut self, value: &Value) {
        if let Some(collector) = &mut self.collector {
            let result = collector.observe(value);
            self.retain(result);
        }
    }
    fn finish(&mut self) {
        let result = match self.error.take() {
            Some(error) => Err(error),
            None => self
                .collector
                .take()
                .ok_or(crate::guardrails::input::InspectionError::UnsupportedContent)
                .and_then(|collector| collector.complete().map_err(classify)),
        };
        if let Some(callback) = self.callback.take() {
            spawn_observation(&self.tracker, callback, result);
        }
    }
}
impl Drop for ObservationState {
    fn drop(&mut self) {
        // Without terminal evidence, no collected prefix is a complete output.
        // Cancellation or protocol failure cannot become an invented clear result.
        if let Some(callback) = self.callback.take() {
            let error = self
                .error
                .take()
                .unwrap_or(crate::guardrails::input::InspectionError::UnsupportedContent);
            spawn_observation(&self.tracker, callback, Err(error));
        }
    }
}
fn spawn_observation(
    tracker: &tokio_util::task::TaskTracker,
    callback: StreamOutputObservation,
    result: Result<Value, crate::guardrails::input::InspectionError>,
) {
    tracker.spawn(async move {
        let permit = callback.slot;
        (callback.observe)(result).await;
        drop(permit);
    });
}
fn classify(reason: &'static str) -> crate::guardrails::input::InspectionError {
    if reason.contains("limit exceeded") {
        crate::guardrails::input::InspectionError::ResourceLimit
    } else {
        crate::guardrails::input::InspectionError::UnsupportedContent
    }
}

/// Only framing/projection errors can fail delivery. Observation collection
/// errors discard the side buffer and never propagate through feed/finish.
pub(super) struct ObservedCustomerOutput {
    customer: crate::customer_response::CustomerSse,
    observation: Option<ObservationState>,
}
impl ObservedCustomerOutput {
    pub(super) fn new(
        responses: bool,
        public_model: Option<String>,
        callback: Option<StreamOutputObservation>,
        tracker: tokio_util::task::TaskTracker,
    ) -> Self {
        Self {
            customer: crate::customer_response::CustomerSse::with_protocol(responses, public_model),
            observation: callback
                .map(|callback| ObservationState::new(responses, callback, tracker, true)),
        }
    }
    pub(super) fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        let Some(observation) = &mut self.observation else {
            return self.customer.feed(bytes);
        };
        observation.account(bytes.len());
        self.customer.feed_with_observer(bytes, &mut |value| {
            observation.observe(value);
            Ok(())
        })
    }
    pub(super) fn finish_terminal(&mut self) -> Result<Vec<u8>, &'static str> {
        let Some(observation) = &mut self.observation else {
            return self.customer.finish_terminal();
        };
        self.customer.finish_terminal_with_observer(&mut |value| {
            observation.observe(value);
            Ok(())
        })
    }
    pub(super) fn set_customer_tariff(
        &mut self,
        tariff: Option<niu_storage::AttemptCustomerTariff>,
    ) {
        self.customer.set_customer_tariff(tariff);
    }
    pub(super) fn finish_observation(&mut self) {
        if let Some(mut observation) = self.observation.take() {
            observation.finish();
        }
    }
}

#[derive(Default)]
struct CollectedToolCall {
    id: String,
    kind: String,
    name: String,
    arguments: String,
}

pub(super) struct Collector {
    responses: bool,
    wire_bytes: usize,
    text_bytes: usize,
    metadata: Value,
    text: BTreeMap<String, String>,
    tool_calls: BTreeMap<usize, CollectedToolCall>,
    response_text: BTreeMap<(usize, usize, String), String>,
    terminal: Option<Value>,
    finish: Option<Value>,
    usage: Option<Value>,
}
impl Collector {
    pub(super) fn new(responses: bool) -> Self {
        Self {
            responses,
            wire_bytes: 0,
            text_bytes: 0,
            metadata: json!({}),
            text: BTreeMap::new(),
            tool_calls: BTreeMap::new(),
            response_text: BTreeMap::new(),
            terminal: None,
            finish: None,
            usage: None,
        }
    }
    pub(super) fn account(&mut self, bytes: usize) -> Result<(), &'static str> {
        self.wire_bytes = self
            .wire_bytes
            .checked_add(bytes)
            .ok_or("output buffer limit exceeded")?;
        if self.wire_bytes > EVENT_LIMIT {
            return Err("output buffer limit exceeded");
        }
        Ok(())
    }
    fn text_budget(&mut self, bytes: usize) -> Result<(), &'static str> {
        self.text_bytes = self
            .text_bytes
            .checked_add(bytes)
            .ok_or("output text limit exceeded")?;
        if self.text_bytes > TEXT_LIMIT {
            return Err("output text limit exceeded");
        }
        Ok(())
    }
    pub(super) fn observe(&mut self, v: &Value) -> Result<(), &'static str> {
        if self.responses {
            return self.observe_responses(v);
        }
        let obj = v.as_object().ok_or("unsupported output event")?;
        if obj.iter().any(|(k, value)| {
            ![
                "id",
                "object",
                "created",
                "model",
                "provider",
                "choices",
                "usage",
                "system_fingerprint",
                "service_tier",
                "citations",
            ]
            .contains(&k.as_str())
                && !crate::guardrails::output::numeric_chat_timings(k, value)
        }) {
            return Err("unsupported output event");
        }
        for field in [
            "id",
            "created",
            "model",
            "provider",
            "system_fingerprint",
            "service_tier",
        ] {
            if let Some(value) = v.get(field) {
                if self.metadata.get(field).is_some_and(|saved| saved != value) {
                    return Err("conflicting output identity");
                }
                self.metadata[field] = value.clone();
            }
        }
        if let Some(citations) = v.get("citations").filter(|c| !c.is_null()) {
            self.metadata["citations"] = citations.clone();
        }
        if let Some(usage) = v.get("usage").filter(|u| !u.is_null()) {
            self.usage = Some(usage.clone());
        }
        let choices = v["choices"].as_array().ok_or("invalid stream choices")?;
        if choices.len() > 1 {
            return Err("multiple output choices unsupported");
        }
        for c in choices {
            if c["index"].as_u64() != Some(0) {
                return Err("unsupported stream choice");
            }
            let delta = c["delta"].as_object().ok_or("invalid output delta")?;
            if delta
                .get("role")
                .is_some_and(|r| !r.is_null() && r != "assistant")
            {
                return Err("unsupported output delta");
            }
            for field in ["content", "refusal", "reasoning", "reasoning_content"] {
                match delta.get(field) {
                    Some(Value::String(s)) => {
                        self.text_budget(s.len())?;
                        self.text.entry(field.into()).or_default().push_str(s);
                    }
                    None | Some(Value::Null) => {}
                    _ => return Err("unsupported output text"),
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let call_index =
                        call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if call_index >= 1024 {
                        return Err("output buffer limit exceeded");
                    }
                    if let Some(args) = call.pointer("/function/arguments").and_then(Value::as_str)
                    {
                        self.text_budget(args.len())?;
                    }
                    let entry = self.tool_calls.entry(call_index).or_default();
                    if let Some(id) = call
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        && entry.id.is_empty()
                    {
                        entry.id = id.to_owned();
                    }
                    if let Some(kind) = call
                        .get("type")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        entry.kind = kind.to_owned();
                    }
                    if let Some(func) = call.get("function").and_then(Value::as_object) {
                        if let Some(name) = func.get("name").and_then(Value::as_str)
                            && (entry.name.is_empty() || entry.name != name)
                        {
                            entry.name.push_str(name);
                        }
                        if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                            entry.arguments.push_str(args);
                        }
                    }
                }
            }
            if let Some(reason) = c.get("finish_reason").filter(|x| !x.is_null()) {
                if reason.as_str().is_none_or(str::is_empty) {
                    return Err("unsupported output finish reason");
                }
                if self.finish.as_ref().is_some_and(|saved| saved != reason) {
                    return Err("conflicting output finish reason");
                }
                self.finish = Some(reason.clone());
            }
        }
        Ok(())
    }
    fn observe_responses(&mut self, v: &Value) -> Result<(), &'static str> {
        let kind = v["type"].as_str().ok_or("invalid Responses event")?;
        match kind {
            "response.output_text.delta" | "response.refusal.delta" => {
                let text = v["delta"].as_str().ok_or("invalid Responses text delta")?;
                let output = index(v, "output_index")?;
                let content = index(v, "content_index")?;
                self.text_budget(text.len())?;
                let field = if kind == "response.output_text.delta" {
                    "text"
                } else {
                    "refusal"
                };
                self.response_text
                    .entry((output, content, field.into()))
                    .or_default()
                    .push_str(text);
            }
            "response.function_call_arguments.delta"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_text.delta" => {
                if let Some(text) = v.get("delta").and_then(Value::as_str) {
                    self.text_budget(text.len())?;
                }
            }
            "response.completed" | "response.incomplete" => {
                if self.terminal.is_some() {
                    return Err("duplicate Responses terminal");
                }
                self.terminal = Some(v["response"].clone());
            }
            "response.created" | "response.in_progress" => {}
            "response.content_part.added" | "response.content_part.done" => {
                if let (Ok(oi), Ok(ci)) = (index(v, "output_index"), index(v, "content_index"))
                    && let Some(field) = match v["part"]["type"].as_str() {
                        Some("output_text") => Some("text"),
                        Some("refusal") => Some("refusal"),
                        _ => None,
                    }
                {
                    self.response_text
                        .entry((oi, ci, field.into()))
                        .or_default();
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn complete(&self) -> Result<Value, &'static str> {
        if !self.responses {
            let finish = self
                .finish
                .clone()
                .ok_or("missing stream choice completion")?;
            if self.text.is_empty() && self.tool_calls.is_empty() {
                return Err("missing inspectable output text");
            }
            let mut message = json!({"role":"assistant"});
            for (field, text) in &self.text {
                message[field] = json!(text);
            }
            if !self.tool_calls.is_empty() {
                if !self.text.contains_key("content") {
                    message["content"] = Value::Null;
                }
                let calls: Vec<Value> = self
                    .tool_calls
                    .values()
                    .map(|call| {
                        json!({
                            "id": call.id,
                            "type": if call.kind.is_empty() { "function" } else { call.kind.as_str() },
                            "function": {
                                "name": call.name,
                                "arguments": call.arguments,
                            }
                        })
                    })
                    .collect();
                message["tool_calls"] = Value::Array(calls);
            }
            let mut result = self.metadata.clone();
            result["object"] = json!("chat.completion");
            result["choices"] = json!([{"index":0,"message":message,"finish_reason":finish}]);
            if let Some(usage) = &self.usage {
                result["usage"] = usage.clone();
            }
            return Ok(result);
        }
        let result = self.terminal.clone().ok_or("missing Responses terminal")?;
        let output = result["output"]
            .as_array()
            .ok_or("invalid Responses output")?;
        let mut expected = BTreeMap::new();
        for (oi, item) in output.iter().enumerate() {
            if item["type"] == "message"
                && let Some(parts) = item["content"].as_array()
            {
                for (ci, part) in parts.iter().enumerate() {
                    if let Some(field) = match part["type"].as_str() {
                        Some("output_text") => Some("text"),
                        Some("refusal") => Some("refusal"),
                        _ => None,
                    } && let Some(text) = part[field].as_str()
                    {
                        expected.insert((oi, ci, field.to_owned()), text.to_owned());
                    }
                }
            }
        }
        if !self.response_text.is_empty() && expected != self.response_text {
            return Err("Responses terminal differs from streamed content");
        }
        if crate::inference_schema::json_serialized_len(&result).map_err(|_| "invalid output")?
            > TEXT_LIMIT
        {
            return Err("complete output limit exceeded");
        }
        Ok(result)
    }
}
fn index(v: &Value, field: &str) -> Result<usize, &'static str> {
    v[field]
        .as_u64()
        .filter(|x| *x < 1024)
        .map(|x| x as usize)
        .ok_or("unsupported output index")
}
fn event(out: &mut Vec<u8>, value: Value, responses: bool) -> Result<(), &'static str> {
    let mut writer = LimitedWriter {
        output: out,
        limit: EVENT_LIMIT,
    };
    if responses {
        writer
            .write_all(b"event: ")
            .map_err(|_| "filtered output limit exceeded")?;
        writer
            .write_all(value["type"].as_str().unwrap_or("error").as_bytes())
            .map_err(|_| "filtered output limit exceeded")?;
        writer
            .write_all(b"\n")
            .map_err(|_| "filtered output limit exceeded")?;
    }
    writer
        .write_all(b"data: ")
        .map_err(|_| "filtered output limit exceeded")?;
    serde_json::to_writer(&mut writer, &value).map_err(|_| "filtered output limit exceeded")?;
    writer
        .write_all(b"\n\n")
        .map_err(|_| "filtered output limit exceeded")?;
    Ok(())
}
pub(crate) fn withheld() -> Vec<u8> {
    b"data: {\"error\":{\"message\":\"Output withheld by the required output policy\",\"type\":\"guardrail_output_withheld\",\"code\":403}}\n\n".to_vec()
}
/// Validate delivery limits before its immutable output decision is recorded.
/// Reuse the same checked event builder used by actual delivery, so redaction
/// expansion cannot be recorded as deliverable when its replay would overflow.
pub(crate) fn validate_filtered_replay(
    value: &Value,
    responses: bool,
) -> Result<(), crate::guardrails::input::InspectionError> {
    replay(value.clone(), responses)
        .map(|_| ())
        .map_err(|reason| {
            if reason.contains("limit exceeded") {
                crate::guardrails::input::InspectionError::ResourceLimit
            } else {
                crate::guardrails::input::InspectionError::UnsupportedContent
            }
        })
}

pub(crate) fn replay(v: Value, responses: bool) -> Result<Vec<u8>, &'static str> {
    // Bound transformed JSON before creating repeated lifecycle frames. The
    // writer stops at the cap, including any regex replacement expansion.
    let mut transformed = Vec::new();
    serde_json::to_writer(
        &mut LimitedWriter {
            output: &mut transformed,
            limit: TEXT_LIMIT,
        },
        &v,
    )
    .map_err(|_| "filtered output limit exceeded")?;
    drop(transformed);
    let mut out = Vec::new();
    if !responses {
        let choice = &v["choices"][0];
        let mut base = v.clone();
        base.as_object_mut()
            .ok_or("invalid inspected output")?
            .remove("usage");
        base["object"] = json!("chat.completion.chunk");
        base["choices"] = json!([{"index":0,"delta":{"role":"assistant"},"finish_reason":null}]);
        event(&mut out, base.clone(), false)?;
        for field in ["content", "refusal", "reasoning", "reasoning_content"] {
            if let Some(text) = choice["message"][field].as_str() {
                let mut remaining = text;
                while !remaining.is_empty() {
                    let mut end = remaining.len().min(8192);
                    while !remaining.is_char_boundary(end) {
                        end -= 1;
                    }
                    let mut delta = json!({});
                    delta[field] = json!(&remaining[..end]);
                    base["choices"] = json!([{"index":0,"delta":delta,"finish_reason":null}]);
                    event(&mut out, base.clone(), false)?;
                    remaining = &remaining[end..];
                }
            }
        }
        if let Some(calls) = choice["message"]["tool_calls"].as_array() {
            for (idx, call) in calls.iter().enumerate() {
                let id = call.get("id").and_then(Value::as_str).unwrap_or("");
                let kind = call
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("function");
                let name = call
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let args = call
                    .pointer("/function/arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                base["choices"] = json!([{
                    "index": 0,
                    "delta": {
                        "tool_calls": [{
                            "index": idx,
                            "id": id,
                            "type": kind,
                            "function": {"name": name, "arguments": ""}
                        }]
                    },
                    "finish_reason": null
                }]);
                event(&mut out, base.clone(), false)?;
                let mut remaining = args;
                while !remaining.is_empty() {
                    let mut end = remaining.len().min(8192);
                    while !remaining.is_char_boundary(end) {
                        end -= 1;
                    }
                    base["choices"] = json!([{
                        "index": 0,
                        "delta": {
                            "tool_calls": [{
                                "index": idx,
                                "function": {"arguments": &remaining[..end]}
                            }]
                        },
                        "finish_reason": null
                    }]);
                    event(&mut out, base.clone(), false)?;
                    remaining = &remaining[end..];
                }
            }
        }
        base["choices"] = json!([{"index":0,"delta":{},"finish_reason":choice["finish_reason"]}]);
        event(&mut out, base.clone(), false)?;
        if let Some(usage) = v.get("usage") {
            base["choices"] = json!([]);
            base["usage"] = usage.clone();
            event(&mut out, base, false)?;
        }
        LimitedWriter {
            output: &mut out,
            limit: EVENT_LIMIT,
        }
        .write_all(b"data: [DONE]\n\n")
        .map_err(|_| "filtered output limit exceeded")?;
        return Ok(out);
    }
    let mut sequence = 0u64;
    let mut emit = |mut value: Value| {
        value["sequence_number"] = json!(sequence);
        sequence += 1;
        event(&mut out, value, true)
    };
    let mut initial = v.clone();
    initial["status"] = json!("in_progress");
    initial["output"] = json!([]);
    initial["usage"] = Value::Null;
    initial
        .as_object_mut()
        .ok_or("invalid inspected response")?
        .remove("output_text");
    emit(json!({"type":"response.created","response":initial.clone()}))?;
    emit(json!({"type":"response.in_progress","response":initial}))?;
    for (oi, item) in v["output"]
        .as_array()
        .ok_or("invalid inspected output")?
        .iter()
        .enumerate()
    {
        let item_type = item["type"].as_str().unwrap_or("");
        let id = item.get("id").and_then(Value::as_str).unwrap_or("item_0");
        match item_type {
            "message" => {
                let mut added = item.clone();
                added["status"] = json!("in_progress");
                added["content"] = json!([]);
                emit(json!({"type":"response.output_item.added","output_index":oi,"item":added}))?;
                if let Some(parts) = item["content"].as_array() {
                    for (ci, part) in parts.iter().enumerate() {
                        let (field, kind) = match part["type"].as_str() {
                            Some("output_text") => ("text", "output_text"),
                            Some("refusal") => ("refusal", "refusal"),
                            _ => continue,
                        };
                        let text = part[field].as_str().unwrap_or("");
                        let mut added = part.clone();
                        added[field] = json!("");
                        emit(
                            json!({"type":"response.content_part.added","item_id":id,"output_index":oi,"content_index":ci,"part":added}),
                        )?;
                        emit(
                            json!({"type":format!("response.{kind}.delta"),"item_id":id,"output_index":oi,"content_index":ci,"delta":text}),
                        )?;
                        let mut done = json!({"type":format!("response.{kind}.done"),"item_id":id,"output_index":oi,"content_index":ci});
                        done[field] = json!(text);
                        emit(done)?;
                        emit(
                            json!({"type":"response.content_part.done","item_id":id,"output_index":oi,"content_index":ci,"part":part}),
                        )?;
                    }
                }
                emit(json!({"type":"response.output_item.done","output_index":oi,"item":item}))?;
            }
            "function_call" => {
                let args = item.get("arguments").and_then(Value::as_str).unwrap_or("");
                let mut added = item.clone();
                added["status"] = json!("in_progress");
                added["arguments"] = json!("");
                emit(json!({"type":"response.output_item.added","output_index":oi,"item":added}))?;
                if !args.is_empty() {
                    emit(
                        json!({"type":"response.function_call_arguments.delta","item_id":id,"output_index":oi,"delta":args}),
                    )?;
                }
                emit(
                    json!({"type":"response.function_call_arguments.done","item_id":id,"output_index":oi,"arguments":args}),
                )?;
                emit(json!({"type":"response.output_item.done","output_index":oi,"item":item}))?;
            }
            _ => {
                emit(json!({"type":"response.output_item.added","output_index":oi,"item":item}))?;
                emit(json!({"type":"response.output_item.done","output_index":oi,"item":item}))?;
            }
        }
    }
    let terminal = if v["status"] == "completed" {
        "response.completed"
    } else {
        "response.incomplete"
    };
    emit(json!({"type":terminal,"response":v}))?;
    Ok(out)
}
