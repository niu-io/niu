//! Bounded token-priced Chat shapes; shared capability validation runs first.
use crate::error::ApiError;
use serde_json::{Value, json};

pub(super) fn validate_priced_request(
    body: &mut Value,
    price: &crate::config::RoutePricing,
    catalog_max_completion: Option<u64>,
) -> Result<(), ApiError> {
    let object = body
        .as_object_mut()
        .ok_or_else(|| ApiError::invalid_request("Expected a JSON object"))?;
    // Reject only genuinely unsupported billed/server features explicitly, naming the offending field.
    const UNSUPPORTED_PRICED_FIELDS: &[(&str, &str)] = &[
        (
            "audio",
            "Unsupported field 'audio': audio output is not supported on priced Chat routes",
        ),
        (
            "web_search_options",
            "Unsupported field 'web_search_options': hosted web search is not supported on priced Chat routes",
        ),
        (
            "functions",
            "Unsupported field 'functions': use the standard 'tools' array with type 'function' instead",
        ),
        (
            "function_call",
            "Unsupported field 'function_call': use 'tool_choice' instead",
        ),
    ];
    for (field, message) in UNSUPPORTED_PRICED_FIELDS {
        if object.get(*field).is_some_and(|v| !v.is_null()) {
            return Err(ApiError::invalid_request(message));
        }
    }
    const NULLABLE_OPTIONAL: &[&str] = &[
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
        "include_reasoning",
        "top_k",
        "min_p",
        "repetition_penalty",
        "metadata",
        "provider",
        "transforms",
        "route",
        "modalities",
        "image_config",
        "prompt_cache_key",
        "service_tier",
        "logprobs",
        "top_logprobs",
        "logit_bias",
        "usage",
        "chat_template_kwargs",
    ];
    for key in NULLABLE_OPTIONAL {
        if object.get(*key).is_some_and(Value::is_null) {
            object.remove(*key);
        }
    }
    if object.get("n").is_some_and(|v| v.as_u64() != Some(1)) {
        return Err(ApiError::invalid_request(
            "Invalid field 'n': priced Chat routes currently support n = 1",
        ));
    }
    if object
        .get("parallel_tool_calls")
        .is_some_and(|value| !value.is_boolean())
    {
        return Err(ApiError::invalid_request(
            "Invalid field 'parallel_tool_calls': expected a boolean",
        ));
    }
    let Some(messages) = object.get("messages").and_then(Value::as_array) else {
        return Err(ApiError::invalid_request(
            "Invalid field 'messages': expected a non-empty array of message objects",
        ));
    };
    if messages.is_empty() {
        return Err(ApiError::invalid_request(
            "Invalid field 'messages': must contain at least one message",
        ));
    }
    for (idx, message) in messages.iter().enumerate() {
        if !priced_message(message) {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("<missing>");
            return Err(ApiError::invalid_request_owned(format!(
                "Invalid message at messages[{idx}] (role={role}): unsupported message shape or content part on priced Chat route"
            )));
        }
    }
    // Separate transport size limits from token-budget admission: never compare
    // raw base64 image UTF-8 bytes 1:1 against max_input_tokens.
    let estimated_tokens = estimate_chat_input_tokens(object)?;
    if price.max_input_tokens <= 0 || estimated_tokens > price.max_input_tokens as u128 {
        return Err(ApiError::invalid_request_owned(format!(
            "Estimated Chat input ({estimated_tokens} tokens) exceeds the route's max_input_tokens limit ({})",
            price.max_input_tokens
        )));
    }
    if object.contains_key("max_tokens") && object.contains_key("max_completion_tokens") {
        return Err(ApiError::invalid_request(
            "Specify only one of 'max_tokens' or 'max_completion_tokens'",
        ));
    }
    if object.get("stream") == Some(&Value::Bool(true)) {
        if object
            .get("stream_options")
            .is_some_and(|value| !value.is_object())
        {
            return Err(ApiError::invalid_request(
                "Invalid field 'stream_options': expected a JSON object",
            ));
        }
        // Financial settlement requires final usage even when the caller omitted
        // stream_options or passed include_usage: false. Override internally instead
        // of failing standard SDK callers with HTTP 400.
        match object
            .get_mut("stream_options")
            .and_then(Value::as_object_mut)
        {
            Some(opts) => {
                opts.insert("include_usage".into(), Value::Bool(true));
            }
            None => {
                object.insert("stream_options".into(), json!({"include_usage": true}));
            }
        }
    }
    let output_field = if object.contains_key("max_completion_tokens") {
        Some("max_completion_tokens")
    } else if object.contains_key("max_tokens") {
        Some("max_tokens")
    } else {
        None
    };
    let effective_max_output = price.effective_max_output_tokens(catalog_max_completion);
    if let Some(field) = output_field {
        let Some(requested) = object.get(field).and_then(Value::as_i64).filter(|&v| v > 0) else {
            return Err(ApiError::invalid_request_owned(format!(
                "Invalid field '{field}': must be a positive integer"
            )));
        };
        if requested > effective_max_output {
            // Clamp to the route's effective max_output_tokens instead of rejecting
            // standard OpenAI/OpenRouter/Pi SDK defaults (e.g. 16384/32768) with 400.
            object.insert(field.into(), json!(effective_max_output));
        }
    } else {
        // Bound auto-injected max_completion_tokens by remaining context capacity so
        // models with very large output windows (e.g. 943K in 1M context) never
        // trigger upstream input+output > context rejections when callers omit max_tokens.
        let remaining_context = price
            .max_input_tokens
            .saturating_sub(estimated_tokens.min(i64::MAX as u128) as i64)
            .max(1);
        object.insert(
            "max_completion_tokens".into(),
            json!(effective_max_output.min(remaining_context)),
        );
    }
    if let Some(include_reasoning) = object.get("include_reasoning")
        && !include_reasoning.is_boolean()
    {
        return Err(ApiError::invalid_request(
            "include_reasoning must be a boolean",
        ));
    }
    if let Some(top_k) = object.get("top_k")
        && !top_k.as_i64().is_some_and(|v| (1..=10_000).contains(&v))
    {
        return Err(ApiError::invalid_request(
            "top_k must be an integer between 1 and 10000",
        ));
    }
    if let Some(min_p) = object.get("min_p")
        && !min_p
            .as_f64()
            .is_some_and(|v| v.is_finite() && (0.0..=1.0).contains(&v))
    {
        return Err(ApiError::invalid_request(
            "min_p must be a number between 0 and 1",
        ));
    }
    if let Some(rep) = object.get("repetition_penalty")
        && !rep
            .as_f64()
            .is_some_and(|v| v.is_finite() && (0.0..=2.0).contains(&v))
    {
        return Err(ApiError::invalid_request(
            "repetition_penalty must be a number between 0 and 2",
        ));
    }
    if let Some(metadata) = object.get("metadata")
        && !metadata.as_object().is_some_and(|map| {
            map.len() <= 32
                && map.iter().all(|(k, v)| {
                    k.len() <= 128
                        && crate::inference_schema::json_serialized_len_within(v, 1024).is_ok()
                })
        })
    {
        return Err(ApiError::invalid_request(
            "Invalid field 'metadata': expected a bounded JSON object",
        ));
    }
    if let Some(provider) = object.get("provider")
        && (!provider.is_object()
            || !crate::inference_schema::json_serialized_len_within(provider, 4096).is_ok())
    {
        return Err(ApiError::invalid_request(
            "provider routing preference must be a bounded JSON object",
        ));
    }
    if let Some(transforms) = object.get("transforms")
        && !transforms.as_array().is_some_and(|items| {
            items.len() <= 8
                && items
                    .iter()
                    .all(|v| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 64))
        })
    {
        return Err(ApiError::invalid_request(
            "transforms must be an array of up to 8 transform names",
        ));
    }
    if let Some(route) = object.get("route")
        && !route
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 64)
    {
        return Err(ApiError::invalid_request(
            "route must be a non-empty string",
        ));
    }
    validate_chat_image_output_options(object)?;
    merge_compatible_reasoning_fields(object)?;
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
                    .is_some_and(|budget| budget >= 0 && budget < total_output)
            });
            let no_effort_and_budget_conflict =
                !(options.contains_key("effort") && options.contains_key("max_tokens"));
            let no_disabled_conflict = options.get("enabled") != Some(&Value::Bool(false))
                || (options
                    .get("max_tokens")
                    .is_none_or(|value| value.as_i64() == Some(0))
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
                "Priced reasoning accepts enabled, effort (none/minimal/low/medium/high/xhigh), or a non-negative max_tokens budget below the total output limit, with an optional boolean exclude",
            ));
        }
    }
    normalize_reasoning_zero_budget(object);
    Ok(())
}

/// Normalize OpenRouter/OpenAI drop-in Chat fields before upstream dispatch:
/// - `reasoning: { max_tokens: 0 }` -> `{ enabled: false }` (preserving `exclude`)
/// - Strip OpenRouter routing hints (`provider`, `route`, and non-OpenRouter `transforms`)
///   so Niu preserves its own routing control while unmodified OpenRouter clients get 200 OK
/// - Strip benign reasoning-disable hints (`enabled: false`, `effort: "none"`,
///   `reasoning_effort: "none"`, `include_reasoning: false`) when a route explicitly
///   declares non-empty `supported_parameters` without reasoning support.
pub(super) fn normalize_openai_compatible_chat_request(
    body: &mut Value,
    model: &crate::config::ModelConfig,
) {
    let Some(object) = body.as_object_mut() else {
        return;
    };
    let _ = merge_compatible_reasoning_fields(object);
    normalize_reasoning_zero_budget(object);
    object.remove("provider");
    object.remove("route");
    if model.provider != "openrouter" {
        object.remove("transforms");
    }
    let explicitly_non_reasoning = !model.catalog.supported_parameters.is_empty()
        && !model.catalog.supported_parameters.iter().any(|p| {
            p.eq_ignore_ascii_case("reasoning") || p.eq_ignore_ascii_case("include_reasoning")
        });
    if explicitly_non_reasoning {
        let reasoning_is_disable = object
            .get("reasoning")
            .and_then(Value::as_object)
            .is_some_and(|opts| {
                opts.get("enabled") == Some(&Value::Bool(false))
                    || opts.get("effort").and_then(Value::as_str) == Some("none")
                    || opts.get("max_tokens").and_then(Value::as_i64) == Some(0)
            });
        if reasoning_is_disable {
            object.remove("reasoning");
        }
        if object.get("reasoning_effort").and_then(Value::as_str) == Some("none") {
            object.remove("reasoning_effort");
        }
        if object.get("include_reasoning") == Some(&Value::Bool(false)) {
            object.remove("include_reasoning");
        }
    }
}

fn normalize_reasoning_zero_budget(object: &mut serde_json::Map<String, Value>) {
    if let Some(opts) = object.get_mut("reasoning").and_then(Value::as_object_mut)
        && opts.get("max_tokens").and_then(Value::as_i64) == Some(0)
    {
        opts.remove("max_tokens");
        opts.insert("enabled".into(), Value::Bool(false));
    }
}

pub(super) fn requests_image_output(body: &Value) -> bool {
    body.get("image_config").is_some_and(|v| !v.is_null())
        || body
            .get("modalities")
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("image")))
}

pub(super) fn validate_aspect_ratio(value: &str) -> bool {
    let Some((w, h)) = value.split_once(':') else {
        return false;
    };
    !w.is_empty()
        && !h.is_empty()
        && w.len() <= 3
        && h.len() <= 3
        && w.bytes().all(|b| b.is_ascii_digit())
        && h.bytes().all(|b| b.is_ascii_digit())
        && w.parse::<u16>().is_ok_and(|n| n > 0)
        && h.parse::<u16>().is_ok_and(|n| n > 0)
}

pub(super) fn validate_image_size(value: &str) -> bool {
    if matches!(value, "0.5K" | "1K" | "2K" | "4K" | "auto") {
        return true;
    }
    let Some((w, h)) = value.split_once('x') else {
        return false;
    };
    !w.is_empty()
        && !h.is_empty()
        && w.len() <= 4
        && h.len() <= 4
        && w.bytes().all(|b| b.is_ascii_digit())
        && h.bytes().all(|b| b.is_ascii_digit())
        && w.parse::<u16>().is_ok_and(|n| (64..=8192).contains(&n))
        && h.parse::<u16>().is_ok_and(|n| (64..=8192).contains(&n))
}

pub(super) fn validate_chat_image_output_options(
    object: &serde_json::Map<String, Value>,
) -> Result<(), ApiError> {
    if let Some(modalities) = object.get("modalities").filter(|v| !v.is_null()) {
        let items = modalities.as_array().ok_or_else(|| {
            ApiError::invalid_request("modalities must be an array of 'text' and/or 'image'")
        })?;
        if items.is_empty() || items.len() > 2 {
            return Err(ApiError::invalid_request(
                "modalities must contain 1 or 2 items from ['text', 'image']",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let Some(kind) = item.as_str() else {
                return Err(ApiError::invalid_request(
                    "modalities entries must be strings ('text' or 'image')",
                ));
            };
            if !matches!(kind, "text" | "image") || !seen.insert(kind) {
                return Err(ApiError::invalid_request(
                    "modalities supports unique values from ['text', 'image']",
                ));
            }
        }
    }
    if let Some(config) = object.get("image_config").filter(|v| !v.is_null()) {
        let cfg = config
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("image_config must be a JSON object"))?;
        if cfg
            .keys()
            .any(|k| !["aspect_ratio", "image_size"].contains(&k.as_str()))
        {
            return Err(ApiError::invalid_request(
                "image_config only accepts aspect_ratio and image_size",
            ));
        }
        if let Some(ar) = cfg.get("aspect_ratio").filter(|v| !v.is_null())
            && !ar.as_str().is_some_and(validate_aspect_ratio)
        {
            return Err(ApiError::invalid_request(
                "image_config.aspect_ratio must be a positive W:H ratio such as '16:9' or '1:1'",
            ));
        }
        if let Some(size) = cfg.get("image_size").filter(|v| !v.is_null())
            && !size.as_str().is_some_and(validate_image_size)
        {
            return Err(ApiError::invalid_request(
                "image_config.image_size must be '0.5K', '1K', '2K', '4K', or WxH dimensions",
            ));
        }
    }
    Ok(())
}

/// Merge compatible `reasoning` and `reasoning_effort` fields into a single
/// canonical `reasoning` object (dropping top-level `reasoning_effort`), while
/// rejecting genuinely contradictory combinations (such as `enabled: false` with
/// `reasoning_effort: "high"`, `enabled: true` with `reasoning_effort: "none"`,
/// or mismatched `reasoning.effort` vs `reasoning_effort`).
fn merge_compatible_reasoning_fields(
    object: &mut serde_json::Map<String, Value>,
) -> Result<(), ApiError> {
    if object.get("reasoning").is_some_and(Value::is_null) {
        object.remove("reasoning");
    }
    if object.get("reasoning_effort").is_some_and(Value::is_null) {
        object.remove("reasoning_effort");
    }
    if !(object.contains_key("reasoning") && object.contains_key("reasoning_effort")) {
        return Ok(());
    }
    let effort_val = object.remove("reasoning_effort").unwrap_or(Value::Null);
    if !is_valid_reasoning_effort(&effort_val) {
        return Err(ApiError::invalid_request(
            "reasoning_effort must be one of none, minimal, low, medium, high, or xhigh",
        ));
    }
    let effort_str = effort_val.as_str().unwrap_or_default();
    let Some(reasoning_obj) = object.get_mut("reasoning").and_then(Value::as_object_mut) else {
        return Err(ApiError::invalid_request(
            "Priced reasoning must be a JSON object",
        ));
    };
    if let Some(existing_budget) = reasoning_obj.get("max_tokens") {
        if existing_budget.as_i64() == Some(0) && effort_str.eq_ignore_ascii_case("none") {
            return Ok(());
        }
        return Err(ApiError::invalid_request(
            "Conflicting reasoning.max_tokens and reasoning_effort",
        ));
    }
    if let Some(existing_effort) = reasoning_obj.get("effort") {
        if existing_effort
            .as_str()
            .is_some_and(|e| e.eq_ignore_ascii_case(effort_str))
        {
            return Ok(());
        }
        return Err(ApiError::invalid_request(
            "Conflicting reasoning.effort and reasoning_effort values",
        ));
    }
    if reasoning_obj.get("enabled") == Some(&Value::Bool(false))
        && !effort_str.eq_ignore_ascii_case("none")
    {
        return Err(ApiError::invalid_request(
            "Conflicting reasoning.enabled: false with non-none reasoning_effort",
        ));
    }
    if reasoning_obj.get("enabled") == Some(&Value::Bool(true))
        && effort_str.eq_ignore_ascii_case("none")
    {
        return Err(ApiError::invalid_request(
            "Conflicting reasoning.enabled: true with reasoning_effort: none",
        ));
    }
    reasoning_obj.insert("effort".to_owned(), effort_val);
    Ok(())
}

fn is_valid_reasoning_effort(value: &Value) -> bool {
    matches!(
        value.as_str(),
        Some("none" | "minimal" | "low" | "medium" | "high" | "xhigh")
    )
}

#[cfg(test)]
pub(super) fn text_message(message: &Value) -> bool {
    message_shape(message, false)
}

fn priced_message(message: &Value) -> bool {
    message_shape(message, true)
}

fn estimate_chat_input_tokens(object: &serde_json::Map<String, Value>) -> Result<u128, ApiError> {
    const TOKENS_PER_IMAGE_PART: u128 = 1_024;
    let mut text_bytes: u128 = 0;
    let mut image_count: u128 = 0;

    if let Some(messages) = object.get("messages").and_then(Value::as_array) {
        for message in messages {
            if let Some(content) = message.get("content").and_then(Value::as_array) {
                for part in content {
                    if part.get("type").and_then(Value::as_str) == Some("image_url") {
                        image_count = image_count.saturating_add(1);
                    } else {
                        let len = crate::inference_schema::json_serialized_len(part)
                            .map_err(|_| ApiError::invalid_request("Invalid priced Chat input"))?;
                        text_bytes = text_bytes.saturating_add(len as u128);
                    }
                }
                if let Some(msg_obj) = message.as_object() {
                    for (k, v) in msg_obj {
                        if k != "content" {
                            let len =
                                crate::inference_schema::json_serialized_len(v).map_err(|_| {
                                    ApiError::invalid_request("Invalid priced Chat input")
                                })?;
                            text_bytes = text_bytes.saturating_add(len as u128);
                        }
                    }
                }
            } else {
                let len = crate::inference_schema::json_serialized_len(message)
                    .map_err(|_| ApiError::invalid_request("Invalid priced Chat input"))?;
                text_bytes = text_bytes.saturating_add(len as u128);
            }
        }
    }
    for field in [
        "response_format",
        "tools",
        "tool_choice",
        "parallel_tool_calls",
    ] {
        if let Some(value) = object.get(field) {
            let len = crate::inference_schema::json_serialized_len(value)
                .map_err(|_| ApiError::invalid_request("Invalid priced Chat input"))?;
            text_bytes = text_bytes.saturating_add(len as u128);
        }
    }
    let text_tokens = text_bytes.div_ceil(2);
    Ok(text_tokens.saturating_add(image_count.saturating_mul(TOKENS_PER_IMAGE_PART)))
}

fn message_shape(message: &Value, allow_images: bool) -> bool {
    let Some(message) = message.as_object() else {
        return false;
    };
    let role = message.get("role").and_then(Value::as_str);
    if !matches!(
        role,
        Some("system" | "developer" | "user" | "assistant" | "tool")
    ) {
        return false;
    }
    if message.get("audio").is_some_and(|v| !v.is_null()) {
        return false;
    }
    if role == Some("tool") && !nonempty_string(message.get("tool_call_id")) {
        return false;
    }
    if message
        .get("name")
        .is_some_and(|v| !v.is_null() && !v.is_string())
    {
        return false;
    }
    if message
        .get("reasoning_content")
        .is_some_and(|value| !value.is_null() && (role != Some("assistant") || !value.is_string()))
    {
        return false;
    }
    if message
        .get("refusal")
        .is_some_and(|value| !value.is_null() && !value.is_string())
    {
        return false;
    }
    let has_calls = match message.get("tool_calls") {
        None | Some(Value::Null) => false,
        Some(Value::Array(calls)) if calls.is_empty() => false,
        Some(Value::Array(calls)) if calls.len() <= 128 => {
            if !calls.iter().all(function_call) {
                return false;
            }
            true
        }
        _ => return false,
    };
    let image_role_allowed = allow_images && matches!(role, Some("user" | "tool"));
    let has_valid_content = message.get("content").is_some_and(|content| {
        (content.is_null() && role == Some("assistant"))
            || text_content(content)
            || (image_role_allowed && image_content(content))
    });
    has_valid_content
        || (role == Some("assistant")
            && (has_calls || message.get("refusal").is_some_and(Value::is_string))
            && message.get("content").is_none_or(Value::is_null))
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
    call.get("type").and_then(Value::as_str) == Some("function")
        && call
            .get("index")
            .is_none_or(|index| index.is_null() || index.as_u64().is_some())
        && nonempty_string(call.get("id"))
        && nonempty_string(function.get("name"))
        && function.get("arguments").is_some_and(Value::is_string)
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
            max_output_tokens: Some(128),
        };
        let mut body = json!({
            "model": "test",
            "messages": [{"role": "user", "content": "Reply OK."}],
            "store": false,
            "stream": true,
            "stream_options": {"include_usage": true},
            "max_completion_tokens": 64
        });
        validate_priced_request(&mut body, &price, None).unwrap();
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
            max_output_tokens: Some(256),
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
            json!({"reasoning": {"max_tokens": 0}}),
            json!({"reasoning": {"max_tokens": 0, "exclude": true}}),
            json!({"reasoning": {"enabled": false, "max_tokens": 0}}),
            json!({"reasoning": {"enabled": true, "exclude": true}}),
            json!({"reasoning": {"effort": "none"}}),
            json!({"reasoning": {"effort": "medium", "exclude": true}}),
            json!({"reasoning": {"max_tokens": 64, "exclude": false}}),
            json!({"reasoning": {"enabled": true}, "reasoning_effort": "medium"}),
            json!({"reasoning": {"enabled": false}, "reasoning_effort": "none"}),
            json!({"reasoning": {"effort": "low", "exclude": true}, "reasoning_effort": "low"}),
            json!({"reasoning": {"exclude": true}, "reasoning_effort": "high"}),
            json!({"reasoning": {"max_tokens": 0}, "reasoning_effort": "none"}),
            json!({"include_reasoning": false, "provider": {"allow_fallbacks": true}, "transforms": ["middle-out"], "route": "fallback", "metadata": {"app": "decken"}}),
        ] {
            let mut body = base(valid.clone());
            assert!(
                validate_priced_request(&mut body, &price, None).is_ok(),
                "expected valid reasoning payload: {valid}"
            );
        }

        // Compatible reasoning + reasoning_effort merges cleanly and drops top-level reasoning_effort.
        let mut merged =
            base(json!({"reasoning": {"enabled": true}, "reasoning_effort": "medium"}));
        validate_priced_request(&mut merged, &price, None).unwrap();
        assert!(merged.get("reasoning_effort").is_none());
        assert_eq!(
            merged["reasoning"],
            json!({"enabled": true, "effort": "medium"})
        );

        // max_tokens: 0 normalizes cleanly to enabled: false while preserving exclude.
        let mut zero_budget = base(json!({"reasoning": {"max_tokens": 0, "exclude": true}}));
        validate_priced_request(&mut zero_budget, &price, None).unwrap();
        assert_eq!(
            zero_budget["reasoning"],
            json!({"enabled": false, "exclude": true})
        );

        for invalid in [
            json!({"reasoning_effort": "extreme"}),
            json!({"reasoning_effort": true}),
            json!({"reasoning": {}}),
            json!({"reasoning": {"exclude": true}}),
            json!({"reasoning": {"max_tokens": -1}}),
            json!({"reasoning": {"max_tokens": 128}}),
            json!({"reasoning": {"enabled": false, "max_tokens": 32}}),
            json!({"reasoning": {"enabled": false, "effort": "low"}}),
            json!({"reasoning": {"effort": "low", "max_tokens": 32}}),
            json!({"reasoning": {"enabled": false}, "reasoning_effort": "low"}),
            json!({"reasoning": {"enabled": true}, "reasoning_effort": "none"}),
            json!({"reasoning": {"effort": "low"}, "reasoning_effort": "high"}),
            json!({"reasoning": {"max_tokens": 32}, "reasoning_effort": "low"}),
            json!({"reasoning": {"unknown": true}}),
            json!({"include_reasoning": "no"}),
        ] {
            let mut body = base(invalid.clone());
            assert!(
                validate_priced_request(&mut body, &price, None).is_err(),
                "expected invalid reasoning payload to fail: {invalid}"
            );
        }
    }
}
