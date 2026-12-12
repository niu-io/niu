#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use crate::error::ApiError;
use crate::inference_schema::json_serialized_len_within;
use serde_json::Value;
use std::collections::HashSet;

const MAX_TOOL_COUNT: usize = 512;
const MAX_INPUT_ITEMS: usize = 8192;
const MAX_PARTS_PER_ITEM: usize = 2048;
const MAX_TEXT_ONLY_BYTES: usize = 32 * 1024 * 1024;
const MAX_MEDIA_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOOL_ARG_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOOL_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENCRYPTED_REASONING_BYTES: usize = 16 * 1024 * 1024;
const MAX_URL_BYTES: usize = 8192;
const BOUNDED_MEDIA_TOKEN_ESTIMATE: usize = 1024;

#[derive(Clone, Default)]
pub struct ResponsesOutputValidator;

impl ResponsesOutputValidator {
    /// Transport-level Responses envelope check under the Pass-Through Charter:
    /// verify the upstream returned a valid terminal Responses envelope without
    /// confiscating billed responses on offline JSON Schema / tool mismatches or
    /// newer output item / part types (such as `compaction`, `executableCode`,
    /// `inlineData`, or `thoughtSignature`).
    pub fn valid(&self, response: &Value) -> bool {
        if !terminal_responses_response(response) {
            return false;
        }
        let Some(output) = response.get("output").and_then(Value::as_array) else {
            return false;
        };
        for item in output {
            let Some(item_obj) = item.as_object() else {
                return false;
            };
            match item_obj.get("type").and_then(Value::as_str) {
                Some("message") => {
                    if let Some(content) = item_obj.get("content") {
                        let Some(parts) = content.as_array() else {
                            return false;
                        };
                        for part in parts {
                            let Some(part_obj) = part.as_object() else {
                                return false;
                            };
                            match part_obj.get("type").and_then(Value::as_str) {
                                Some("output_text") => {
                                    if !part_obj.get("text").is_some_and(Value::is_string) {
                                        return false;
                                    }
                                }
                                Some("refusal")
                                    if !part_obj.get("refusal").is_some_and(Value::is_string) =>
                                {
                                    return false;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Some("function_call") => {
                    let has_id = item_obj
                        .get("call_id")
                        .or_else(|| item_obj.get("id"))
                        .and_then(Value::as_str)
                        .is_some_and(|id| !id.trim().is_empty());
                    let has_name = item_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|name| !name.is_empty());
                    let has_args = item_obj.get("arguments").is_some_and(Value::is_string);
                    if !has_id || !has_name || !has_args {
                        return false;
                    }
                }
                Some("reasoning")
                    if item_obj
                        .get("summary")
                        .is_some_and(|summary| !summary.is_null() && !summary.is_array()) =>
                {
                    return false;
                }
                // Pass through newer/provider-specific output item types faithfully.
                _ => {}
            }
        }
        true
    }
}

pub(crate) fn terminal_responses_response(response: &Value) -> bool {
    response
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.trim().is_empty())
        && response.get("object").and_then(Value::as_str) == Some("response")
        && matches!(
            response.get("status").and_then(Value::as_str),
            Some("completed" | "incomplete")
        )
        && response.get("error").is_none_or(Value::is_null)
        && response.get("output").is_some_and(Value::is_array)
}

pub struct ValidatedResponsesRequest {
    pub input_bytes: usize,
    #[cfg(test)]
    pub max_output_tokens: Option<i64>,
    #[allow(dead_code)]
    pub has_vision: bool,
    pub has_image: bool,
    pub has_tools: bool,
    pub has_tool_history: bool,
    pub has_structured_output: bool,
    pub has_reasoning: bool,
    pub reasoning_disabled: bool,
    pub output_validator: ResponsesOutputValidator,
}

#[cfg(test)]
pub(crate) fn validate(
    body: &mut Value,
    price: Option<&crate::config::RoutePricing>,
) -> Result<ValidatedResponsesRequest, ApiError> {
    validate_with_catalog(body, price, None)
}

pub(crate) fn validate_with_catalog(
    body: &mut Value,
    price: Option<&crate::config::RoutePricing>,
    catalog_max_completion: Option<u64>,
) -> Result<ValidatedResponsesRequest, ApiError> {
    let object = body
        .as_object_mut()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;

    // Reject only genuinely unsupported stateful / server-stored Responses fields,
    // naming the exact offending field. All standard OpenAI / Codex CLI / Pi
    // pass-through fields (`include`, `prompt_cache_key`, `prompt_cache_retention`,
    // `service_tier`, `safety_identifier`, `max_tool_calls`, `top_logprobs`,
    // `stream_options`, etc.) are preserved.
    for (key, msg) in [
        (
            "previous_response_id",
            "Field 'previous_response_id' is not supported; stateful Responses require server-side state — pass self-contained input items instead",
        ),
        (
            "conversation",
            "Field 'conversation' is not supported; stateful Responses require server-side state — pass self-contained input items instead",
        ),
        (
            "background",
            "Field 'background' is not supported; background Responses require server-side state",
        ),
        (
            "prompt",
            "Field 'prompt' is not supported; server-stored prompt templates are unavailable",
        ),
    ] {
        if object.get(key).is_some_and(|v| !v.is_null() && v != false) {
            return Err(ApiError::invalid_request(msg));
        }
    }
    if object
        .get("store")
        .is_some_and(|value| !value.is_null() && value != &Value::Bool(false))
    {
        return Err(ApiError::invalid_request(
            "Field 'store' must be false; stored Responses are not supported",
        ));
    }
    if object
        .get("stream")
        .is_some_and(|v| !v.is_null() && !v.is_boolean())
    {
        return Err(ApiError::invalid_request("stream must be a boolean"));
    }
    if let Some(truncation) = object.get("truncation").filter(|v| !v.is_null())
        && !matches!(truncation.as_str(), Some("disabled" | "auto"))
    {
        return Err(ApiError::invalid_request(
            "truncation must be 'disabled' or 'auto'",
        ));
    }

    let instructions_bytes = match object.get("instructions") {
        None | Some(Value::Null) => 0,
        Some(Value::String(instructions)) => instructions.len(),
        _ => return Err(ApiError::invalid_request("instructions must be a string")),
    };
    if object
        .get("user")
        .filter(|v| !v.is_null())
        .is_some_and(|user| user.as_str().is_none_or(|user| user.len() > 512))
    {
        return Err(ApiError::invalid_request(
            "user must be a string of at most 512 bytes",
        ));
    }
    if object
        .get("metadata")
        .filter(|v| !v.is_null())
        .is_some_and(|metadata| {
            metadata.as_object().is_none_or(|metadata| {
                metadata.len() > 64
                    || metadata.iter().any(|(key, value)| {
                        key.len() > 128 || value.as_str().is_none_or(|value| value.len() > 2048)
                    })
            })
        })
    {
        return Err(ApiError::invalid_request(
            "metadata must contain bounded string key-value pairs",
        ));
    }
    for (name, minimum, maximum) in [("temperature", 0.0, 2.0), ("top_p", 0.0, 1.0)] {
        if object
            .get(name)
            .filter(|v| !v.is_null())
            .is_some_and(|value| {
                value
                    .as_f64()
                    .is_none_or(|value| !value.is_finite() || !(minimum..=maximum).contains(&value))
            })
        {
            return Err(ApiError::invalid_request(
                "temperature or top_p is outside its supported range",
            ));
        }
    }

    let mut declared_tools = HashSet::new();
    let has_tools = if let Some(tools_value) = object.get("tools").filter(|v| !v.is_null()) {
        let tools = tools_value
            .as_array()
            .filter(|tools| tools.len() <= MAX_TOOL_COUNT)
            .ok_or_else(|| {
                ApiError::invalid_request("tools must be an array of at most 512 function tools")
            })?;
        declared_tools = validate_tool_scope(tools, true)?;
        !tools.is_empty()
    } else {
        false
    };

    if let Some(parallel) = object.get("parallel_tool_calls").filter(|v| !v.is_null())
        && !parallel.is_boolean()
    {
        return Err(ApiError::invalid_request(
            "parallel_tool_calls must be a boolean",
        ));
    }

    if let Some(choice) = object.get("tool_choice").filter(|v| !v.is_null()) {
        match choice {
            Value::String(mode) => {
                if !matches!(mode.as_str(), "none" | "auto" | "required") {
                    return Err(ApiError::invalid_request(
                        "tool_choice string must be 'none', 'auto', or 'required'",
                    ));
                }
            }
            Value::Object(choice_obj) => {
                if choice_obj.get("type").and_then(Value::as_str) == Some("function") {
                    let name = choice_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| declared_tools.contains(*name))
                        .ok_or_else(|| {
                            ApiError::invalid_request(
                                "tool_choice name must match a declared function tool",
                            )
                        })?;
                    let _ = name;
                }
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "tool_choice must be a mode string or selector object",
                ));
            }
        }
    }

    let has_structured_output = if let Some(text) = object.get("text").filter(|v| !v.is_null()) {
        let text_obj = text
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("text must be a JSON object"))?;
        if let Some(verbosity) = text_obj.get("verbosity").filter(|v| !v.is_null())
            && verbosity.as_str().is_none_or(str::is_empty)
        {
            return Err(ApiError::invalid_request(
                "text.verbosity must be a non-empty string",
            ));
        }
        if let Some(format) = text_obj.get("format").filter(|v| !v.is_null()) {
            let format_obj = format
                .as_object()
                .ok_or_else(|| ApiError::invalid_request("text.format must be a JSON object"))?;
            match format_obj.get("type").and_then(Value::as_str) {
                Some("text") => false,
                Some("json_object") => true,
                Some("json_schema") => {
                    if format_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .is_none_or(|name| !validate_identifier(name))
                    {
                        return Err(ApiError::invalid_request(
                            "text.format.name must be a non-empty ASCII identifier",
                        ));
                    }
                    if format_obj
                        .get("description")
                        .filter(|v| !v.is_null())
                        .is_some_and(|desc| !desc.is_string())
                    {
                        return Err(ApiError::invalid_request(
                            "text.format.description must be a string",
                        ));
                    }
                    if format_obj
                        .get("strict")
                        .filter(|v| !v.is_null())
                        .is_some_and(|v| !v.is_boolean())
                    {
                        return Err(ApiError::invalid_request(
                            "text.format.strict must be a boolean",
                        ));
                    }
                    if !format_obj.get("schema").is_some_and(Value::is_object) {
                        return Err(ApiError::invalid_request(
                            "text.format.schema must be a JSON Schema object",
                        ));
                    }
                    true
                }
                Some(other) if !other.is_empty() => false,
                _ => {
                    return Err(ApiError::invalid_request(
                        "text.format.type must be a non-empty string",
                    ));
                }
            }
        } else {
            false
        }
    } else {
        false
    };

    if let Some(effort) = object.remove("reasoning_effort")
        && !effort.is_null()
    {
        let Some(effort_str) = effort.as_str().filter(|s| !s.trim().is_empty()) else {
            return Err(ApiError::invalid_request(
                "reasoning_effort must be a non-empty string",
            ));
        };
        if let Some(existing_reasoning) = object.get_mut("reasoning").filter(|v| !v.is_null()) {
            let reasoning_obj = existing_reasoning
                .as_object_mut()
                .ok_or_else(|| ApiError::invalid_request("reasoning must be a JSON object"))?;
            if let Some(existing_budget) = reasoning_obj.get("max_tokens").filter(|v| !v.is_null())
            {
                if !(existing_budget.as_i64() == Some(0) && effort_str.eq_ignore_ascii_case("none"))
                {
                    return Err(ApiError::invalid_request(
                        "Conflicting reasoning.max_tokens and reasoning_effort",
                    ));
                }
            } else if let Some(existing_effort) =
                reasoning_obj.get("effort").filter(|v| !v.is_null())
            {
                if !existing_effort
                    .as_str()
                    .is_some_and(|e| e.eq_ignore_ascii_case(effort_str))
                {
                    return Err(ApiError::invalid_request(
                        "Conflicting reasoning.effort and reasoning_effort values",
                    ));
                }
            } else {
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
                reasoning_obj.insert("effort".into(), effort);
            }
        } else {
            object.insert("reasoning".into(), serde_json::json!({ "effort": effort }));
        }
    }

    let (has_reasoning, reasoning_disabled) =
        if let Some(reasoning) = object.get_mut("reasoning").filter(|v| !v.is_null()) {
            let reasoning_obj = reasoning
                .as_object_mut()
                .ok_or_else(|| ApiError::invalid_request("reasoning must be a JSON object"))?;
            if let Some(effort) = reasoning_obj.get("effort").filter(|v| !v.is_null())
                && effort.as_str().is_none_or(|s| s.trim().is_empty())
            {
                return Err(ApiError::invalid_request(
                    "reasoning.effort must be a non-empty string",
                ));
            }
            if let Some(summary) = reasoning_obj.get("summary").filter(|v| !v.is_null())
                && summary.as_str().is_none_or(|s| s.trim().is_empty())
            {
                return Err(ApiError::invalid_request(
                    "reasoning.summary must be a non-empty string",
                ));
            }
            if let Some(enabled) = reasoning_obj.get("enabled").filter(|v| !v.is_null())
                && !enabled.is_boolean()
            {
                return Err(ApiError::invalid_request(
                    "reasoning.enabled must be a boolean",
                ));
            }
            if let Some(exclude) = reasoning_obj.get("exclude").filter(|v| !v.is_null())
                && !exclude.is_boolean()
            {
                return Err(ApiError::invalid_request(
                    "reasoning.exclude must be a boolean",
                ));
            }
            if let Some(max_tokens) = reasoning_obj.get("max_tokens").filter(|v| !v.is_null())
                && !max_tokens.as_i64().is_some_and(|v| v >= 0)
            {
                return Err(ApiError::invalid_request(
                    "reasoning.max_tokens must be a non-negative integer",
                ));
            }
            let disabled = reasoning_obj.get("enabled") == Some(&Value::Bool(false))
                || reasoning_obj.get("max_tokens").and_then(Value::as_i64) == Some(0)
                || reasoning_obj
                    .get("effort")
                    .and_then(Value::as_str)
                    .is_some_and(|effort| effort.eq_ignore_ascii_case("none"));
            if reasoning_obj.get("enabled") == Some(&Value::Bool(false))
                && (reasoning_obj
                    .get("max_tokens")
                    .is_some_and(|v| !v.is_null() && v.as_i64() != Some(0))
                    || reasoning_obj.get("effort").is_some_and(|v| {
                        !v.is_null()
                            && !v
                                .as_str()
                                .is_some_and(|effort| effort.eq_ignore_ascii_case("none"))
                    }))
            {
                return Err(ApiError::invalid_request(
                    "Conflicting reasoning configuration with enabled: false",
                ));
            }
            if disabled {
                reasoning_obj.remove("enabled");
                reasoning_obj.remove("max_tokens");
                reasoning_obj.remove("exclude");
                reasoning_obj.insert("effort".into(), Value::String("none".into()));
            }
            (!reasoning_obj.is_empty(), disabled)
        } else {
            (false, false)
        };

    let input = object
        .get("input")
        .ok_or_else(|| ApiError::invalid_request("input is required"))?;
    let mut has_vision = false;
    let mut has_image = false;
    let mut has_tool_history = false;
    let mut string_input_bytes = None;
    match input {
        Value::String(text) if !text.is_empty() => {
            string_input_bytes = Some(text.len());
        }
        Value::Array(items) if !items.is_empty() && items.len() <= MAX_INPUT_ITEMS => {
            for item in items {
                let item_obj = item.as_object().ok_or_else(|| {
                    ApiError::invalid_request("Each input item must be a JSON object")
                })?;
                match item_obj.get("type").and_then(Value::as_str) {
                    None | Some("message") => {
                        let role =
                            item_obj
                                .get("role")
                                .and_then(Value::as_str)
                                .ok_or_else(|| {
                                    ApiError::invalid_request("Message item role is required")
                                })?;
                        if !matches!(role, "user" | "system" | "developer" | "assistant") {
                            return Err(ApiError::invalid_request(
                                "Message item role must be 'user', 'system', 'developer', or 'assistant'",
                            ));
                        }
                        let content = item_obj.get("content").ok_or_else(|| {
                            ApiError::invalid_request("Message item content is required")
                        })?;
                        match content {
                            Value::String(_) => {}
                            Value::Array(parts) if parts.len() <= MAX_PARTS_PER_ITEM => {
                                for part in parts {
                                    validate_message_part(part, &mut has_vision, &mut has_image)?;
                                }
                            }
                            _ => {
                                return Err(ApiError::invalid_request(
                                    "Message item content must be a string or bounded array of parts",
                                ));
                            }
                        }
                    }
                    Some("function_call") => {
                        has_tool_history = true;
                        let _call_id = item_obj
                            .get("call_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.trim().is_empty() && id.len() <= 512)
                            .ok_or_else(|| {
                                ApiError::invalid_request(
                                    "function_call input item requires a non-empty call_id",
                                )
                            })?;
                        let _name = item_obj
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|name| !name.is_empty() && name.len() <= 256)
                            .ok_or_else(|| {
                                ApiError::invalid_request(
                                    "function_call input item requires a non-empty function name",
                                )
                            })?;
                        // Allow historical malformed/non-JSON tool arguments so
                        // multi-turn agent histories can always be replayed.
                        if item_obj.get("arguments").is_some_and(|args| {
                            args.as_str().is_none_or(|s| s.len() > MAX_TOOL_ARG_BYTES)
                        }) {
                            return Err(ApiError::invalid_request(
                                "function_call arguments must be a bounded string",
                            ));
                        }
                    }
                    Some("function_call_output") => {
                        has_tool_history = true;
                        let _call_id = item_obj
                            .get("call_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.trim().is_empty() && id.len() <= 512)
                            .ok_or_else(|| {
                                ApiError::invalid_request(
                                    "function_call_output requires a non-empty call_id",
                                )
                            })?;
                        // Do not require call_id to match a prior function_call
                        // so compacted histories with pruned calls remain valid.
                        match item_obj.get("output") {
                            Some(Value::String(output)) => {
                                if output.len() > MAX_TOOL_OUTPUT_BYTES {
                                    return Err(ApiError::invalid_request(
                                        "function_call_output.output exceeds size limit",
                                    ));
                                }
                            }
                            Some(Value::Array(parts)) if parts.len() <= MAX_PARTS_PER_ITEM => {
                                for part in parts {
                                    validate_message_part(part, &mut has_vision, &mut has_image)?;
                                }
                            }
                            _ => {
                                return Err(ApiError::invalid_request(
                                    "function_call_output.output must be a string or array of parts",
                                ));
                            }
                        }
                    }
                    Some("reasoning") => {
                        if item_obj
                            .get("summary")
                            .filter(|v| !v.is_null())
                            .is_some_and(|summary| !summary.is_array())
                        {
                            return Err(ApiError::invalid_request(
                                "reasoning.summary must be an array",
                            ));
                        }
                        if item_obj
                            .get("content")
                            .filter(|v| !v.is_null())
                            .is_some_and(|content| !content.is_array())
                        {
                            return Err(ApiError::invalid_request(
                                "reasoning.content must be an array",
                            ));
                        }
                        if item_obj
                            .get("encrypted_content")
                            .filter(|v| !v.is_null())
                            .is_some_and(|enc| {
                                enc.as_str()
                                    .is_none_or(|s| s.len() > MAX_ENCRYPTED_REASONING_BYTES)
                            })
                        {
                            return Err(ApiError::invalid_request(
                                "reasoning.encrypted_content must be a bounded string",
                            ));
                        }
                    }
                    // Allow newer stateless Responses input item types (e.g., `compaction`)
                    // to pass through cleanly.
                    Some(_) => {}
                }
            }
        }
        _ => {
            return Err(ApiError::invalid_request(
                "input must be a non-empty text string or bounded item array",
            ));
        }
    }

    let size_limit = if has_vision {
        MAX_MEDIA_BODY_BYTES
    } else {
        MAX_TEXT_ONLY_BYTES
    };
    let serialized_len = json_serialized_len_within(object, size_limit)
        .map_err(|()| ApiError::invalid_request("Responses request body exceeds size limit"))?;

    let input_bytes = match string_input_bytes {
        Some(text_bytes) if !has_tools && !has_structured_output && !has_reasoning => text_bytes
            .checked_add(instructions_bytes)
            .ok_or_else(|| ApiError::invalid_request("Responses input is too large"))?,
        _ if has_vision => estimate_input_bound_without_raw_media(object),
        _ => serialized_len,
    };

    #[allow(unused_assignments)]
    let mut max_output_tokens = match object.get("max_output_tokens").filter(|v| !v.is_null()) {
        None => None,
        Some(value) => Some(
            value
                .as_i64()
                .filter(|value| (1..=1_000_000).contains(value))
                .ok_or_else(|| {
                    ApiError::invalid_request(
                        "max_output_tokens must be an integer from 1 to 1000000",
                    )
                })?,
        ),
    };
    if let Some(price) = price {
        let effective_max_output = price.effective_max_output_tokens(catalog_max_completion);
        if let Some(output) = max_output_tokens {
            if output > effective_max_output {
                max_output_tokens = Some(effective_max_output);
                object.insert(
                    "max_output_tokens".into(),
                    serde_json::json!(effective_max_output),
                );
            }
        } else {
            let estimated_input = input_bytes.div_ceil(2).min(i64::MAX as usize) as i64;
            let remaining_context = price
                .max_input_tokens
                .saturating_sub(estimated_input)
                .max(1);
            let default_output = effective_max_output.min(remaining_context);
            max_output_tokens = Some(default_output);
            object.insert(
                "max_output_tokens".into(),
                serde_json::json!(default_output),
            );
        }
    }
    let _ = max_output_tokens;

    Ok(ValidatedResponsesRequest {
        input_bytes,
        #[cfg(test)]
        max_output_tokens,
        has_vision,
        has_image,
        has_tools,
        has_tool_history,
        has_structured_output,
        has_reasoning,
        reasoning_disabled,
        output_validator: ResponsesOutputValidator,
    })
}

/// Estimate input size for priced-route checks without counting raw base64 media
/// bytes 1:1 as tokens. Text/JSON payloads count their UTF-8 bytes while each
/// embedded image/PDF media payload contributes a bounded token estimate.
fn estimate_input_bound_without_raw_media(object: &serde_json::Map<String, Value>) -> usize {
    fn walk(value: &Value) -> usize {
        match value {
            Value::String(s) => {
                if s.starts_with("data:") && s.contains(";base64,") {
                    BOUNDED_MEDIA_TOKEN_ESTIMATE
                } else {
                    s.len()
                }
            }
            Value::Array(items) => items
                .iter()
                .fold(0usize, |acc, item| acc.saturating_add(walk(item))),
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str);
                if matches!(kind, Some("input_image" | "input_file" | "image_url")) {
                    return BOUNDED_MEDIA_TOKEN_ESTIMATE;
                }
                map.iter().fold(0usize, |acc, (k, v)| {
                    if matches!(k.as_str(), "file_data" | "image_url")
                        && v.as_str().is_some_and(|s| s.len() > 256)
                    {
                        acc.saturating_add(BOUNDED_MEDIA_TOKEN_ESTIMATE)
                    } else {
                        acc.saturating_add(walk(v))
                    }
                })
            }
            _ => 0,
        }
    }
    let mut total = 0usize;
    for key in ["instructions", "input", "tools", "text"] {
        if let Some(value) = object.get(key) {
            total = total.saturating_add(walk(value));
        }
    }
    total
}

fn validate_message_part(
    part: &Value,
    has_vision: &mut bool,
    has_image: &mut bool,
) -> Result<(), ApiError> {
    let part_obj = part
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("Each content part must be a JSON object"))?;
    match part_obj.get("type").and_then(Value::as_str) {
        Some("input_text" | "output_text" | "text") => {
            if !part_obj.get("text").is_some_and(Value::is_string) {
                return Err(ApiError::invalid_request(
                    "Text content part requires a text string",
                ));
            }
        }
        Some("input_image") => {
            if let Some(detail) = part_obj.get("detail").filter(|v| !v.is_null())
                && detail.as_str().is_none_or(str::is_empty)
            {
                return Err(ApiError::invalid_request(
                    "input_image detail must be a non-empty string",
                ));
            }
            if let Some(url) = part_obj.get("image_url").filter(|v| !v.is_null()) {
                if !url.as_str().is_some_and(valid_image_url) {
                    return Err(ApiError::invalid_request(
                        "input_image requires a valid https:// or base64 data:image/... image_url",
                    ));
                }
            } else if !part_obj
                .get("file_id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
            {
                return Err(ApiError::invalid_request(
                    "input_image requires image_url or file_id",
                ));
            }
            *has_vision = true;
            *has_image = true;
        }
        Some("input_file") => {
            let has_data = part_obj
                .get("file_data")
                .and_then(Value::as_str)
                .is_some_and(valid_file_data);
            let has_url = part_obj
                .get("file_url")
                .and_then(Value::as_str)
                .is_some_and(valid_https_url);
            let has_id = part_obj
                .get("file_id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty());
            if !has_data && !has_url && !has_id {
                return Err(ApiError::invalid_request(
                    "input_file requires valid file_data, file_url, or file_id",
                ));
            }
            *has_vision = true;
        }
        Some("refusal") => {
            if !part_obj.get("refusal").is_some_and(Value::is_string) {
                return Err(ApiError::invalid_request(
                    "refusal part requires a refusal string",
                ));
            }
        }
        // Pass through newer content part types cleanly.
        Some(_) => {}
        None => {
            return Err(ApiError::invalid_request(
                "Each content part requires a type string",
            ));
        }
    }
    Ok(())
}

// Names are unique within each scope. Keep the original declarations intact for dispatch.
fn validate_tool_scope(
    tools: &[Value],
    allow_namespace: bool,
) -> Result<HashSet<String>, ApiError> {
    let mut declared_tools = HashSet::new();
    for tool in tools {
        let tool_obj = tool
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("Each tool must be a JSON object"))?;
        let kind = tool_obj.get("type").and_then(Value::as_str).unwrap_or("");
        if allow_namespace && kind == "namespace" {
            let members = tool_obj
                .get("tools")
                .and_then(Value::as_array)
                .filter(|items| !items.is_empty() && items.len() <= MAX_TOOL_COUNT)
                .ok_or_else(|| {
                    ApiError::invalid_request("A namespace requires 1 to 512 function tools")
                })?;
            validate_tool_scope(members, false)?;
        } else if kind != "function" {
            let msg = match kind {
                "web_search" => {
                    "Field 'tools' contains unsupported hosted tool type 'web_search'; only client function tools are supported"
                }
                "web_search_preview" => {
                    "Field 'tools' contains unsupported hosted tool type 'web_search_preview'; only client function tools are supported"
                }
                "web_search_preview_2025_03_11" => {
                    "Field 'tools' contains unsupported hosted tool type 'web_search_preview_2025_03_11'; only client function tools are supported"
                }
                "file_search" => {
                    "Field 'tools' contains unsupported hosted tool type 'file_search'; only client function tools are supported"
                }
                "code_interpreter" => {
                    "Field 'tools' contains unsupported hosted tool type 'code_interpreter'; only client function tools are supported"
                }
                "computer_use_preview" => {
                    "Field 'tools' contains unsupported hosted tool type 'computer_use_preview'; only client function tools are supported"
                }
                "image_generation" => {
                    "Field 'tools' contains unsupported hosted tool type 'image_generation'; only client function tools are supported"
                }
                "mcp" => {
                    "Field 'tools' contains unsupported hosted tool type 'mcp'; only client function tools are supported"
                }
                _ => {
                    "Field 'tools' requires client functions or top-level function namespaces in Responses"
                }
            };
            return Err(ApiError::invalid_request(msg));
        }
        let name = tool_obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| validate_identifier(name))
            .ok_or_else(|| {
                ApiError::invalid_request(
                    "Tool name must be 1 to 128 ASCII alphanumeric, '_', '-', or '.' characters",
                )
            })?;
        if !declared_tools.insert(name.to_owned()) {
            return Err(ApiError::invalid_request(
                "Duplicate tool names are not supported in Responses",
            ));
        }
        if tool_obj
            .get("description")
            .filter(|v| !v.is_null())
            .is_some_and(|desc| !desc.is_string())
        {
            return Err(ApiError::invalid_request(
                "Tool description must be a string",
            ));
        }
        if tool_obj
            .get("strict")
            .filter(|v| !v.is_null())
            .is_some_and(|v| !v.is_boolean())
        {
            return Err(ApiError::invalid_request(
                "Tool strict flag must be a boolean",
            ));
        }
        if tool_obj
            .get("parameters")
            .filter(|v| !v.is_null())
            .is_some_and(|schema| !schema.is_object())
        {
            return Err(ApiError::invalid_request(
                "Tool parameters must be a JSON Schema object",
            ));
        }
    }
    Ok(declared_tools)
}

fn validate_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

fn valid_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() > "https://".len()
        && url.len() <= MAX_URL_BYTES
        && !url
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
}

fn valid_image_url(url: &str) -> bool {
    if let Some(rest) = url.strip_prefix("data:") {
        let Some((header, data)) = rest.split_once(";base64,") else {
            return false;
        };
        if !header.starts_with("image/") {
            return false;
        }
        return !data.is_empty()
            && url.len() <= MAX_MEDIA_BODY_BYTES
            && data.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\n' | b'\r')
            });
    }
    valid_https_url(url)
}

fn valid_file_data(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > MAX_MEDIA_BODY_BYTES {
        return false;
    }
    let data = if let Some(rest) = raw.strip_prefix("data:") {
        match rest.split_once(";base64,") {
            Some((mime, b64)) if !mime.is_empty() => b64,
            _ => return false,
        }
    } else {
        raw
    };
    !data.is_empty()
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\n' | b'\r'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn responses_preserves_scoped_client_functions() {
        let function = json!({"type":"function","name":"read"});
        let namespace = json!({"type":"namespace","name":"workspace","tools":[function]});
        let mut request = json!({"model":"fast","input":"hello","tools":[function,namespace]});
        let tools = request["tools"].clone();
        assert!(validate(&mut request, None).is_ok());
        assert_eq!(request["tools"], tools);
        for members in [
            json!([]),
            json!([function, function]),
            json!([namespace]),
            json!([{"type":"web_search"}]),
        ] {
            request["tools"][1]["tools"] = members;
            assert!(validate(&mut request, None).is_err());
        }
    }

    #[test]
    fn validates_tools_structured_output_reasoning_passthrough_and_compacted_history() {
        let long_desc = "d".repeat(8192);
        let mut req = json!({
            "model": "gpt-5",
            "include": ["reasoning.encrypted_content"],
            "prompt_cache_key": "codex-session-1",
            "prompt_cache_retention": "24h",
            "service_tier": "priority",
            "safety_identifier": "user_hash_1",
            "max_tool_calls": 16,
            "top_logprobs": 2,
            "stream_options": {"include_obfuscation": false},
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "weather?"}]},
                {"type": "reasoning", "summary": [{"type": "summary_text", "text": "need lookup"}]},
                {"type": "function_call", "call_id": "call_1", "name": "get_weather", "arguments": "{malformed-historical-args"},
                {"type": "function_call_output", "call_id": "call_pruned", "output": [{"type": "input_text", "text": "sunny"}]},
                {"type": "compaction", "encrypted_content": "opaque"}
            ],
            "tools": [{
                "type": "function",
                "name": "get_weather",
                "description": long_desc,
                "parameters": {
                    "type": "object",
                    "required": ["city"],
                    "properties": {"city": {"type": "string"}}
                },
                "strict": true
            }],
            "tool_choice": "auto",
            "parallel_tool_calls": false,
            "text": {
                "format": {
                    "type": "json_schema",
                    "name": "weather_answer",
                    "schema": {
                        "type": "object",
                        "required": ["summary"],
                        "properties": {"summary": {"type": "string"}}
                    },
                    "strict": true
                }
            },
            "reasoning": {"effort": "xhigh", "summary": "concise"},
            "truncation": "disabled",
            "store": false
        });
        let validated = validate(&mut req, None).unwrap();
        assert!(validated.has_tools);
        assert!(validated.has_tool_history);
        assert!(validated.has_structured_output);
        assert!(validated.has_reasoning);
        assert!(!validated.has_vision);

        // Pass-through charter: deliver valid terminal responses faithfully
        // without confiscating on offline schema mismatch or newer output item types.
        for resp in [
            json!({
                "id": "resp_1",
                "object": "response",
                "status": "completed",
                "output": [{
                    "type": "message",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": "{\"wrong\":1}"}]
                }]
            }),
            json!({
                "id": "resp_2",
                "object": "response",
                "status": "completed",
                "output": [
                    {"type": "compaction", "encrypted_content": "blob"},
                    {"type": "function_call", "call_id": "call_2", "name": "get_weather", "arguments": "{}"}
                ]
            }),
        ] {
            assert!(validated.output_validator.valid(&resp), "{resp}");
        }
    }

    #[test]
    fn allows_priced_vision_pdfs_empty_tools_and_rejects_stateful_fields_by_name() {
        let price = crate::config::RoutePricing {
            currency: "USD".into(),
            api_prompt_rate: 1_000_000,
            api_completion_rate: 1_000_000,
            cash_prompt_rate: 1_000_000,
            cash_completion_rate: 1_000_000,
            max_input_tokens: 4096,
            max_output_tokens: Some(256),
        };
        for (mut invalid, expected_token) in [
            (
                json!({"model":"fast","input":"hi","previous_response_id":"resp_0"}),
                "previous_response_id",
            ),
            (
                json!({"model":"fast","input":"hi","conversation":"conv_0"}),
                "conversation",
            ),
            (
                json!({"model":"fast","input":"hi","background":true}),
                "background",
            ),
            (json!({"model":"fast","input":"hi","store":true}), "store"),
            (
                json!({"model":"fast","input":"hi","tools":[{"type":"web_search_preview"}]}),
                "web_search_preview",
            ),
        ] {
            let err = validate(&mut invalid, None).err().expect("must reject");
            assert!(
                err.test_message().contains(expected_token),
                "expected error to mention '{expected_token}', got: {}",
                err.test_message()
            );
        }

        // Empty tools array and custom reasoning.effort are allowed.
        let mut empty_tools = json!({
            "model": "fast",
            "input": "hi",
            "tools": [],
            "reasoning": {"effort": "custom_effort"}
        });
        let validated = validate(&mut empty_tools, Some(&price)).unwrap();
        assert!(!validated.has_tools);
        assert!(validated.has_reasoning);

        // Priced multimodal image + PDF >1 MiB base64 must pass and NOT count base64 bytes 1:1.
        let large_b64 = "A".repeat(2 * 1024 * 1024);
        let mut vision = json!({
            "model": "fast",
            "input": [{
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "describe"},
                    {"type": "input_image", "image_url": format!("data:image/png;base64,{large_b64}")},
                    {"type": "input_file", "filename": "spec.pdf", "file_data": format!("data:application/pdf;base64,{large_b64}")}
                ]
            }]
        });
        let priced_vision = validate(&mut vision, Some(&price)).unwrap();
        assert!(priced_vision.has_vision);
        assert!(priced_vision.has_image);
        assert!(
            priced_vision.input_bytes < price.max_input_tokens as usize,
            "base64 bytes must not be compared 1:1 against max_input_tokens: {}",
            priced_vision.input_bytes
        );
    }
}
