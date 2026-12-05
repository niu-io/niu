//! Bounded token-priced Chat shapes; shared capability validation runs first.
use crate::error::ApiError;
use serde_json::{Value, json};

pub(super) fn validate_priced_request(
    body: &mut Value,
    price: &crate::config::RoutePricing,
) -> Result<(), ApiError> {
    let object = body
        .as_object_mut()
        .ok_or_else(|| ApiError::invalid_request("Expected a JSON object"))?;
    // Function calls and their text results use the same token accounting as
    // text completion. Niu does not execute tools or enable hosted tool charges.
    const ALLOWED: &[&str] = &[
        "model",
        "store",
        "messages",
        "stream",
        "stream_options",
        "temperature",
        "top_p",
        "stop",
        "max_tokens",
        "max_completion_tokens",
        "n",
        "seed",
        "presence_penalty",
        "frequency_penalty",
        "user",
        "response_format",
        "tools",
        "tool_choice",
        "parallel_tool_calls",
        "reasoning",
        "reasoning_effort",
    ];
    if object.keys().any(|k| !ALLOWED.contains(&k.as_str()))
        || object.get("n").is_some_and(|v| v.as_u64() != Some(1))
        || object
            .get("parallel_tool_calls")
            .is_some_and(|value| !value.is_boolean())
        || object
            .get("messages")
            .and_then(Value::as_array)
            .is_none_or(|messages| messages.is_empty() || !messages.iter().all(priced_message))
    {
        return Err(ApiError::invalid_request(
            "This priced route supports one text or function-tool completion with text and supported user image content",
        ));
    }
    // Match the existing priced input-size admission policy. Include serialized
    // roles and message framing, not just content characters. This is a byte
    // guard, not a provider tokenizer or a guarantee against reported overruns.
    let mut input_bytes = 0usize;
    for field in [
        "messages",
        "response_format",
        "tools",
        "tool_choice",
        "parallel_tool_calls",
    ] {
        if let Some(value) = object.get(field) {
            let length = crate::inference_schema::json_serialized_len(value)
                .map_err(|_| ApiError::invalid_request("Invalid priced Chat input"))?;
            input_bytes = input_bytes.checked_add(length).ok_or_else(|| {
                ApiError::invalid_request("Chat input exceeds the priced route bound")
            })?;
        }
    }
    if price.max_input_tokens <= 0 || input_bytes as u128 > price.max_input_tokens as u128 {
        return Err(ApiError::invalid_request(
            "Chat input exceeds the priced route's serialized UTF-8 byte bound",
        ));
    }
    if object.contains_key("max_tokens") && object.contains_key("max_completion_tokens") {
        return Err(ApiError::invalid_request(
            "Specify only one output token limit",
        ));
    }
    if object.get("stream") == Some(&Value::Bool(true)) {
        if object.get("stream_options").is_some_and(|value| {
            value.as_object().is_none_or(|options| {
                options.keys().any(|key| key != "include_usage")
                    || options
                        .get("include_usage")
                        .is_some_and(|include| include != &Value::Bool(true))
            })
        }) {
            return Err(ApiError::invalid_request(
                "Unsupported stream options on this priced route",
            ));
        }
        // Financial settlement requires final usage even when the caller did not
        // request it. Absence in the response still remains unknown.
        object.insert("stream_options".into(), json!({"include_usage": true}));
    }
    let output = object
        .get("max_completion_tokens")
        .or_else(|| object.get("max_tokens"));
    if let Some(value) = output {
        if value
            .as_i64()
            .is_none_or(|v| v <= 0 || v > price.max_output_tokens)
        {
            return Err(ApiError::invalid_request(
                "Output limit exceeds the priced route bound",
            ));
        }
    } else {
        object.insert(
            "max_completion_tokens".into(),
            json!(price.max_output_tokens),
        );
    }
    if object.contains_key("reasoning") && object.contains_key("reasoning_effort") {
        return Err(ApiError::invalid_request(
            "Specify either reasoning or reasoning_effort, not both",
        ));
    }
    if let Some(effort) = object.get("reasoning_effort")
        && !is_valid_reasoning_effort(effort)
    {
        return Err(ApiError::invalid_request(
            "reasoning_effort must be one of none, minimal, low, medium, high, or xhigh",
        ));
    }
    if let Some(reasoning) = object.get("reasoning") {
        let total_output = object
            .get("max_completion_tokens")
            .or_else(|| object.get("max_tokens"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let valid = reasoning.as_object().is_some_and(|options| {
            let allowed_keys = options
                .keys()
                .all(|key| ["enabled", "effort", "max_tokens", "exclude"].contains(&key.as_str()));
            let has_control = options.contains_key("enabled")
                || options.contains_key("effort")
                || options.contains_key("max_tokens");
            let valid_exclude = options.get("exclude").is_none_or(Value::is_boolean);
            let valid_enabled = options.get("enabled").is_none_or(Value::is_boolean);
            let valid_effort = options.get("effort").is_none_or(is_valid_reasoning_effort);
            let valid_max_tokens = options.get("max_tokens").is_none_or(|value| {
                value
                    .as_i64()
                    .is_some_and(|budget| budget > 0 && budget < total_output)
            });
            let no_effort_and_budget_conflict =
                !(options.contains_key("effort") && options.contains_key("max_tokens"));
            let no_disabled_conflict = options.get("enabled") != Some(&Value::Bool(false))
                || (!options.contains_key("max_tokens")
                    && options
                        .get("effort")
                        .is_none_or(|value| value.as_str() == Some("none")));
            allowed_keys
                && has_control
                && valid_exclude
                && valid_enabled
                && valid_effort
                && valid_max_tokens
                && no_effort_and_budget_conflict
                && no_disabled_conflict
        });
        if !valid {
            return Err(ApiError::invalid_request(
                "Priced reasoning accepts enabled, effort (none/minimal/low/medium/high/xhigh), or a positive max_tokens budget below the total output limit, with an optional boolean exclude",
            ));
        }
    }
    Ok(())
}

fn is_valid_reasoning_effort(value: &Value) -> bool {
    matches!(
        value.as_str(),
        Some("none" | "minimal" | "low" | "medium" | "high" | "xhigh")
    )
}

pub(super) fn text_message(message: &Value) -> bool {
    message_shape(message, false)
}

fn priced_message(message: &Value) -> bool {
    message_shape(message, true)
}

fn message_shape(message: &Value, allow_images: bool) -> bool {
    let Some(message) = message.as_object() else {
        return false;
    };
    let role = message.get("role").and_then(Value::as_str);
    let fields: &[&str] = match role {
        Some("system" | "developer" | "user") => &["role", "content"],
        Some("assistant") => &["role", "content", "tool_calls", "reasoning_content"],
        Some("tool") => &["role", "content", "tool_call_id"],
        _ => return false,
    };
    if message.keys().any(|key| !fields.contains(&key.as_str())) {
        return false;
    }
    if role == Some("tool") && !nonempty_string(message.get("tool_call_id")) {
        return false;
    }
    if message
        .get("reasoning_content")
        .is_some_and(|value| !value.is_string())
    {
        return false;
    }
    let has_calls = match message.get("tool_calls") {
        None | Some(Value::Null) => false,
        Some(Value::Array(calls)) if !calls.is_empty() && calls.len() <= 128 => {
            if !calls.iter().all(function_call) {
                return false;
            }
            true
        }
        _ => return false,
    };
    message.get("content").is_some_and(|content| {
        text_content(content) || (allow_images && role == Some("user") && image_content(content))
    }) || (has_calls && message.get("content").is_none_or(Value::is_null))
}

/// The same bounded text shape is used for price and key-token admission.
/// Cache controls are metadata; the caller counts their serialized bytes too.
pub(super) fn text_content(content: &Value) -> bool {
    content.is_string()
        || content.as_array().is_some_and(|parts| {
            !parts.is_empty()
                && parts.iter().all(|part| {
                    part.as_object().is_some_and(|object| {
                        object
                            .keys()
                            .all(|key| ["type", "text", "cache_control"].contains(&key.as_str()))
                    }) && part.get("type").and_then(Value::as_str) == Some("text")
                        && part.get("text").is_some_and(Value::is_string)
                        && part
                            .get("cache_control")
                            .is_none_or(crate::guardrails::input::valid_message_cache_control)
                })
        })
}

/// Image input is billed in provider-reported prompt tokens. Additional media
/// modalities and hosted tools are not admitted through this token-only shape.
fn image_content(content: &Value) -> bool {
    content.as_array().is_some_and(|parts| {
        !parts.is_empty()
            && parts
                .iter()
                .all(|part| text_content(&Value::Array(vec![part.clone()])) || image_part(part))
    })
}

fn image_part(part: &Value) -> bool {
    use base64::Engine;
    let Some(part) = part.as_object() else {
        return false;
    };
    if part.get("type").and_then(Value::as_str) != Some("image_url")
        || part
            .keys()
            .any(|key| !["type", "image_url"].contains(&key.as_str()))
    {
        return false;
    }
    let Some(image) = part.get("image_url").and_then(Value::as_object) else {
        return false;
    };
    if image
        .keys()
        .any(|key| !["url", "detail"].contains(&key.as_str()))
        || image
            .get("detail")
            .is_some_and(|detail| !matches!(detail.as_str(), Some("auto" | "low" | "high")))
    {
        return false;
    }
    let Some(url) = image.get("url").and_then(Value::as_str) else {
        return false;
    };
    if let Some((header, encoded)) = url.split_once(',')
        && [
            "data:image/png;base64",
            "data:image/jpeg;base64",
            "data:image/webp;base64",
            "data:image/gif;base64",
        ]
        .contains(&header)
    {
        return !encoded.is_empty()
            && base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .is_ok();
    }
    // Niu forwards the URL; it never fetches caller-supplied image locations.
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

pub(super) fn has_image_input(body: &Value) -> bool {
    body.get("messages")
        .and_then(Value::as_array)
        .is_some_and(|messages| {
            messages.iter().any(|message| {
                message
                    .get("content")
                    .and_then(Value::as_array)
                    .is_some_and(|parts| {
                        parts.iter().any(|part| {
                            part.get("type").and_then(Value::as_str) == Some("image_url")
                        })
                    })
            })
        })
}

fn nonempty_string(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
}

fn function_call(call: &Value) -> bool {
    let Some(call) = call.as_object() else {
        return false;
    };
    let Some(function) = call.get("function").and_then(Value::as_object) else {
        return false;
    };
    call.keys()
        .all(|key| ["id", "type", "index", "function"].contains(&key.as_str()))
        && call.get("type").and_then(Value::as_str) == Some("function")
        && call
            .get("index")
            .is_none_or(|index| index.as_u64().is_some())
        && nonempty_string(call.get("id"))
        && function
            .keys()
            .all(|key| ["name", "arguments"].contains(&key.as_str()))
        && nonempty_string(function.get("name"))
        && function
            .get("arguments")
            .and_then(Value::as_str)
            .and_then(|arguments| serde_json::from_str::<Value>(arguments).ok())
            .is_some_and(|arguments| arguments.is_object())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_no_store_dsh_shape_on_priced_route() {
        let price = crate::config::RoutePricing {
            currency: "USD".into(),
            api_prompt_rate: 1,
            api_completion_rate: 1,
            cash_prompt_rate: 1,
            cash_completion_rate: 1,
            max_input_tokens: 4096,
            max_output_tokens: 128,
        };
        let mut body = json!({
            "model": "test",
            "messages": [{"role": "user", "content": "Reply OK."}],
            "store": false,
            "stream": true,
            "stream_options": {"include_usage": true},
            "max_completion_tokens": 64
        });
        validate_priced_request(&mut body, &price).unwrap();
        assert_eq!(body["store"], false);
    }

    #[test]
    fn accepts_bounded_deepseek_reasoning_in_tool_history() {
        let assistant = json!({"role":"assistant","content":null,
            "reasoning_content":"I should read the file.",
            "tool_calls":[{"id":"call_1","type":"function","function":{"name":"read","arguments":"{}"}}]});
        assert!(text_message(&assistant));
        let mut invalid = assistant.clone();
        invalid["reasoning_content"] = json!({"unbounded":"object"});
        assert!(!text_message(&invalid));
        let mut user = json!({"role":"user","content":"hi"});
        user["reasoning_content"] = json!("not an assistant");
        assert!(!text_message(&user));
    }

    #[test]
    fn validates_reasoning_and_reasoning_effort_on_priced_chat_routes() {
        let price = crate::config::RoutePricing {
            currency: "USD".into(),
            api_prompt_rate: 1,
            api_completion_rate: 1,
            cash_prompt_rate: 1,
            cash_completion_rate: 1,
            max_input_tokens: 4096,
            max_output_tokens: 256,
        };
        let base = |extra: Value| {
            let mut body = json!({
                "model": "qiniu/deepseek-v4.1-flash",
                "messages": [{"role": "user", "content": "hi"}],
                "max_completion_tokens": 128
            });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            body
        };

        for valid in [
            json!({"reasoning_effort": "none"}),
            json!({"reasoning_effort": "minimal"}),
            json!({"reasoning_effort": "low"}),
            json!({"reasoning_effort": "high"}),
            json!({"reasoning": {"enabled": false}}),
            json!({"reasoning": {"enabled": true, "exclude": true}}),
            json!({"reasoning": {"effort": "none"}}),
            json!({"reasoning": {"effort": "medium", "exclude": true}}),
            json!({"reasoning": {"max_tokens": 64, "exclude": false}}),
        ] {
            let mut body = base(valid.clone());
            assert!(
                validate_priced_request(&mut body, &price).is_ok(),
                "expected valid reasoning payload: {valid}"
            );
        }

        for invalid in [
            json!({"reasoning_effort": "extreme"}),
            json!({"reasoning_effort": true}),
            json!({"reasoning": {}}),
            json!({"reasoning": {"exclude": true}}),
            json!({"reasoning": {"max_tokens": 0}}),
            json!({"reasoning": {"max_tokens": 128}}),
            json!({"reasoning": {"enabled": false, "max_tokens": 32}}),
            json!({"reasoning": {"enabled": false, "effort": "low"}}),
            json!({"reasoning": {"effort": "low", "max_tokens": 32}}),
            json!({"reasoning": {"enabled": false}, "reasoning_effort": "none"}),
            json!({"reasoning": {"unknown": true}}),
        ] {
            let mut body = base(invalid.clone());
            assert!(
                validate_priced_request(&mut body, &price).is_err(),
                "expected invalid reasoning payload to fail: {invalid}"
            );
        }
    }
}
