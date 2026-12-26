#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

//! Native Google Gemini GenerateContent & StreamGenerateContent projection,
//! schema/tool validation, and bounded accounting.
use super::{
    PendingStreamAttempt, StreamAttempt, StreamCompletion, observe_completion_id_slot,
    output_policy, persist_stream_failure,
};
use axum::body::{Body, Bytes};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_CHUNK_BYTES: usize = crate::customer_response::MAX_STRUCTURED_RESPONSE_BYTES;
const MAX_BUFFERED_STREAM_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOKEN_VALUE: u64 = 9_007_199_254_740_991;

#[derive(Clone, Default)]
pub struct GenerateContentOutputValidator {
    pub tools: BTreeMap<String, Option<Arc<jsonschema::Validator>>>,
    pub allowed_tools: Option<BTreeSet<String>>,
    pub require_tool_call: bool,
    pub forbid_tool_call: bool,
    pub json_mode: bool,
    pub(crate) google_proto_usage: bool,
}

pub(crate) struct UsageSnapshot {
    pub usage: Option<(u64, u64)>,
    pub token_categories: Option<niu_storage::RequestTokenCategories>,
    pub modality_details: Vec<niu_storage::ModalityTokenDetail>,
}

fn token_u64(usage: &Value, key: &str) -> Option<u64> {
    usage
        .get(key)?
        .as_u64()
        .filter(|value| *value <= MAX_TOKEN_VALUE)
}

fn optional_token_u64(usage: &Value, key: &str) -> Option<u64> {
    match usage.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(value) => value.as_u64().filter(|n| *n <= MAX_TOKEN_VALUE),
    }
}

pub(crate) fn parse_usage_metadata(usage_meta: &Value, google_proto_usage: bool) -> UsageSnapshot {
    let usage = (|| {
        let prompt = token_u64(usage_meta, "promptTokenCount")?;
        let tool_use = optional_token_u64(usage_meta, "toolUsePromptTokenCount")?;
        let input = prompt.checked_add(tool_use)?;
        let candidates = optional_token_u64(usage_meta, "candidatesTokenCount")?;
        let total = token_u64(usage_meta, "totalTokenCount")?;
        let output = total.checked_sub(input).filter(|n| *n >= candidates)?;
        Some((input, output))
    })();

    let token_categories = usage.and_then(|(input, output)| {
        // Google's native UsageMetadata declares cached_content_token_count
        // as a proto3 int32 without presence. Its default is omitted on the wire.
        // Proxies, malformed counters and contradictory details stay unknown.
        let omitted_zero = google_proto_usage
            && usage_meta.get("cachedContentTokenCount").is_none()
            && usage_meta.get("cached_content_token_count").is_none()
            && usage_meta.get("cache_tokens_details").is_none()
            && usage_meta
                .get("cacheTokensDetails")
                .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty));
        let cached = token_u64(usage_meta, "cachedContentTokenCount")
            .or_else(|| omitted_zero.then_some(0))
            .filter(|n| *n <= input)
            .map(|n| n as i64);
        let reasoning = token_u64(usage_meta, "thoughtsTokenCount")
            .filter(|n| *n <= output)
            .map(|n| n as i64);
        (cached.is_some() || reasoning.is_some()).then_some(niu_storage::RequestTokenCategories {
            cached_input_tokens: cached,
            cache_write_input_tokens: None,
            reasoning_output_tokens: reasoning,
        })
    });

    let modality_details = parse_modality_details(usage_meta);

    UsageSnapshot {
        usage,
        token_categories,
        modality_details,
    }
}

/// Extract per-modality token counts from Gemini `usageMetadata.promptTokensDetails`,
/// `cacheTokensDetails`, and `candidatesTokensDetails` so TEXT/IMAGE/VIDEO vs AUDIO
/// rates and distinct cached-read rates are never collapsed into a single summary count.
fn parse_modality_details(usage_meta: &Value) -> Vec<niu_storage::ModalityTokenDetail> {
    let mut by_modality: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    let normalize_modality = |raw: &str| -> String {
        match raw.trim().to_ascii_uppercase().as_str() {
            "TEXT" => "TEXT".to_owned(),
            "IMAGE" => "IMAGE".to_owned(),
            "VIDEO" => "VIDEO".to_owned(),
            "AUDIO" => "AUDIO".to_owned(),
            "DOCUMENT" => "DOCUMENT".to_owned(),
            _ => "OTHER".to_owned(),
        }
    };
    let read_array = |field: &str, slot: usize, map: &mut BTreeMap<String, (i64, i64, i64)>| {
        let Some(items) = usage_meta.get(field).and_then(Value::as_array) else {
            return;
        };
        for item in items {
            let Some(raw_mod) = item.get("modality").and_then(Value::as_str) else {
                continue;
            };
            let Some(count) = item
                .get("tokenCount")
                .and_then(Value::as_u64)
                .filter(|v| *v <= MAX_TOKEN_VALUE)
                .and_then(|v| i64::try_from(v).ok())
            else {
                continue;
            };
            let entry = map.entry(normalize_modality(raw_mod)).or_insert((0, 0, 0));
            match slot {
                0 => entry.0 = entry.0.saturating_add(count),
                1 => entry.1 = entry.1.saturating_add(count),
                2 => entry.2 = entry.2.saturating_add(count),
                _ => {}
            }
        }
    };
    read_array("promptTokensDetails", 0, &mut by_modality);
    read_array("cacheTokensDetails", 1, &mut by_modality);
    read_array("candidatesTokensDetails", 2, &mut by_modality);

    by_modality
        .into_iter()
        .filter_map(|(modality, (input, cached, output))| {
            // If cached exceeds reported prompt modality tokens (e.g. only cacheTokensDetails present),
            // clamp input to at least cached so the subset invariant holds cleanly.
            let effective_input = input.max(cached);
            (effective_input > 0 || cached > 0 || output > 0).then_some(
                niu_storage::ModalityTokenDetail {
                    modality,
                    input_tokens: effective_input,
                    cached_input_tokens: cached,
                    output_tokens: output,
                },
            )
        })
        .collect()
}

fn candidate_has_function_call(candidate: &Value) -> bool {
    candidate
        .pointer("/content/parts")
        .and_then(Value::as_array)
        .is_some_and(|parts| {
            parts.iter().any(|part| {
                part.get("functionCall")
                    .is_some_and(|call| call.is_object())
            })
        })
}

pub(crate) fn map_finish_reason(
    raw: &str,
    saw_function_call: bool,
) -> Option<niu_storage::RequestFinishReason> {
    if raw.is_empty() {
        return None;
    }
    match raw {
        "MAX_TOKENS" => Some(niu_storage::RequestFinishReason::Length),
        "SAFETY"
        | "RECITATION"
        | "BLOCKLIST"
        | "PROHIBITED_CONTENT"
        | "SPII"
        | "IMAGE_SAFETY"
        | "IMAGE_PROHIBITED_CONTENT"
        | "IMAGE_RECITATION" => Some(niu_storage::RequestFinishReason::ContentFilter),
        _ => Some(if saw_function_call {
            niu_storage::RequestFinishReason::ToolCalls
        } else {
            niu_storage::RequestFinishReason::Stop
        }),
    }
}

pub(crate) struct BufferedProjection {
    pub valid: bool,
    pub sanitized: Value,
    pub usage: Option<(u64, u64)>,
    pub token_categories: Option<niu_storage::RequestTokenCategories>,
    pub modality_details: Vec<niu_storage::ModalityTokenDetail>,
    pub provider_model: Option<String>,
    pub finish_reasons: Option<Vec<niu_storage::RequestChoiceFinish>>,
}

pub(crate) fn sanitize_buffered_response(
    value: &Value,
    public_model: &str,
    validator: &GenerateContentOutputValidator,
) -> BufferedProjection {
    let usage_snapshot =
        parse_usage_metadata(&value["usageMetadata"], validator.google_proto_usage);
    let provider_model = value["modelVersion"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
        .map(str::to_owned);

    let projected = (|| -> Option<(Value, Option<Vec<niu_storage::RequestChoiceFinish>>)> {
        let obj = value.as_object()?;
        if obj.get("error").is_some_and(|e| !e.is_null()) {
            return None;
        }
        let has_envelope = obj.get("candidates").is_some_and(Value::is_array)
            || obj.get("promptFeedback").is_some_and(Value::is_object);
        if !has_envelope {
            return None;
        }
        let mut finish_reasons = Vec::new();
        if let Some(candidates) = obj.get("candidates").and_then(Value::as_array) {
            for (fallback_idx, candidate) in candidates.iter().enumerate() {
                let index = candidate
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or_else(|| u32::try_from(fallback_idx).unwrap_or(0));
                if let Some(raw_finish) = candidate.get("finishReason").and_then(Value::as_str)
                    && let Some(reason) =
                        map_finish_reason(raw_finish, candidate_has_function_call(candidate))
                {
                    finish_reasons.push(niu_storage::RequestChoiceFinish { index, reason });
                }
            }
        }
        let mut sanitized = value.clone();
        crate::customer_response::sanitize(&mut sanitized);
        if let Some(map) = sanitized.as_object_mut() {
            map.insert("modelVersion".into(), json!(public_model));
        }
        let finish_reasons = (!finish_reasons.is_empty()).then_some(finish_reasons);
        Some((sanitized, finish_reasons))
    })();

    match projected {
        Some((sanitized, finish_reasons)) => BufferedProjection {
            valid: true,
            sanitized,
            usage: usage_snapshot.usage,
            token_categories: usage_snapshot.token_categories,
            modality_details: usage_snapshot.modality_details,
            provider_model,
            finish_reasons,
        },
        None => BufferedProjection {
            valid: false,
            sanitized: Value::Null,
            usage: usage_snapshot.usage,
            token_categories: usage_snapshot.token_categories,
            modality_details: usage_snapshot.modality_details,
            provider_model,
            finish_reasons: None,
        },
    }
}

#[derive(PartialEq, Eq)]
enum JsonArrayState {
    BeforeOpen,
    ExpectObjectOrClose,
    ExpectObject,
    InObject,
    ExpectCommaOrClose,
    Closed,
}

struct JsonArrayScanner {
    state: JsonArrayState,
    started: bool,
    emitted_any: bool,
    buffer: Vec<u8>,
    depth: usize,
    in_string: bool,
    escape: bool,
    bom_skip: usize,
}

impl Default for JsonArrayScanner {
    fn default() -> Self {
        Self {
            state: JsonArrayState::BeforeOpen,
            started: false,
            emitted_any: false,
            buffer: Vec::new(),
            depth: 0,
            in_string: false,
            escape: false,
            bom_skip: 0,
        }
    }
}

impl JsonArrayScanner {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Value>, &'static str> {
        let mut chunks = Vec::new();
        for &byte in bytes {
            if !self.started {
                if self.bom_skip == 0 && byte == 0xef {
                    self.bom_skip = 1;
                    continue;
                }
                if self.bom_skip == 1 && byte == 0xbb {
                    self.bom_skip = 2;
                    continue;
                }
                if self.bom_skip == 2 && byte == 0xbf {
                    self.bom_skip = 0;
                    self.started = true;
                    continue;
                }
                if self.bom_skip != 0 {
                    return Err("Invalid UTF-8 BOM in GenerateContent stream");
                }
                self.started = true;
            }
            match self.state {
                JsonArrayState::BeforeOpen => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte == b'[' {
                        self.state = JsonArrayState::ExpectObjectOrClose;
                    } else {
                        return Err("Expected JSON array opening in GenerateContent stream");
                    }
                }
                JsonArrayState::ExpectObjectOrClose => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte == b']' && !self.emitted_any {
                        return Err("Empty GenerateContent JSON array stream");
                    } else if byte == b'{' {
                        self.buffer.clear();
                        self.buffer.push(b'{');
                        self.depth = 1;
                        self.in_string = false;
                        self.escape = false;
                        self.state = JsonArrayState::InObject;
                    } else {
                        return Err("Expected JSON object in GenerateContent stream");
                    }
                }
                JsonArrayState::ExpectObject => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte == b'{' {
                        self.buffer.clear();
                        self.buffer.push(b'{');
                        self.depth = 1;
                        self.in_string = false;
                        self.escape = false;
                        self.state = JsonArrayState::InObject;
                    } else {
                        return Err("Expected JSON object after comma in GenerateContent stream");
                    }
                }
                JsonArrayState::InObject => {
                    if self.buffer.len() >= MAX_CHUNK_BYTES {
                        return Err("GenerateContent JSON stream object exceeds inspection limit");
                    }
                    self.buffer.push(byte);
                    if self.in_string {
                        if self.escape {
                            self.escape = false;
                        } else if byte == b'\\' {
                            self.escape = true;
                        } else if byte == b'"' {
                            self.in_string = false;
                        }
                    } else {
                        match byte {
                            b'"' => self.in_string = true,
                            b'{' => self.depth = self.depth.saturating_add(1),
                            b'}' => {
                                self.depth = self.depth.saturating_sub(1);
                                if self.depth == 0 {
                                    let parsed: Value = serde_json::from_slice(&self.buffer)
                                        .map_err(|_| "Invalid GenerateContent JSON chunk")?;
                                    self.buffer.clear();
                                    self.emitted_any = true;
                                    self.state = JsonArrayState::ExpectCommaOrClose;
                                    chunks.push(parsed);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                JsonArrayState::ExpectCommaOrClose => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    match byte {
                        b',' => self.state = JsonArrayState::ExpectObject,
                        b']' => self.state = JsonArrayState::Closed,
                        _ => return Err("Invalid delimiter in GenerateContent JSON stream"),
                    }
                }
                JsonArrayState::Closed => {
                    if !byte.is_ascii_whitespace() {
                        return Err("Trailing data after GenerateContent JSON array");
                    }
                }
            }
        }
        Ok(chunks)
    }
}

#[derive(Default)]
struct SseScanner {
    line: Vec<u8>,
    data: Vec<u8>,
    event: Option<String>,
    event_bytes: usize,
    skip_lf: bool,
    first_line: bool,
    started: bool,
}

impl SseScanner {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Value>, &'static str> {
        let mut chunks = Vec::new();
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            if !self.started {
                self.started = true;
                self.first_line = true;
            }
            self.event_bytes += 1;
            if self.event_bytes > MAX_CHUNK_BYTES {
                return Err("GenerateContent SSE event exceeds inspection limit");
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
            let line = std::str::from_utf8(raw).map_err(|_| "Invalid GenerateContent UTF-8")?;
            if line.is_empty() {
                self.event_bytes = 0;
                if self.event.as_deref() == Some("error") {
                    return Err("Upstream GenerateContent returned an SSE error event");
                }
                if !self.data.is_empty() {
                    let parsed: Value = serde_json::from_slice(&self.data)
                        .map_err(|_| "Invalid GenerateContent SSE JSON")?;
                    chunks.push(parsed);
                    self.data.clear();
                }
                self.event = None;
            } else if let Some(data) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data
                    .extend_from_slice(data.strip_prefix(' ').unwrap_or(data).as_bytes());
            } else if let Some(event) = line.strip_prefix("event:") {
                self.event = Some(event.trim().to_owned());
            }
        }
        Ok(chunks)
    }

    fn finish_eof(&mut self) -> Result<Option<Value>, &'static str> {
        if !self.line.is_empty() {
            let extra = self.feed(b"\n\n")?;
            return Ok(extra.into_iter().next());
        }
        if !self.data.is_empty() {
            let parsed: Value = serde_json::from_slice(&self.data)
                .map_err(|_| "Invalid trailing GenerateContent SSE JSON")?;
            self.data.clear();
            return Ok(Some(parsed));
        }
        Ok(None)
    }
}

struct GenerateContentStreamState {
    google_proto_usage: bool,
    public_model: String,
    sse: bool,
    sse_scanner: SseScanner,
    json_scanner: JsonArrayScanner,
    opened_json_array: bool,
    saw_function_call: bool,
    finish_reason: Option<niu_storage::RequestFinishReason>,
    usage: Option<(u64, u64)>,
    token_categories: Option<niu_storage::RequestTokenCategories>,
    modality_details: Vec<niu_storage::ModalityTokenDetail>,
    provider_model: Option<String>,
    response_id: Option<String>,
    conflicting_response_id: bool,
    has_output: bool,
    buffered_chunks: Option<Vec<Value>>,
    buffered_bytes: usize,
    buffer_overflow: bool,
}

impl GenerateContentStreamState {
    fn new(public_model: String, sse: bool, buffer_for_policy: bool) -> Self {
        Self {
            public_model,
            sse,
            google_proto_usage: false,
            sse_scanner: SseScanner::default(),
            json_scanner: JsonArrayScanner::default(),
            opened_json_array: false,
            saw_function_call: false,
            finish_reason: None,
            usage: None,
            token_categories: None,
            modality_details: Vec::new(),
            provider_model: None,
            response_id: None,
            conflicting_response_id: false,
            has_output: false,
            buffered_chunks: buffer_for_policy.then(Vec::new),
            buffered_bytes: 0,
            buffer_overflow: false,
        }
    }

    fn observe_chunk(&mut self, value: Value) -> Result<Value, &'static str> {
        if !value.is_object() {
            return Err("Invalid GenerateContent stream chunk");
        }
        if value.get("error").is_some_and(|e| !e.is_null()) {
            return Err("Upstream GenerateContent stream reported an error");
        }
        if let Some(model) = value
            .get("modelVersion")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control))
        {
            self.provider_model = Some(model.to_owned());
        }
        observe_completion_id_slot(
            &mut self.response_id,
            &mut self.conflicting_response_id,
            value.get("responseId").and_then(Value::as_str),
        );

        if let Some(candidates) = value.get("candidates").and_then(Value::as_array) {
            for candidate in candidates {
                if let Some(parts) = candidate
                    .pointer("/content/parts")
                    .and_then(Value::as_array)
                    && !parts.is_empty()
                {
                    self.has_output = true;
                    if candidate_has_function_call(candidate) {
                        self.saw_function_call = true;
                    }
                }
                if let Some(raw_finish) = candidate.get("finishReason").and_then(Value::as_str)
                    && let Some(mapped) = map_finish_reason(raw_finish, self.saw_function_call)
                {
                    self.finish_reason = Some(mapped);
                }
            }
        }

        if let Some(usage_meta) = value.get("usageMetadata").filter(|v| !v.is_null()) {
            // An earlier explicit counter or cache breakdown rules out using
            // an omitted default on a later streaming snapshot.
            if usage_meta.get("cachedContentTokenCount").is_some()
                || usage_meta.get("cacheTokensDetails").is_some()
            {
                self.google_proto_usage = false;
            }
            let snapshot = parse_usage_metadata(usage_meta, self.google_proto_usage);
            if snapshot.usage.is_some() {
                self.usage = snapshot.usage;
                self.token_categories = snapshot.token_categories;
                if !snapshot.modality_details.is_empty() {
                    self.modality_details = snapshot.modality_details;
                }
            }
        }

        let mut sanitized = value;
        crate::customer_response::sanitize(&mut sanitized);
        if let Some(map) = sanitized.as_object_mut() {
            map.insert("modelVersion".into(), json!(self.public_model));
        }

        if let Some(chunks) = self.buffered_chunks.as_mut()
            && !self.buffer_overflow
        {
            let chunk_size = serde_json::to_vec(&sanitized)
                .map(|v| v.len())
                .unwrap_or(MAX_BUFFERED_STREAM_BYTES);
            if self.buffered_bytes.saturating_add(chunk_size) > MAX_BUFFERED_STREAM_BYTES {
                self.buffer_overflow = true;
                chunks.clear();
            } else {
                self.buffered_bytes = self.buffered_bytes.saturating_add(chunk_size);
                chunks.push(sanitized.clone());
            }
        }

        Ok(sanitized)
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        let raw_chunks = if self.sse {
            self.sse_scanner.feed(bytes)?
        } else {
            self.json_scanner.feed(bytes)?
        };
        let mut out = Vec::new();
        for chunk in raw_chunks {
            let safe = self.observe_chunk(chunk)?;
            if self.buffered_chunks.is_none() {
                if self.sse {
                    out.extend_from_slice(format!("data: {safe}\n\n").as_bytes());
                } else {
                    if !self.opened_json_array {
                        out.push(b'[');
                        self.opened_json_array = true;
                    } else {
                        out.push(b',');
                    }
                    out.extend_from_slice(&serde_json::to_vec(&safe).map_err(|_| "Encode error")?);
                }
            }
        }
        Ok(out)
    }

    fn finish_eof(&mut self) -> Result<Vec<u8>, &'static str> {
        let mut out = Vec::new();
        if self.sse {
            if let Some(chunk) = self.sse_scanner.finish_eof()? {
                let safe = self.observe_chunk(chunk)?;
                if self.buffered_chunks.is_none() {
                    out.extend_from_slice(format!("data: {safe}\n\n").as_bytes());
                }
            }
        } else if self.json_scanner.state != JsonArrayState::Closed {
            return Err("GenerateContent JSON stream truncated before closing bracket");
        }
        if self.finish_reason.is_none() && self.usage.is_none() && !self.has_output {
            return Err("GenerateContent stream ended without a terminal response");
        }
        if self.buffered_chunks.is_none() && !self.sse && self.opened_json_array {
            out.push(b']');
        }
        Ok(out)
    }

    fn take_assembled_response(
        &mut self,
    ) -> Result<Value, crate::guardrails::input::InspectionError> {
        if self.buffer_overflow {
            return Err(crate::guardrails::input::InspectionError::ResourceLimit);
        }
        let chunks = self.buffered_chunks.take().unwrap_or_default();
        if chunks.is_empty() {
            return Err(crate::guardrails::input::InspectionError::UnsupportedContent);
        }
        let mut merged_parts: Vec<Value> = Vec::new();
        let mut last_candidate = serde_json::Map::new();
        let mut last_chunk = serde_json::Map::new();
        for chunk in chunks {
            if let Some(obj) = chunk.as_object() {
                for (k, v) in obj {
                    if k != "candidates" {
                        last_chunk.insert(k.clone(), v.clone());
                    }
                }
                if let Some(candidate) = obj
                    .get("candidates")
                    .and_then(Value::as_array)
                    .and_then(|c| c.first())
                    .and_then(Value::as_object)
                {
                    for (k, v) in candidate {
                        if k != "content" {
                            last_candidate.insert(k.clone(), v.clone());
                        }
                    }
                    if let Some(parts) = candidate
                        .get("content")
                        .and_then(|c| c.get("parts"))
                        .and_then(Value::as_array)
                    {
                        merged_parts.extend(parts.iter().cloned());
                    }
                }
            }
        }
        last_candidate
            .entry("index".to_owned())
            .or_insert_with(|| json!(0));
        last_candidate.insert(
            "content".to_owned(),
            json!({ "role": "model", "parts": merged_parts }),
        );
        last_chunk.insert(
            "candidates".to_owned(),
            Value::Array(vec![Value::Object(last_candidate)]),
        );
        last_chunk.insert("modelVersion".to_owned(), json!(self.public_model));
        Ok(Value::Object(last_chunk))
    }

    fn completion_id(&self) -> Option<&str> {
        if self.conflicting_response_id {
            None
        } else {
            self.response_id.as_deref()
        }
    }

    fn completion(&self, invalid_output: bool) -> StreamCompletion {
        StreamCompletion {
            usage: self.usage,
            provider_model: self.provider_model.clone(),
            completion_id: self.completion_id().map(str::to_owned),
            token_categories: self.token_categories,
            modality_details: self.modality_details.clone(),
            finish_reasons: self
                .finish_reason
                .map(|reason| vec![niu_storage::RequestChoiceFinish { index: 0, reason }]),
            invalid_output,
        }
    }
}

pub fn tracked_generate_content_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    validator: GenerateContentOutputValidator,
    sse: bool,
    output_policy: Option<output_policy::BufferedOutputPolicy>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    if let Some(policy) = output_policy {
        return buffered_generate_content_body(
            upstream,
            attempt,
            public_model,
            sse,
            policy,
            validator.google_proto_usage,
        );
    }
    let mut projection = GenerateContentStreamState::new(public_model, sse, false);
    projection.google_proto_usage = validator.google_proto_usage;
    let state = (
        Box::pin(upstream),
        projection,
        PendingStreamAttempt::new(attempt),
        false,
        crate::request_timings::current(),
    );
    Body::from_stream(futures_util::stream::unfold(
        state,
        |(mut upstream, mut state, mut attempt, stopped, timing)| async move {
            if stopped {
                return None;
            }
            loop {
                match upstream.next().await {
                    Some(Ok(bytes)) => match state.feed(&bytes) {
                        Ok(out) => {
                            attempt.sync_completion_id(
                                state.completion_id(),
                                state.conflicting_response_id,
                            );
                            attempt.record_partial_usage(state.completion(false));
                            if state.has_output
                                && let Some(timing) = &timing
                            {
                                timing.output();
                            }
                            if out.is_empty() {
                                continue;
                            }
                            return Some((
                                Ok::<_, std::io::Error>(Bytes::from(out)),
                                (upstream, state, attempt, false, timing),
                            ));
                        }
                        Err(reason) => {
                            attempt.sync_completion_id(
                                state.completion_id(),
                                state.conflicting_response_id,
                            );
                            if let Some((context, cid)) = attempt.take_for_failure() {
                                persist_stream_failure(
                                    context,
                                    niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                    cid,
                                )
                                .await;
                            }
                            return if state.sse {
                                let err_event = json!({"error":{"code":502,"status":"INTERNAL","message":reason}});
                                Some((
                                    Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n"))),
                                    (upstream, state, attempt, true, timing),
                                ))
                            } else {
                                Some((
                                    Err(std::io::Error::other(reason)),
                                    (upstream, state, attempt, true, timing),
                                ))
                            };
                        }
                    },
                    Some(Err(error)) => {
                        let kind = if error.is_timeout() {
                            niu_storage::RequestFailureKind::UpstreamTimeout
                        } else {
                            niu_storage::RequestFailureKind::UpstreamTransportError
                        };
                        if let Some((context, cid)) = attempt.take_for_failure() {
                            persist_stream_failure(context, kind, cid).await;
                        }
                        return if state.sse {
                            let err_event = json!({"error":{"code":502,"status":"INTERNAL","message":"Upstream GenerateContent stream interrupted"}});
                            Some((
                                Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n"))),
                                (upstream, state, attempt, true, timing),
                            ))
                        } else {
                            Some((
                                Err(std::io::Error::other("upstream stream interrupted")),
                                (upstream, state, attempt, true, timing),
                            ))
                        };
                    }
                    None => match state.finish_eof() {
                        Ok(tail) => {
                            if state.has_output
                                && let Some(timing) = &timing
                            {
                                timing.output();
                            }
                            if let Some(context) = attempt.take() {
                                context.complete(state.completion(false)).await;
                            }
                            if tail.is_empty() {
                                return None;
                            }
                            return Some((
                                Ok(Bytes::from(tail)),
                                (upstream, state, attempt, true, timing),
                            ));
                        }
                        Err(reason) => {
                            attempt.sync_completion_id(
                                state.completion_id(),
                                state.conflicting_response_id,
                            );
                            if let Some((context, cid)) = attempt.take_for_failure() {
                                persist_stream_failure(
                                    context,
                                    niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                    cid,
                                )
                                .await;
                            }
                            return if state.sse {
                                let err_event = json!({"error":{"code":502,"status":"INTERNAL","message":reason}});
                                Some((
                                    Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n"))),
                                    (upstream, state, attempt, true, timing),
                                ))
                            } else {
                                Some((
                                    Err(std::io::Error::other(reason)),
                                    (upstream, state, attempt, true, timing),
                                ))
                            };
                        }
                    },
                }
            }
        },
    ))
}

fn buffered_generate_content_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    sse: bool,
    policy: output_policy::BufferedOutputPolicy,
    google_proto_usage: bool,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let timing = crate::request_timings::current();
    Body::from_stream(futures_util::stream::once(async move {
        let mut upstream = Box::pin(upstream);
        let mut state = GenerateContentStreamState::new(public_model, sse, true);
        state.google_proto_usage = google_proto_usage;
        let mut attempt = PendingStreamAttempt::new(attempt);
        let _slot = &policy.slot;

        while let Some(chunk) = upstream.next().await {
            match chunk {
                Ok(bytes) => {
                    if let Err(reason) = state.feed(&bytes) {
                        attempt.sync_completion_id(
                            state.completion_id(),
                            state.conflicting_response_id,
                        );
                        if let Some((context, cid)) = attempt.take_for_failure() {
                            persist_stream_failure(
                                context,
                                niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                                cid,
                            )
                            .await;
                        }
                        return if sse {
                            let err_event =
                                json!({"error":{"code":502,"status":"INTERNAL","message":reason}});
                            Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n")))
                        } else {
                            Err(std::io::Error::other(reason))
                        };
                    }
                    attempt
                        .sync_completion_id(state.completion_id(), state.conflicting_response_id);
                    attempt.record_partial_usage(state.completion(false));
                    if state.has_output
                        && let Some(timing) = &timing
                    {
                        timing.output();
                    }
                }
                Err(error) => {
                    let kind = if error.is_timeout() {
                        niu_storage::RequestFailureKind::UpstreamTimeout
                    } else {
                        niu_storage::RequestFailureKind::UpstreamTransportError
                    };
                    if let Some((context, cid)) = attempt.take_for_failure() {
                        persist_stream_failure(context, kind, cid).await;
                    }
                    return if sse {
                        let err_event = json!({"error":{"code":502,"status":"INTERNAL","message":"Upstream GenerateContent stream interrupted"}});
                        Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n")))
                    } else {
                        Err(std::io::Error::other("upstream stream interrupted"))
                    };
                }
            }
        }

        if let Err(reason) = state.finish_eof() {
            attempt.sync_completion_id(state.completion_id(), state.conflicting_response_id);
            if let Some((context, cid)) = attempt.take_for_failure() {
                persist_stream_failure(
                    context,
                    niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                    cid,
                )
                .await;
            }
            return if sse {
                let err_event = json!({"error":{"code":502,"status":"INTERNAL","message":reason}});
                Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n")))
            } else {
                Err(std::io::Error::other(reason))
            };
        }

        let assembled = state.take_assembled_response();
        if let Some(context) = attempt.take() {
            context.complete(state.completion(false)).await;
        }
        match (policy.inspect)(assembled).await {
            Ok(filtered) => {
                if sse {
                    Ok(Bytes::from(format!("data: {filtered}\n\n")))
                } else {
                    match serde_json::to_vec(&Value::Array(vec![filtered])) {
                        Ok(bytes) => Ok(Bytes::from(bytes)),
                        Err(_) => Err(std::io::Error::other("Encode error")),
                    }
                }
            }
            Err(()) => {
                let err_event = json!({"error":{"code":403,"status":"PERMISSION_DENIED","message":"Output withheld by workspace guardrail policy"}});
                if sse {
                    Ok(Bytes::from(format!("event: error\ndata: {err_event}\n\n")))
                } else {
                    Err(std::io::Error::other(
                        "Output withheld by workspace guardrail policy",
                    ))
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_cache_defaults_only_for_native_google_usage() {
        let mut meta = json!({"promptTokenCount":46,"totalTokenCount":121,"thoughtsTokenCount":73});
        let cached = |v: &Value, native| {
            parse_usage_metadata(v, native)
                .token_categories
                .and_then(|t| t.cached_input_tokens)
        };
        assert_eq!(cached(&meta, true), Some(0));
        assert_eq!(cached(&meta, false), None);
        meta["cacheTokensDetails"] = json!([{"modality":"TEXT","tokenCount":2}]);
        assert_eq!(cached(&meta, true), None);
        for bad in [Value::Null, json!(-1), json!(47), json!("1")] {
            meta["cachedContentTokenCount"] = bad;
            assert_eq!(cached(&meta, true), None);
        }
        meta["cachedContentTokenCount"] = json!(2);
        assert_eq!(cached(&meta, true), Some(2));
    }

    #[test]
    fn json_array_and_sse_streaming_account_tool_use_prompt_tokens() {
        let mut state = GenerateContentStreamState::new("gemini-2.5-flash".into(), false, false);
        let payload = json!([
            {
                "candidates": [{
                    "index": 0,
                    "content": {
                        "role": "model",
                        "parts": [
                            {"text": "thinking...", "thought": true, "thoughtSignature": "sig-1"},
                            {"functionCall": {"name": "lookup", "args": {"q": "niu"}}, "thoughtSignature": "sig-2"}
                        ]
                    },
                    "finishReason": "STOP"
                }],
                "usageMetadata": {
                    "promptTokenCount": 10,
                    "toolUsePromptTokenCount": 6,
                    "candidatesTokenCount": 4,
                    "thoughtsTokenCount": 2,
                    "totalTokenCount": 22
                },
                "modelVersion": "gemini-2.5-flash-001"
            }
        ]);
        let mut out = state.feed(payload.to_string().as_bytes()).unwrap();
        let tail = state.finish_eof().unwrap();
        out.extend_from_slice(&tail);
        let parsed: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(parsed[0]["modelVersion"], "gemini-2.5-flash");
        assert_eq!(
            parsed[0]["candidates"][0]["content"]["parts"][1]["thoughtSignature"],
            "sig-2"
        );
        let completion = state.completion(false);
        assert_eq!(completion.usage, Some((16, 6)));
        assert_eq!(
            completion.token_categories.unwrap().reasoning_output_tokens,
            Some(2)
        );
        assert_eq!(
            completion.finish_reasons.unwrap()[0].reason,
            niu_storage::RequestFinishReason::ToolCalls
        );

        let mut sse_state = GenerateContentStreamState::new("gemini-2.5-flash".into(), true, false);
        let sse_wire = format!("data: {}\n\n", payload[0]);
        let sse_out = sse_state.feed(sse_wire.as_bytes()).unwrap();
        let _ = sse_state.finish_eof().unwrap();
        assert!(String::from_utf8(sse_out).unwrap().contains("sig-2"));
    }

    #[test]
    fn streaming_preserves_large_chunks_and_newer_part_types() {
        let mut state = GenerateContentStreamState::new("gemini-2.5-pro".into(), false, false);
        let big_code = "x".repeat(400_000);
        let payload = json!([
            {
                "candidates": [{
                    "index": 0,
                    "content": {
                        "role": "model",
                        "parts": [
                            {"executableCode": {"language": "PYTHON", "code": big_code}},
                            {"inlineData": {"mimeType": "image/png", "data": "AAAA"}}
                        ]
                    },
                    "finishReason": "MALFORMED_FUNCTION_CALL"
                }],
                "usageMetadata": {
                    "promptTokenCount": 12,
                    "candidatesTokenCount": 20,
                    "totalTokenCount": 32
                },
                "modelVersion": "gemini-2.5-pro-exp"
            }
        ]);
        let mut out = state.feed(payload.to_string().as_bytes()).unwrap();
        let tail = state.finish_eof().unwrap();
        out.extend_from_slice(&tail);
        let parsed: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            parsed[0]["candidates"][0]["content"]["parts"][0]["executableCode"]["language"],
            "PYTHON"
        );
        assert_eq!(
            parsed[0]["candidates"][0]["content"]["parts"][1]["inlineData"]["mimeType"],
            "image/png"
        );
        assert_eq!(
            parsed[0]["candidates"][0]["finishReason"],
            "MALFORMED_FUNCTION_CALL"
        );
    }

    #[test]
    fn streaming_extracts_lossless_modality_prompt_and_cache_token_details() {
        let mut state =
            GenerateContentStreamState::new("gemini-2.5-flash-lite".into(), true, false);
        let chunk = json!({
            "candidates": [{
                "index": 0,
                "content": {"role": "model", "parts": [{"text": "ok"}]},
                "finishReason": "STOP"
            }],
            "usageMetadata": {
                "promptTokenCount": 920,
                "cachedContentTokenCount": 240,
                "candidatesTokenCount": 25,
                "totalTokenCount": 945,
                "promptTokensDetails": [
                    {"modality": "TEXT", "tokenCount": 120},
                    {"modality": "AUDIO", "tokenCount": 800}
                ],
                "cacheTokensDetails": [
                    {"modality": "TEXT", "tokenCount": 40},
                    {"modality": "AUDIO", "tokenCount": 200}
                ],
                "candidatesTokensDetails": [
                    {"modality": "TEXT", "tokenCount": 25}
                ]
            },
            "modelVersion": "gemini-2.5-flash-lite-001"
        });
        let wire = format!("data: {chunk}\n\n");
        let _ = state.feed(wire.as_bytes()).unwrap();
        let _ = state.finish_eof().unwrap();
        let completion = state.completion(false);
        assert_eq!(completion.usage, Some((920, 25)));
        let modalities = completion.modality_details;
        assert_eq!(modalities.len(), 2);
        assert_eq!(modalities[0].modality, "AUDIO");
        assert_eq!(modalities[0].input_tokens, 800);
        assert_eq!(modalities[0].cached_input_tokens, 200);
        assert_eq!(modalities[0].output_tokens, 0);
        assert_eq!(modalities[1].modality, "TEXT");
        assert_eq!(modalities[1].input_tokens, 120);
        assert_eq!(modalities[1].cached_input_tokens, 40);
        assert_eq!(modalities[1].output_tokens, 25);
        // Never fabricate completion_id when upstream omits responseId.
        assert_eq!(completion.completion_id, None);
    }

    #[test]
    fn streaming_generate_content_preserves_response_id_and_rejects_conflicts() {
        // SSE stream carrying responseId on first chunk and usage on final chunk.
        let mut sse =
            GenerateContentStreamState::new("google/gemini-2.5-flash".into(), true, false);
        let chunk1 = format!(
            "data: {}\n\n",
            json!({
                "responseId": "gem_resp_42",
                "candidates": [{"index": 0, "content": {"role": "model", "parts": [{"text": "hello"}]}}],
                "modelVersion": "gemini-2.5-flash-001"
            })
        );
        let chunk2 = format!(
            "data: {}\n\n",
            json!({
                "responseId": "gem_resp_42",
                "candidates": [{"index": 0, "content": {"role": "model", "parts": [{"text": " world"}]}, "finishReason": "STOP"}],
                "usageMetadata": {"promptTokenCount": 8, "candidatesTokenCount": 3, "totalTokenCount": 11}
            })
        );
        let _ = sse.feed(chunk1.as_bytes()).unwrap();
        assert_eq!(sse.completion_id(), Some("gem_resp_42"));
        let _ = sse.feed(chunk2.as_bytes()).unwrap();
        let _ = sse.finish_eof().unwrap();
        let completion = sse.completion(false);
        assert_eq!(completion.completion_id.as_deref(), Some("gem_resp_42"));
        assert_eq!(completion.usage, Some((8, 3)));

        // JSON array stream with conflicting responseId values clears completion_id instead of overwriting.
        let mut arr =
            GenerateContentStreamState::new("google/gemini-2.5-flash".into(), false, false);
        let payload = json!([
            {
                "responseId": "gem_a",
                "candidates": [{"index": 0, "content": {"role": "model", "parts": [{"text": "a"}]}}]
            },
            {
                "responseId": "gem_b",
                "candidates": [{"index": 0, "content": {"role": "model", "parts": [{"text": "b"}]}, "finishReason": "STOP"}],
                "usageMetadata": {"promptTokenCount": 5, "candidatesTokenCount": 2, "totalTokenCount": 7}
            }
        ]);
        let _ = arr.feed(&serde_json::to_vec(&payload).unwrap()).unwrap();
        let _ = arr.finish_eof().unwrap();
        assert!(arr.conflicting_response_id);
        assert_eq!(arr.completion(false).completion_id, None);
    }
}
