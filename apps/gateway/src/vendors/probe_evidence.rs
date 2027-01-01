//! Native protocol qualification. A response may be billable even when it
//! contains only reasoning or otherwise cannot demonstrate a usable interface.
use super::onboarding::visible_text;
use serde_json::{Value, json};

type Usage = (i64, i64, Option<i64>, Value);

#[derive(Default)]
pub(super) struct Evidence {
    pub native: bool,
    pub visible: bool,
    pub model: Option<String>,
    pub usage: Option<Usage>,
}

fn optional_count(value: Option<&Value>) -> Option<Option<i64>> {
    match value {
        None => Some(None),
        Some(value) => Some(Some(value.as_i64().filter(|n| *n >= 0)?)),
    }
}

fn extract_messages_usage(body: &Value) -> Option<Usage> {
    let u = body.get("usage")?.as_object()?;
    let input = u.get("input_tokens").and_then(Value::as_i64)?;
    let output = u.get("output_tokens").and_then(Value::as_i64)?;
    if input < 0 || output < 0 {
        return None;
    }
    let cached = optional_count(u.get("cache_read_input_tokens"))?;
    let cache_write = optional_count(u.get("cache_creation_input_tokens"))?;
    let aggregate_input = input
        .checked_add(cached.unwrap_or(0))?
        .checked_add(cache_write.unwrap_or(0))?;
    Some((aggregate_input, output, cached, Value::Object(u.clone())))
}

fn extract_responses_usage(body: &Value) -> Option<Usage> {
    let u = body.get("usage")?.as_object()?;
    let input = u
        .get("input_tokens")
        .or_else(|| u.get("prompt_tokens"))
        .and_then(Value::as_i64)?;
    let output = u
        .get("output_tokens")
        .or_else(|| u.get("completion_tokens"))
        .and_then(Value::as_i64)?;
    if input < 0 || output < 0 {
        return None;
    }
    let cached = optional_count(
        body.pointer("/usage/input_tokens_details/cached_tokens")
            .or_else(|| body.pointer("/usage/prompt_tokens_details/cached_tokens")),
    )?;
    Some((input, output, cached, Value::Object(u.clone())))
}

fn has_native_messages_structure(body: &Value) -> bool {
    let Some(obj) = body.as_object() else {
        return false;
    };
    let has_content_array = obj.get("content").and_then(Value::as_array).is_some();
    let has_message_shape = obj.get("type").and_then(Value::as_str) == Some("message")
        || obj.get("role").and_then(Value::as_str) == Some("assistant")
        || obj
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty());
    has_content_array && has_message_shape
}

fn has_native_responses_structure(body: &Value) -> bool {
    let Some(obj) = body.as_object() else {
        return false;
    };
    let has_object = obj.get("object").and_then(Value::as_str) == Some("response");
    let has_id_and_output = obj
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        && obj.get("output").and_then(Value::as_array).is_some();
    has_object || has_id_and_output
}

fn visible_blocks(message: &Value) -> bool {
    message["content"]
        .as_array()
        .is_some_and(|blocks| blocks.iter().any(visible_text))
}

pub(super) fn buffered(body: &Value, messages: bool) -> Evidence {
    let model = body["model"].as_str().map(str::to_owned);
    if messages {
        return Evidence {
            model,
            native: has_native_messages_structure(body),
            visible: body["error"].is_null() && visible_blocks(body),
            usage: extract_messages_usage(body),
        };
    }
    let visible = body["output"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == "message" && visible_blocks(item))
    }) || body["output_text"]
        .as_str()
        .is_some_and(|t| !t.trim().is_empty());
    Evidence {
        model,
        native: has_native_responses_structure(body),
        visible: visible
            && body["error"].is_null()
            && body["status"].as_str().is_none_or(|s| s == "completed"),
        usage: extract_responses_usage(body),
    }
}

pub(super) fn messages_stream(text: &str) -> Evidence {
    let mut result = Evidence::default();
    let mut usage = json!({});
    let mut visible = false;
    let mut started = false;
    let mut stopped = false;
    let mut invalid = false;
    let mut final_count = false;
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else {
            invalid = true;
            continue;
        };
        match event["type"].as_str() {
            Some("message_start") if !started => {
                started = true;
                let message = &event["message"];
                result.model = message["model"].as_str().map(str::to_owned);
                visible = visible_blocks(message);
            }
            Some("content_block_start") if started && !stopped => {
                visible |= visible_text(&event["content_block"])
            }
            Some("content_block_delta") if started && !stopped => {
                visible |= event["delta"]["type"] == "text_delta" && visible_text(&event["delta"]);
            }
            Some("message_delta") if started && !stopped => {
                final_count |= event["usage"]["output_tokens"].is_i64();
            }
            Some("message_stop") if started && !stopped => stopped = true,
            Some("ping" | "content_block_stop") => {}
            Some("error" | "message_stop" | "message_start") => invalid = true,
            _ => {}
        }
        for source in [&event["message"]["usage"], &event["usage"]] {
            for key in [
                "input_tokens",
                "output_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
            ] {
                if let Some(value) = source.get(key) {
                    if value.as_i64().is_none_or(|n| n < 0) {
                        invalid = true;
                    }
                    usage[key] = value.clone();
                }
            }
        }
    }
    result.native = started && stopped && !invalid;
    result.visible = result.native && visible;
    // A message_start can carry zero or partial generation counters. It is
    // not a final receipt if the connection ends mid-stream.
    if result.native && final_count {
        result.usage = extract_messages_usage(&json!({"usage":usage}));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_only_is_billable_without_qualifying_either_protocol() {
        let mut message = json!({
            "type": "message", "model": "chat",
            "content": [{"type": "thinking", "thinking": "analysis"}],
            "usage": {"input_tokens": 5, "cache_read_input_tokens": 2, "output_tokens": 8}
        });
        let hidden = buffered(&message, true);
        assert!(hidden.native && !hidden.visible);
        assert_eq!(hidden.usage.unwrap().0, 7);
        message["content"] = json!([{"type":"text", "text":"OK"}]);
        assert!(buffered(&message, true).visible);

        let mut response = json!({
            "object":"response", "model":"chat", "status":"completed",
            "output":[{"type":"reasoning", "content":[{"text":"hidden"}]}],
            "usage":{"input_tokens":8,"output_tokens":16}
        });
        let hidden = buffered(&response, false);
        assert!(hidden.native && !hidden.visible);
        assert_eq!(hidden.usage.unwrap().1, 16);
        response["output"] =
            json!([{"type":"message","content":[{"type":"output_text","text":"OK"}]}]);
        assert!(buffered(&response, false).visible);
        response["status"] = json!("incomplete");
        assert!(!buffered(&response, false).visible);
    }

    #[test]
    fn stream_requires_visible_delta_final_usage_and_terminal_event() {
        let start = "data: {\"type\":\"message_start\",\"message\":{\"model\":\"chat\",\"usage\":{\"input_tokens\":9,\"output_tokens\":0}}}\n\n";
        let text = "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"OK\"}}\n\n";
        let usage = "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":2}}\n\n";
        let end = "data: {\"type\":\"message_stop\"}\n\n";
        for partial in [[start, text, usage], [start, text, end]] {
            assert!(messages_stream(&partial.concat()).usage.is_none());
        }
        let blank = messages_stream(&[start, usage, end].concat());
        assert!(!blank.visible && blank.usage.is_some());
        let complete = messages_stream(&[start, text, usage, end].concat());
        assert!(complete.native && complete.visible);
        assert_eq!(complete.model.as_deref(), Some("chat"));
        assert_eq!(complete.usage.unwrap().1, 2);
    }
}
