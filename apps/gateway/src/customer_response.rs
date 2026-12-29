//! Remove upstream commercial metadata before returning inference responses.
use serde_json::Value;

// Allow a 20 MiB binary item plus base64 and JSON framing on every hop.
pub(crate) const INFERENCE_BODY_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_STRUCTURED_RESPONSE_BYTES: usize = INFERENCE_BODY_BYTES;
pub(crate) const MAX_ENVELOPED_BYTES: usize = INFERENCE_BODY_BYTES + 1024 * 1024;

/// Both Chat and Responses SSE frames use a 32 MiB per-event inspection bound
/// so large single deltas (reasoning blocks, tool-call payloads, or Responses
/// terminal snapshots) never abort healthy streams while memory remains bounded.
pub(crate) fn sse_event_limit(_responses: bool) -> usize {
    MAX_STRUCTURED_RESPONSE_BYTES
}

/// A missing tariff omits the optional price. Upstream commercial fields
/// are sanitized independently, even while the database is unavailable.
pub(crate) async fn response_tariff(
    store: &niu_storage::Store,
    attempt: uuid::Uuid,
) -> Option<niu_storage::AttemptCustomerTariff> {
    tokio::time::timeout(
        std::time::Duration::from_millis(150),
        store.attempt_customer_tariff(attempt),
    )
    .await
    .ok()?
    .ok()?
}

/// Format an exact integer nanounit amount (1e-9 currency units) as a clean
/// decimal string without trailing fractional zeros (e.g. `1_500_000` -> `"0.0015"`,
/// `2_000_000_000` -> `"2"`, `0` -> `"0"`). Never loses precision or rounds
/// non-zero positive values to zero.
pub fn format_nanos_decimal(nanos: i64) -> String {
    const NANOS_PER_UNIT: u64 = 1_000_000_000;
    let negative = nanos < 0;
    let absolute = nanos.unsigned_abs();
    let whole = absolute / NANOS_PER_UNIT;
    let remainder = absolute % NANOS_PER_UNIT;
    let sign = if negative { "-" } else { "" };
    if remainder == 0 {
        format!("{sign}{whole}")
    } else {
        let frac = format!("{remainder:09}");
        let trimmed = frac.trim_end_matches('0');
        format!("{sign}{whole}.{trimmed}")
    }
}

/// Convert an exact integer nanounit amount into an exact JSON decimal number.
pub fn nanos_to_json_number(nanos: i64) -> Value {
    let text = format_nanos_decimal(nanos);
    serde_json::from_str::<Value>(&text)
        .unwrap_or_else(|_| Value::from((nanos as f64) / 1_000_000_000.0))
}

/// Inject Niu's own customer-billed charge and explicit currency metadata into
/// `usage` (or `response.usage` for Responses SSE terminal envelopes).
///
/// Callers MUST run `sanitize(value)` first so upstream supplier costs can never
/// leak; this function also sanitizes defensively.
///
/// OpenRouter-ecosystem clients (LiteLLM, Cline, Roo Code, Helicone, Langfuse,
/// Decken) unconditionally treat unlabeled `usage.cost` as USD. To prevent silent
/// 7.2x CNY-as-USD corruption on non-USD deployments:
/// - Always emit `usage.cost_currency` (e.g. `"USD"` or `"CNY"`) and
///   `usage.niu_cost: { amount, amount_nanos, currency }`.
/// - Never reuse upstream `cost_details` so the commercial-boundary guarantee
///   that upstream `cost_details` / `upstream_inference_cost` are stripped stays airtight.
/// - Only emit unlabeled `usage.cost` when `currency` is `"USD"`.
pub fn inject_customer_cost(value: &mut Value, amount_nanos: i64, currency: &str) -> bool {
    sanitize(value);
    let cost_value = nanos_to_json_number(amount_nanos);
    let is_usd = currency.eq_ignore_ascii_case("USD");
    let niu_cost = serde_json::json!({
        "amount": cost_value,
        "amount_nanos": amount_nanos.to_string(),
        "currency": currency,
    });
    if let Some(usage) = value.get_mut("usage").and_then(Value::as_object_mut) {
        if is_usd {
            usage.insert("cost".to_owned(), cost_value);
        }
        usage.insert(
            "cost_currency".to_owned(),
            Value::String(currency.to_owned()),
        );
        usage.insert("niu_cost".to_owned(), niu_cost);
        return true;
    }
    if let Some(usage) = value
        .get_mut("response")
        .and_then(|resp| resp.get_mut("usage"))
        .and_then(Value::as_object_mut)
    {
        if is_usd {
            usage.insert("cost".to_owned(), cost_value);
        }
        usage.insert(
            "cost_currency".to_owned(),
            Value::String(currency.to_owned()),
        );
        usage.insert("niu_cost".to_owned(), niu_cost);
        return true;
    }
    false
}

/// Token counts remain provider evidence. Provider prices are never customer charges.
pub fn sanitize(value: &mut Value) -> bool {
    let mut changed = false;
    if let Some(object) = value.as_object_mut() {
        for key in ["cost", "cost_details", "upstream_inference_cost", "is_byok"] {
            changed |= object.remove(key).is_some();
        }
        if let Some(usage) = object.get_mut("usage") {
            changed |= sanitize_usage(usage);
        }
        if let Some(response) = object.get_mut("response") {
            changed |= sanitize(response);
        }
    }
    changed
}

/// Reapply the current commercial boundary to historical retained responses.
/// A storage-truncated SSE capture may expose only its complete, validated events.
/// Incomplete JSON and malformed complete events still fail closed.
pub fn sanitize_retained(content_type: &str, text: &str, truncated: bool) -> Option<String> {
    match content_type
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "application/json" => {
            let mut value: Value = serde_json::from_str(text).ok()?;
            if sanitize(&mut value) {
                Some(value.to_string())
            } else {
                Some(text.to_owned())
            }
        }
        "text/event-stream" => {
            // At EOF a CR is a complete line ending. The live parser holds it
            // for an optional LF; retained bodies have no next chunk to await.
            let terminal;
            let wire = if !truncated && text.ends_with('\r') {
                terminal = format!("{text}\n");
                terminal.as_str()
            } else {
                text
            };
            let mut responses = false;
            let mut remaining = wire.as_bytes();
            while !remaining.is_empty() {
                let Some(end) = event_end(remaining) else {
                    if truncated {
                        break;
                    }
                    return None;
                };
                if end > MAX_STRUCTURED_RESPONSE_BYTES {
                    return None;
                }
                let frame = std::str::from_utf8(&remaining[..end]).ok()?;
                let data = frame
                    .trim_start_matches('\u{feff}')
                    .split(['\r', '\n'])
                    .filter_map(|line| line.strip_prefix("data:").map(str::trim_start))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !data.is_empty() && data != "[DONE]" {
                    let value = serde_json::from_str::<Value>(&data).ok()?;
                    responses |= value
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| kind.starts_with("response."));
                }
                remaining = &remaining[end..];
            }
            let mut filter = CustomerSse::with_protocol(responses, None);
            let mut bytes = filter
                .feed(&wire.as_bytes()[..wire.len() - remaining.len()])
                .ok()?;
            bytes.extend(filter.finish_terminal().ok()?);
            String::from_utf8(bytes).ok()
        }
        "text/plain" => Some(text.to_owned()),
        _ => None,
    }
}

// Only usage metadata is traversed recursively. Generated JSON and tool arguments
// may legitimately contain cost fields and are never rewritten by this boundary.
fn sanitize_usage(value: &mut Value) -> bool {
    sanitize_usage_bounded(value, 0)
}

fn sanitize_usage_bounded(value: &mut Value, depth: usize) -> bool {
    if depth >= 64 {
        let was_compound = matches!(value, Value::Object(_) | Value::Array(_));
        if was_compound {
            *value = Value::Null;
        }
        return was_compound;
    }
    let mut changed = false;
    match value {
        Value::Object(object) => {
            for key in ["cost", "cost_details", "upstream_inference_cost", "is_byok"] {
                changed |= object.remove(key).is_some();
            }
            for nested in object.values_mut() {
                changed |= sanitize_usage_bounded(nested, depth + 1);
            }
        }
        Value::Array(values) => {
            for nested in values {
                changed |= sanitize_usage_bounded(nested, depth + 1);
            }
        }
        _ => {}
    }
    changed
}

#[derive(Default)]
pub struct CustomerSse {
    responses: bool,
    public_model: Option<String>,
    customer_tariff: Option<niu_storage::AttemptCustomerTariff>,
    pending: Vec<u8>,
    boundary: EventBoundary,
    started: bool,
    done: bool,
}
impl CustomerSse {
    pub fn with_protocol(responses: bool, public_model: Option<String>) -> Self {
        Self {
            responses,
            public_model,
            ..Default::default()
        }
    }
    pub fn with_customer_tariff(
        mut self,
        customer_tariff: Option<niu_storage::AttemptCustomerTariff>,
    ) -> Self {
        self.customer_tariff = customer_tariff;
        self
    }
    pub fn set_customer_tariff(
        &mut self,
        customer_tariff: Option<niu_storage::AttemptCustomerTariff>,
    ) {
        self.customer_tariff = customer_tariff;
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
        self.feed_with_observer(bytes, &mut |_| Ok(()))
    }
    /// Reuse the live frame parser and commercial projection for complete-output
    /// collection. The observer receives sanitized events, never raw transport.
    pub(crate) fn feed_with_observer(
        &mut self,
        bytes: &[u8],
        observer: &mut impl FnMut(&Value) -> Result<(), &'static str>,
    ) -> Result<Vec<u8>, &'static str> {
        if self.done {
            return Ok(Vec::new());
        }
        self.pending.extend_from_slice(bytes);
        let mut output = Vec::new();
        let mut consumed = 0usize;
        let limit = sse_event_limit(self.responses);
        while let Some(end) = self.boundary.find(&self.pending[consumed..]) {
            if end > limit {
                self.pending.drain(..consumed);
                return Err("upstream SSE event exceeds inspection limit");
            }
            let frame = &self.pending[consumed..consumed + end];
            consumed += end;
            self.boundary = EventBoundary::default();
            let text = match std::str::from_utf8(frame) {
                Ok(text) => text,
                Err(_) => {
                    self.pending.drain(..consumed);
                    return Err("invalid upstream SSE UTF-8");
                }
            };
            let text = if self.started {
                text
            } else {
                self.started = true;
                text.strip_prefix('\u{feff}').unwrap_or(text)
            };
            let mut data_lines = text.split(['\r', '\n']).filter_map(|line| {
                line.strip_prefix("data:")
                    .map(|s| s.strip_prefix(' ').unwrap_or(s))
            });
            let data: std::borrow::Cow<'_, str> = match data_lines.next() {
                None => std::borrow::Cow::Borrowed(""),
                Some(first) => match data_lines.next() {
                    None => std::borrow::Cow::Borrowed(first),
                    Some(second) => {
                        let mut joined = String::with_capacity(text.len());
                        joined.push_str(first);
                        joined.push('\n');
                        joined.push_str(second);
                        for rest in data_lines {
                            joined.push('\n');
                            joined.push_str(rest);
                        }
                        std::borrow::Cow::Owned(joined)
                    }
                },
            };
            if data == "[DONE]" {
                output.extend_from_slice(frame);
                self.done = true;
                self.pending.clear();
                return Ok(output);
            }
            if data.is_empty() {
                output.extend_from_slice(frame);
                continue;
            }
            let mut value = match serde_json::from_str::<Value>(&data) {
                Ok(value) => value,
                Err(_) => {
                    self.pending.drain(..consumed);
                    return Err("invalid upstream SSE JSON");
                }
            };
            let terminal_response = matches!(
                value.get("type").and_then(Value::as_str),
                Some("response.completed" | "response.incomplete" | "response.failed")
            );
            let mut changed = sanitize(&mut value);
            if let Some(model) = &self.public_model {
                if let Some(response) = value.get_mut("response").and_then(Value::as_object_mut)
                    && response.contains_key("model")
                {
                    response.insert("model".into(), Value::String(model.clone()));
                    changed = true;
                } else if let Some(object) = value.as_object_mut()
                    && object.contains_key("model")
                {
                    object.insert("model".into(), Value::String(model.clone()));
                    changed = true;
                }
            }
            if let Some(tariff) = &self.customer_tariff {
                let computed_nanos = if !self.responses {
                    value
                        .get("usage")
                        .filter(|u| u.is_object())
                        .and_then(|usage| {
                            let prompt = usage.get("prompt_tokens")?.as_u64()?;
                            let completion = usage.get("completion_tokens")?.as_u64()?;
                            if prompt > i64::MAX as u64 || completion > i64::MAX as u64 {
                                return None;
                            }
                            if usage.get("total_tokens").is_some_and(|reported| {
                                prompt.checked_add(completion) != reported.as_u64()
                            }) {
                                return None;
                            }
                            let categories = niu_storage::RequestTokenCategories::from_openai_usage(
                                usage,
                                (prompt, completion),
                            );
                            tariff.compute_charge_nanos(prompt, completion, categories)
                        })
                } else if terminal_response {
                    value
                        .pointer("/response/usage")
                        .filter(|u| u.is_object())
                        .and_then(|usage| {
                            let input = usage.get("input_tokens")?.as_u64()?;
                            let output = usage.get("output_tokens")?.as_u64()?;
                            if input > i64::MAX as u64 || output > i64::MAX as u64 {
                                return None;
                            }
                            if usage.get("total_tokens").is_some_and(|reported| {
                                input.checked_add(output) != reported.as_u64()
                            }) {
                                return None;
                            }
                            let categories =
                                niu_storage::RequestTokenCategories::from_responses_usage(
                                    usage,
                                    (input, output),
                                );
                            tariff.compute_charge_nanos(input, output, categories)
                        })
                } else {
                    None
                };
                if let Some(amount_nanos) = computed_nanos {
                    changed |= inject_customer_cost(&mut value, amount_nanos, &tariff.currency);
                }
            }
            if let Err(err) = observer(&value) {
                if terminal_response {
                    self.done = true;
                    self.pending.clear();
                } else if consumed > 0 {
                    self.pending.drain(..consumed);
                }
                return Err(err);
            }
            if changed {
                // Preserve event fields, comments and identifiers; replace only data.
                for line in text
                    .split(['\r', '\n'])
                    .filter(|line| !line.is_empty() && !line.starts_with("data:"))
                {
                    output.extend_from_slice(line.as_bytes());
                    output.push(b'\n');
                }
                output.extend_from_slice(b"data: ");
                let _ = serde_json::to_writer(&mut output, &value);
                output.extend_from_slice(b"\n\n");
                if terminal_response {
                    self.done = true;
                    self.pending.clear();
                    self.pending.shrink_to_fit();
                    return Ok(output);
                }
                continue;
            }
            output.extend_from_slice(frame);
            if terminal_response {
                self.done = true;
                self.pending.clear();
                self.pending.shrink_to_fit();
                return Ok(output);
            }
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
            if self.pending.capacity() > 65_536 && self.pending.len() <= 16_384 {
                self.pending.shrink_to(65_536);
            }
        }
        if self.pending.len() > limit {
            return Err("upstream SSE event exceeds inspection limit");
        }
        Ok(output)
    }
    /// Evidence recognizes a blank CR line immediately. Complete its optional LF
    /// before the tracked body stops, rather than losing the terminal event.
    pub fn finish_terminal(&mut self) -> Result<Vec<u8>, &'static str> {
        self.finish_terminal_with_observer(&mut |_| Ok(()))
    }
    pub(crate) fn finish_terminal_with_observer(
        &mut self,
        observer: &mut impl FnMut(&Value) -> Result<(), &'static str>,
    ) -> Result<Vec<u8>, &'static str> {
        if !self.done && self.pending.last() == Some(&b'\r') {
            self.feed_with_observer(b"\n", observer)
        } else {
            Ok(Vec::new())
        }
    }
}

// SSE permits LF, CR and CRLF independently on each line. A trailing CR is
// held until its optional LF arrives, preserving safe frames byte-for-byte.
fn event_end(bytes: &[u8]) -> Option<usize> {
    EventBoundary::default().find(bytes)
}

/// Resume at the previous chunk boundary instead of rescanning a large Responses
/// snapshot from its beginning for every transport chunk.
#[derive(Default)]
struct EventBoundary {
    line_start: usize,
    cursor: usize,
}

impl EventBoundary {
    fn find(&mut self, bytes: &[u8]) -> Option<usize> {
        while self.cursor < bytes.len() {
            match bytes[self.cursor] {
                b'\r' | b'\n' => {
                    if bytes[self.cursor] == b'\r' && self.cursor + 1 == bytes.len() {
                        return None;
                    }
                    let next = self.cursor
                        + if bytes[self.cursor] == b'\r'
                            && bytes.get(self.cursor + 1) == Some(&b'\n')
                        {
                            2
                        } else {
                            1
                        };
                    if self.cursor == self.line_start {
                        return Some(next);
                    }
                    self.line_start = next;
                    self.cursor = next;
                }
                _ => self.cursor += 1,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn keeps_token_evidence_and_user_content_without_supplier_costs() {
        let mut response = json!({"choices":[{"message":{"content":"cost_details is a field"}}],"usage":{"prompt_tokens":12,"completion_tokens":2,"cost":0.3,"cost_details":{"upstream_inference_cost":0.1},"is_byok":false,"prompt_tokens_details":{"cached_tokens":4}}});
        assert!(sanitize(&mut response));
        assert_eq!(response["usage"]["prompt_tokens"], 12);
        assert_eq!(
            response["usage"]["prompt_tokens_details"]["cached_tokens"],
            4
        );
        assert!(response["usage"].get("cost_details").is_none());
        assert!(response["usage"].get("cost").is_none());
        assert_eq!(
            response["choices"][0]["message"]["content"],
            "cost_details is a field"
        );
    }
    #[test]
    fn nested_usage_costs_are_removed_without_rewriting_generated_json() {
        let content =
            json!({"cost":123,"cost_details":{"upstream_inference_cost":456}}).to_string();
        let mut response = json!({
            "response":{"usage":{"completion_tokens":7,"completion_tokens_details":{"reasoning_tokens":3,"cost":0.1},"breakdown":[{"upstream_inference_cost":0.2,"tokens":4}]}},
            "choices":[{"message":{"content":content,"tool_calls":[{"function":{"arguments":content}}]}}]
        });
        assert!(sanitize(&mut response));
        assert_eq!(response["response"]["usage"]["completion_tokens"], 7);
        assert_eq!(
            response["response"]["usage"]["completion_tokens_details"],
            json!({"reasoning_tokens":3})
        );
        assert_eq!(
            response["response"]["usage"]["breakdown"],
            json!([{"tokens":4}])
        );
        assert_eq!(response["choices"][0]["message"]["content"], content);
        assert_eq!(
            response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            content
        );
        assert!(!sanitize(&mut response));
    }
    #[test]
    fn retained_json_and_sse_apply_current_boundary_and_fail_closed() {
        let original = r#"{"usage":{"details":{"cost":123,"tokens":2}},"choices":[{"message":{"content":"cost is user text"}}]}"#;
        let cleaned =
            sanitize_retained("application/json; charset=utf-8", original, false).unwrap();
        assert!(!cleaned.contains("123"));
        assert!(cleaned.contains("cost is user text"));
        let wire = format!("data: {original}\n\ndata: [DONE]\n\n");
        let cleaned = sanitize_retained("text/event-stream", &wire, false).unwrap();
        assert!(!cleaned.contains("123"));
        assert!(cleaned.ends_with("data: [DONE]\n\n"));
        for (kind, text) in [
            ("application/json", "{invalid"),
            ("text/event-stream", "data: {invalid}\n\n"),
            ("text/event-stream", "data: {\"usage\":{\"cost\":123}"),
            ("application/octet-stream", "opaque"),
        ] {
            assert_eq!(sanitize_retained(kind, text, false), None);
        }
        assert_eq!(
            sanitize_retained("text/plain", "cost is user text", false),
            Some("cost is user text".into())
        );
    }
    #[test]
    fn retained_stream_accepts_terminal_cr_without_accepting_incomplete_events() {
        let wire = "data: {\"usage\":{\"cost\":123,\"completion_tokens\":2}}\r\rdata: [DONE]\r\r";
        let cleaned = sanitize_retained("Text/Event-Stream; charset=utf-8", wire, false).unwrap();
        assert!(!cleaned.contains("123"));
        assert!(cleaned.contains("completion_tokens"));
        assert!(cleaned.contains("[DONE]"));
        assert_eq!(
            sanitize_retained("text/event-stream", "data: {}\r", false),
            None
        );
        assert_eq!(
            sanitize_retained("text/event-stream", "data: {invalid}\r\r", false),
            None
        );
        assert_eq!(
            sanitize_retained("Application/JSON", "{}", false),
            Some("{}".into())
        );
    }
    #[test]
    fn fragmented_frames_strip_commercial_fields_and_preserve_safe_wire_bytes() {
        let safe = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\r\n\r\n";
        let source = format!(
            "{safe}data: {{\"usage\":{{\"prompt_tokens\":12,\"completion_tokens\":2,\"completion_tokens_details\":{{\"reasoning_tokens\":1,\"cost\":0.5}},\"cost_details\":{{\"upstream_inference_cost\":1}}}}}}\r\n\r\ndata: [DONE]\r\n\r\n"
        );
        for width in 1..=source.len() {
            let mut filter = CustomerSse::default();
            let mut result = Vec::new();
            for chunk in source.as_bytes().chunks(width) {
                result.extend(filter.feed(chunk).unwrap());
            }
            let result = String::from_utf8(result).unwrap();
            assert!(result.starts_with(safe));
            assert!(result.ends_with("data: [DONE]\r\n\r\n"));
            assert!(!result.contains("cost_details"));
            assert!(!result.contains("\"cost\""));
            assert!(result.contains("reasoning_tokens"));
            assert!(result.contains("prompt_tokens"));
        }
    }
    #[test]
    fn first_event_bom_cannot_hide_supplier_commercial_fields() {
        let source = "\u{feff}data: {\"choices\":[{\"delta\":{\"content\":\"cost is user text\"}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":2,\"cost\":0.3,\"cost_details\":{\"upstream_inference_cost\":1}}}\r\n\r\ndata: [DONE]\r\n\r\n";
        for width in [1, 2, 3, 7, source.len()] {
            let mut filter = CustomerSse::default();
            let mut result = Vec::new();
            for fragment in source.as_bytes().chunks(width) {
                result.extend(filter.feed(fragment).unwrap());
            }
            let result = String::from_utf8(result).unwrap();
            assert!(!result.contains("upstream_inference_cost"));
            assert!(!result.contains("cost_details"));
            assert!(!result.contains("\"cost\":"));
            assert!(result.contains("prompt_tokens"));
            assert!(result.contains("cost is user text"));
            assert!(result.ends_with("data: [DONE]\r\n\r\n"));
        }
    }
    #[test]
    fn terminal_event_stops_customer_output_before_trailing_invalid_or_oversized_bytes() {
        let terminal = b"data: {\"choices\":[]}\n\ndata: [DONE]\n\n";
        let mut source = terminal.to_vec();
        source.extend_from_slice(b"data: \xff");
        source.extend(vec![b'x'; 65_537]);
        for width in [1, 3, 7, 64, source.len()] {
            let mut filter = CustomerSse::default();
            let mut result = Vec::new();
            for fragment in source.chunks(width) {
                result.extend(filter.feed(fragment).unwrap());
            }
            assert_eq!(result, terminal);
            assert!(filter.feed(b"data: late\n\n").unwrap().is_empty());
        }
    }
    #[test]
    fn malformed_live_data_cannot_bypass_commercial_inspection() {
        let invalid = b"data: {\"usage\":{\"cost_details\":\"private-fixture\"}\n\n";
        for width in [1, 3, invalid.len()] {
            let mut filter = CustomerSse::default();
            let mut output = Vec::new();
            let mut failed = false;
            for chunk in invalid.chunks(width) {
                match filter.feed(chunk) {
                    Ok(bytes) => output.extend(bytes),
                    Err(reason) => {
                        assert_eq!(reason, "invalid upstream SSE JSON");
                        failed = true;
                        break;
                    }
                }
            }
            assert!(failed);
            assert!(output.is_empty());
        }
        let keepalive = b": keepalive\n\nevent: ping\ndata:\n\n";
        assert_eq!(CustomerSse::default().feed(keepalive).unwrap(), keepalive);
    }

    #[test]
    fn format_nanos_decimal_preserves_exact_precision_without_trailing_zeros() {
        assert_eq!(format_nanos_decimal(0), "0");
        assert_eq!(format_nanos_decimal(1), "0.000000001");
        assert_eq!(format_nanos_decimal(1_500_000), "0.0015");
        assert_eq!(format_nanos_decimal(1_000_000_000), "1");
        assert_eq!(format_nanos_decimal(2_050_000_000), "2.05");
        assert_eq!(format_nanos_decimal(-250_000_000), "-0.25");
    }

    #[test]
    fn injects_customer_cost_after_stripping_supplier_wholesale_cost_in_json_and_sse() {
        // Non-streaming JSON: upstream cost 0.999 must be stripped and replaced with Niu customer charge 0.0015.
        let mut response = json!({
            "id": "chatcmpl-test",
            "choices": [{"message": {"content": "hello"}}],
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 500,
                "cost": 0.999,
                "cost_details": {"upstream_inference_cost": 0.42},
                "is_byok": false
            }
        });
        assert!(inject_customer_cost(&mut response, 1_500_000, "USD"));
        assert!(response["usage"].get("cost_details").is_none());
        assert!(response["usage"].get("is_byok").is_none());
        assert_eq!(response["usage"]["cost"].to_string(), "0.0015");
        assert_eq!(response["usage"]["cost_currency"], "USD");
        assert_eq!(response["usage"]["niu_cost"]["currency"], "USD");
        assert_eq!(response["usage"]["niu_cost"]["amount_nanos"], "1500000");
        assert_eq!(
            response["usage"]["niu_cost"]["amount"].to_string(),
            "0.0015"
        );

        // Non-USD (CNY): must NOT emit unlabeled OpenRouter USD `usage.cost`,
        // preventing silent 7.2x USD ledger corruption while preserving exact currency-tagged cost.
        let mut cny_response = json!({
            "id": "chatcmpl-cny",
            "choices": [{"message": {"content": "你好"}}],
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 500,
                "cost": 0.999,
                "cost_details": {"upstream_inference_cost": 0.42},
                "is_byok": false
            }
        });
        assert!(inject_customer_cost(&mut cny_response, 528_759, "CNY"));
        assert!(cny_response["usage"].get("cost").is_none());
        assert!(cny_response["usage"].get("cost_details").is_none());
        assert_eq!(cny_response["usage"]["cost_currency"], "CNY");
        assert_eq!(cny_response["usage"]["niu_cost"]["currency"], "CNY");
        assert_eq!(cny_response["usage"]["niu_cost"]["amount_nanos"], "528759");
        assert_eq!(
            cny_response["usage"]["niu_cost"]["amount"].to_string(),
            "0.000528759"
        );

        // Streaming Chat SSE (USD): upstream supplier cost stripped, customer tariff charge injected.
        let tariff = niu_storage::AttemptCustomerTariff {
            currency: "USD".into(),
            // $2/M prompt, $4/M completion => 1000 prompt = 2_000_000 nanos, 500 completion = 2_000_000 nanos => 4_000_000 nanos = 0.004
            prompt_rate: 2_000_000_000,
            completion_rate: 4_000_000_000,
            cached_prompt_rate: None,
            reasoning_completion_rate: None,
            cache_write_prompt_rate: None,
            context_tiers: vec![],
            minimum_charge_nanos: 0,
            request_fee_nanos: 0,
        };
        let mut sse = CustomerSse::with_protocol(false, None).with_customer_tariff(Some(tariff));
        let wire = concat!(
            "data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"id\":\"chatcmpl-1\",\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500,\"total_tokens\":1500,\"cost\":0.999,\"cost_details\":{\"upstream_inference_cost\":0.33},\"is_byok\":false}}\n\n",
            "data: [DONE]\n\n"
        );
        let out = String::from_utf8(sse.feed(wire.as_bytes()).unwrap()).unwrap();
        assert!(!out.contains("0.999"));
        assert!(!out.contains("upstream_inference_cost"));
        assert!(!out.contains("cost_details"));
        assert!(!out.contains("is_byok"));
        assert!(
            out.contains("\"cost\":0.004"),
            "expected customer cost in SSE frame: {out}"
        );
        assert!(
            out.contains("\"cost_currency\":\"USD\""),
            "expected cost_currency in SSE frame: {out}"
        );
        assert!(
            out.contains("\"niu_cost\":"),
            "expected niu_cost in SSE frame: {out}"
        );

        // Streaming Chat SSE (CNY): omits unlabeled USD `cost`, emits explicit CNY `cost_currency` + `niu_cost`.
        let cny_tariff = niu_storage::AttemptCustomerTariff {
            currency: "CNY".into(),
            prompt_rate: 1_000_000_000,
            completion_rate: 2_000_000_000,
            cached_prompt_rate: None,
            reasoning_completion_rate: None,
            cache_write_prompt_rate: None,
            context_tiers: vec![],
            minimum_charge_nanos: 0,
            request_fee_nanos: 0,
        };
        let mut cny_sse =
            CustomerSse::with_protocol(false, None).with_customer_tariff(Some(cny_tariff));
        let cny_out = String::from_utf8(cny_sse.feed(wire.as_bytes()).unwrap()).unwrap();
        assert!(!cny_out.contains("0.999"));
        assert!(!cny_out.contains("cost_details"));
        assert!(!cny_out.contains("\"cost\":"));
        assert!(
            cny_out.contains("\"cost_currency\":\"CNY\""),
            "expected CNY cost_currency in SSE frame: {cny_out}"
        );
        assert!(
            cny_out.contains("\"amount_nanos\":\"2000000\""),
            "expected CNY niu_cost in SSE frame: {cny_out}"
        );
    }

    #[test]
    fn chat_sse_accepts_large_frames_above_64kib_and_rejects_above_16mib() {
        let large_ok = format!(
            "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{}\"}}}}]}}\n\ndata: [DONE]\n\n",
            "A".repeat(120_000)
        );
        let mut sse = CustomerSse::default();
        let out = sse.feed(large_ok.as_bytes()).unwrap();
        assert_eq!(out.len(), large_ok.len());

        let oversized = vec![b'x'; MAX_STRUCTURED_RESPONSE_BYTES + 1];
        let mut sse_too_large = CustomerSse::default();
        assert!(sse_too_large.feed(&oversized).is_err());
    }
}
