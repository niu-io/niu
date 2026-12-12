//! Native Anthropic Messages and AWS Bedrock Converse translation for
//! `/v1/chat/completions`, enabling tools, tool_choice, response_format,
//! max_completion_tokens, reasoning/thinking, user, and seed without 501s.
use std::{
    sync::atomic::Ordering,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::http::{StatusCode, header};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{config::ModelConfig, error::ApiError, state::AppState};

use super::common::{
    ProviderResponse, buffered_json_response, provider_json, provider_rejection_for_base,
    provider_reported_model, strip_server_control_fields,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeReasoning {
    Disabled,
    Enabled { budget_tokens: u64 },
}

fn effort_to_budget(effort: &str) -> Result<Option<u64>, ApiError> {
    match effort {
        "none" => Ok(None),
        "minimal" => Ok(Some(1_024)),
        "low" => Ok(Some(2_048)),
        "medium" => Ok(Some(8_192)),
        "high" => Ok(Some(16_384)),
        "xhigh" => Ok(Some(32_768)),
        _ => Err(ApiError::invalid_request(
            "reasoning effort must be one of none, minimal, low, medium, high, or xhigh",
        )),
    }
}

fn parse_native_reasoning(
    params: &mut Map<String, Value>,
) -> Result<Option<NativeReasoning>, ApiError> {
    let reasoning = params.remove("reasoning").filter(|v| !v.is_null());
    let reasoning_effort = params.remove("reasoning_effort").filter(|v| !v.is_null());
    let thinking = params.remove("thinking").filter(|v| !v.is_null());

    if thinking.is_some() && (reasoning.is_some() || reasoning_effort.is_some()) {
        return Err(ApiError::invalid_request(
            "Do not combine thinking with reasoning or reasoning_effort",
        ));
    }

    if let Some(thinking) = thinking {
        let obj = thinking
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("thinking must be an object"))?;
        match obj.get("type").and_then(Value::as_str) {
            Some("disabled") => return Ok(Some(NativeReasoning::Disabled)),
            Some("enabled") => {
                let budget = obj
                    .get("budget_tokens")
                    .and_then(Value::as_u64)
                    .filter(|n| (1_024..=1_000_000).contains(n))
                    .ok_or_else(|| {
                        ApiError::invalid_request(
                            "thinking.budget_tokens must be an integer between 1024 and 1000000",
                        )
                    })?;
                return Ok(Some(NativeReasoning::Enabled {
                    budget_tokens: budget,
                }));
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "thinking.type must be 'enabled' or 'disabled'",
                ));
            }
        }
    }

    let mut result: Option<NativeReasoning> = None;
    if let Some(effort_val) = reasoning_effort {
        let effort = effort_val
            .as_str()
            .ok_or_else(|| ApiError::invalid_request("reasoning_effort must be a string"))?;
        result = Some(match effort_to_budget(effort)? {
            None => NativeReasoning::Disabled,
            Some(budget_tokens) => NativeReasoning::Enabled { budget_tokens },
        });
    }

    if let Some(reasoning_val) = reasoning {
        let obj = reasoning_val
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("reasoning must be an object"))?;
        if let Some(enabled) = obj.get("enabled") {
            match enabled.as_bool() {
                Some(false) => return Ok(Some(NativeReasoning::Disabled)),
                Some(true) => {}
                None => {
                    return Err(ApiError::invalid_request(
                        "reasoning.enabled must be a boolean",
                    ));
                }
            }
        }
        if let Some(max_tokens) = obj.get("max_tokens").filter(|v| !v.is_null()) {
            let tokens = max_tokens.as_u64().ok_or_else(|| {
                ApiError::invalid_request("reasoning.max_tokens must be a non-negative integer")
            })?;
            if tokens == 0 {
                return Ok(Some(NativeReasoning::Disabled));
            }
            if tokens > 1_000_000 {
                return Err(ApiError::invalid_request(
                    "reasoning.max_tokens exceeds maximum bound",
                ));
            }
            return Ok(Some(NativeReasoning::Enabled {
                budget_tokens: tokens.max(1_024),
            }));
        }
        if let Some(effort_val) = obj.get("effort").filter(|v| !v.is_null()) {
            let effort = effort_val
                .as_str()
                .ok_or_else(|| ApiError::invalid_request("reasoning.effort must be a string"))?;
            return Ok(Some(match effort_to_budget(effort)? {
                None => NativeReasoning::Disabled,
                Some(budget_tokens) => NativeReasoning::Enabled { budget_tokens },
            }));
        }
        if obj.get("enabled").and_then(Value::as_bool) == Some(true) && result.is_none() {
            result = Some(NativeReasoning::Enabled {
                budget_tokens: 8_192,
            });
        }
    }

    Ok(result)
}

fn map_anthropic_tools(tools: &Value) -> Result<Value, ApiError> {
    let items = tools
        .as_array()
        .ok_or_else(|| ApiError::invalid_request("tools must be an array"))?;
    let mut out = Vec::with_capacity(items.len());
    for tool in items {
        let func = tool
            .get("function")
            .and_then(Value::as_object)
            .ok_or_else(|| ApiError::invalid_request("Each tool must be a function tool"))?;
        let name = func
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::invalid_request("Each function tool needs a valid name"))?;
        let mut mapped = Map::new();
        mapped.insert("name".to_owned(), Value::String(name.to_owned()));
        if let Some(desc) = func.get("description").and_then(Value::as_str) {
            mapped.insert("description".to_owned(), Value::String(desc.to_owned()));
        }
        let schema = func
            .get("parameters")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        mapped.insert("input_schema".to_owned(), schema);
        out.push(Value::Object(mapped));
    }
    Ok(Value::Array(out))
}

fn map_anthropic_tool_choice(choice: &Value) -> Result<Value, ApiError> {
    match choice {
        Value::String(s) if s == "auto" => Ok(json!({"type": "auto"})),
        Value::String(s) if s == "required" => Ok(json!({"type": "any"})),
        Value::String(s) if s == "none" => Ok(json!({"type": "none"})),
        Value::Object(obj) if obj.get("type").and_then(Value::as_str) == Some("function") => {
            let name = obj
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::invalid_request("tool_choice needs a function name"))?;
            Ok(json!({"type": "tool", "name": name}))
        }
        _ => Err(ApiError::invalid_request("Invalid tool_choice")),
    }
}

fn map_bedrock_tools(tools: &Value) -> Result<Vec<Value>, ApiError> {
    let items = tools
        .as_array()
        .ok_or_else(|| ApiError::invalid_request("tools must be an array"))?;
    let mut out = Vec::with_capacity(items.len());
    for tool in items {
        let func = tool
            .get("function")
            .and_then(Value::as_object)
            .ok_or_else(|| ApiError::invalid_request("Each tool must be a function tool"))?;
        let name = func
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::invalid_request("Each function tool needs a valid name"))?;
        let mut spec = Map::new();
        spec.insert("name".to_owned(), Value::String(name.to_owned()));
        if let Some(desc) = func.get("description").and_then(Value::as_str) {
            spec.insert("description".to_owned(), Value::String(desc.to_owned()));
        }
        let schema = func
            .get("parameters")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        spec.insert("inputSchema".to_owned(), json!({"json": schema}));
        out.push(json!({"toolSpec": Value::Object(spec)}));
    }
    Ok(out)
}

fn map_bedrock_tool_choice(choice: &Value) -> Result<Option<Value>, ApiError> {
    match choice {
        Value::String(s) if s == "auto" => Ok(Some(json!({"auto": {}}))),
        Value::String(s) if s == "required" => Ok(Some(json!({"any": {}}))),
        Value::String(s) if s == "none" => Ok(None),
        Value::Object(obj) if obj.get("type").and_then(Value::as_str) == Some("function") => {
            let name = obj
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::invalid_request("tool_choice needs a function name"))?;
            Ok(Some(json!({"tool": {"name": name}})))
        }
        _ => Err(ApiError::invalid_request("Invalid tool_choice")),
    }
}

/// Map OpenAI `/v1/chat/completions` optional parameters onto native Anthropic
/// Messages or AWS Bedrock Converse parameters without dropping or 501ing
/// supported parameters (`tools`, `tool_choice`, `response_format`,
/// `max_completion_tokens`, `reasoning`, `reasoning_effort`, `thinking`,
/// `seed`, `user`).
pub(super) fn map_native_chat_params(
    body: &Value,
    provider: &str,
) -> Result<Map<String, Value>, ApiError> {
    let is_anthropic = match provider {
        "anthropic" => true,
        "bedrock" => false,
        _ => return Err(ApiError::unsupported()),
    };

    let mut params = body
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    for field in ["model", "messages", "stream", "stream_options"] {
        params.remove(field);
    }
    strip_server_control_fields(&mut params);

    let mut mapped = Map::new();

    // Handle max_tokens / max_completion_tokens (disallow both simultaneously).
    let max_tokens = params.remove("max_tokens").filter(|v| !v.is_null());
    let max_completion_tokens = params
        .remove("max_completion_tokens")
        .filter(|v| !v.is_null());
    if max_tokens.is_some() && max_completion_tokens.is_some() {
        return Err(ApiError::invalid_request(
            "Do not specify both max_tokens and max_completion_tokens",
        ));
    }
    if let Some(limit) = max_completion_tokens.or(max_tokens) {
        if !limit
            .as_u64()
            .is_some_and(|tokens| (1..=1_000_000).contains(&tokens))
        {
            return Err(ApiError::invalid_request(
                "max_tokens must be an integer between 1 and 1000000",
            ));
        }
        mapped.insert(
            if is_anthropic {
                "max_tokens".to_owned()
            } else {
                "maxTokens".to_owned()
            },
            limit,
        );
    }

    // Handle reasoning / reasoning_effort / thinking.
    if let Some(reasoning) = parse_native_reasoning(&mut params)? {
        if is_anthropic {
            match reasoning {
                NativeReasoning::Disabled => {
                    mapped.insert("thinking".to_owned(), json!({"type": "disabled"}));
                }
                NativeReasoning::Enabled { budget_tokens } => {
                    mapped.insert(
                        "thinking".to_owned(),
                        json!({"type": "enabled", "budget_tokens": budget_tokens}),
                    );
                }
            }
        } else if let NativeReasoning::Enabled { budget_tokens } = reasoning {
            mapped.insert(
                "additionalModelRequestFields".to_owned(),
                json!({"thinking": {"type": "enabled", "budget_tokens": budget_tokens}}),
            );
        }
    }

    // Handle tools & tool_choice together (Bedrock nests both under toolConfig).
    let tools = params.remove("tools").filter(|v| !v.is_null());
    let tool_choice = params.remove("tool_choice").filter(|v| !v.is_null());
    if is_anthropic {
        if let Some(tools) = tools {
            mapped.insert("tools".to_owned(), map_anthropic_tools(&tools)?);
        }
        if let Some(choice) = tool_choice {
            mapped.insert(
                "tool_choice".to_owned(),
                map_anthropic_tool_choice(&choice)?,
            );
        }
    } else {
        let mut tool_config = Map::new();
        let mut suppress_tools = false;
        if let Some(tools) = tools {
            tool_config.insert("tools".to_owned(), Value::Array(map_bedrock_tools(&tools)?));
        }
        if let Some(choice) = tool_choice {
            match map_bedrock_tool_choice(&choice)? {
                Some(mapped_choice) => {
                    tool_config.insert("toolChoice".to_owned(), mapped_choice);
                }
                None => {
                    suppress_tools = true;
                }
            }
        }
        if !suppress_tools && !tool_config.is_empty() {
            mapped.insert("toolConfig".to_owned(), Value::Object(tool_config));
        }
    }

    // Handle response_format.
    if let Some(format) = params.remove("response_format").filter(|v| !v.is_null()) {
        let obj = format
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("response_format must be an object"))?;
        match obj.get("type").and_then(Value::as_str) {
            Some("text") => {}
            Some("json_object") => {
                mapped.insert("response_format".to_owned(), json!({"type": "json_object"}));
            }
            Some("json_schema") => {
                let js = obj
                    .get("json_schema")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        ApiError::invalid_request("json_schema response format is required")
                    })?;
                let name = js
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 64)
                    .ok_or_else(|| {
                        ApiError::invalid_request("json_schema requires a valid name")
                    })?;
                let schema = js.get("schema").filter(|v| v.is_object()).ok_or_else(|| {
                    ApiError::invalid_request("json_schema requires a JSON Schema object")
                })?;
                if is_anthropic {
                    mapped.insert(
                        "output_config".to_owned(),
                        json!({"format": {"type": "json_schema", "schema": schema}}),
                    );
                } else {
                    let schema_str = serde_json::to_string(schema).map_err(|_| {
                        ApiError::invalid_request("json_schema could not be serialized")
                    })?;
                    mapped.insert(
                        "outputConfig".to_owned(),
                        json!({
                            "textFormat": {
                                "type": "json_schema",
                                "structure": {
                                    "jsonSchema": {
                                        "name": name,
                                        "schema": schema_str
                                    }
                                }
                            }
                        }),
                    );
                }
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "Unsupported response_format type",
                ));
            }
        }
    }

    // Handle seed (gracefully ignored if valid integer or null).
    if let Some(seed) = params.remove("seed")
        && !seed.is_null()
        && seed.as_i64().is_none()
        && seed.as_u64().is_none()
    {
        return Err(ApiError::invalid_request("seed must be an integer"));
    }

    // Handle user (mapped to metadata.user_id on Anthropic, gracefully ignored on Bedrock).
    if let Some(user) = params.remove("user")
        && !user.is_null()
    {
        let user_str = user
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .ok_or_else(|| ApiError::invalid_request("user must be a valid non-empty string"))?;
        if is_anthropic {
            mapped.insert("metadata".to_owned(), json!({"user_id": user_str}));
        }
    }

    // Remaining standard sampling / stop params.
    for (name, value) in params {
        if value.is_null() {
            continue;
        }
        match name.as_str() {
            "temperature"
                if value
                    .as_f64()
                    .is_some_and(|temperature| (0.0..=1.0).contains(&temperature)) =>
            {
                mapped.insert("temperature".to_owned(), value);
            }
            "top_p"
                if value
                    .as_f64()
                    .is_some_and(|top_p| (0.0..=1.0).contains(&top_p)) =>
            {
                mapped.insert(
                    if is_anthropic {
                        "top_p".to_owned()
                    } else {
                        "topP".to_owned()
                    },
                    value,
                );
            }
            "stop" => {
                let stops = match value {
                    Value::String(stop) if !stop.is_empty() && stop.len() <= 1000 => {
                        vec![Value::String(stop)]
                    }
                    Value::Array(stops)
                        if !stops.is_empty()
                            && stops.len() <= 4
                            && stops.iter().all(|stop| {
                                stop.as_str()
                                    .is_some_and(|stop| !stop.is_empty() && stop.len() <= 1000)
                            }) =>
                    {
                        stops
                    }
                    _ => return Err(ApiError::invalid_request("stop is invalid for this route")),
                };
                mapped.insert(
                    if is_anthropic {
                        "stop_sequences".to_owned()
                    } else {
                        "stopSequences".to_owned()
                    },
                    Value::Array(stops),
                );
            }
            "temperature" | "top_p" => {
                return Err(ApiError::invalid_request(
                    "A native chat parameter is invalid",
                ));
            }
            _ => return Err(ApiError::unsupported()),
        }
    }

    Ok(mapped)
}

pub(super) fn native_endpoint_url(model: &ModelConfig) -> Result<String, ApiError> {
    match model.provider.as_str() {
        "anthropic" => {
            let base = model
                .endpoint_base()
                .unwrap_or("https://api.anthropic.com")
                .trim_end_matches('/');
            if base.ends_with("/v1/messages") {
                Ok(base.to_owned())
            } else if base.ends_with("/v1") {
                Ok(format!("{base}/messages"))
            } else {
                Ok(format!("{base}/v1/messages"))
            }
        }
        "bedrock" => {
            let base = model
                .endpoint_base()
                .unwrap_or("https://bedrock-runtime.us-east-1.amazonaws.com")
                .trim_end_matches('/');
            if base.ends_with("/converse") {
                return Ok(base.to_owned());
            }
            let model_id = model.upstream_model.trim();
            if model_id.is_empty()
                || model_id == "."
                || model_id.contains("..")
                || model_id
                    .bytes()
                    .any(|b| b.is_ascii_control() || matches!(b, b'?' | b'#' | b'\\'))
            {
                return Err(ApiError::unavailable());
            }
            let encoded = model_id.replace('/', "%2F");
            Ok(format!("{base}/model/{encoded}/converse"))
        }
        _ => Err(ApiError::unsupported()),
    }
}

fn extract_text_content(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| {
                if p.get("type").and_then(Value::as_str) == Some("text") {
                    p.get("text").and_then(Value::as_str)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn build_anthropic_request_body(
    upstream_model: &str,
    messages: &[Value],
    mut optional_params: Map<String, Value>,
    model_max_output_tokens: u64,
) -> Result<Value, ApiError> {
    let mut system_blocks: Vec<Value> = Vec::new();
    let mut converted_messages: Vec<Value> = Vec::new();

    for msg in messages {
        let role = msg
            .get("role")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::invalid_request("Each message requires a role"))?;
        match role {
            "system" | "developer" => {
                let text = extract_text_content(msg.get("content"));
                if !text.is_empty() {
                    system_blocks.push(json!({"type": "text", "text": text}));
                }
            }
            "user" => {
                let text = extract_text_content(msg.get("content"));
                let blocks = vec![json!({"type": "text", "text": text})];
                if let Some(last) = converted_messages.last_mut()
                    && last["role"] == "user"
                    && let Some(arr) = last["content"].as_array_mut()
                {
                    arr.extend(blocks);
                } else {
                    converted_messages.push(json!({"role": "user", "content": blocks}));
                }
            }
            "assistant" => {
                let mut blocks = Vec::new();
                let text = extract_text_content(msg.get("content"));
                if !text.is_empty() {
                    blocks.push(json!({"type": "text", "text": text}));
                }
                if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("call_unknown");
                        let func = call.get("function");
                        let name = func
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                ApiError::invalid_request("tool_calls entry missing function name")
                            })?;
                        let args_str = func
                            .and_then(|f| f.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        let input: Value = serde_json::from_str(args_str)
                            .unwrap_or_else(|_| Value::Object(Map::new()));
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": input
                        }));
                    }
                }
                if blocks.is_empty() {
                    blocks.push(json!({"type": "text", "text": ""}));
                }
                converted_messages.push(json!({"role": "assistant", "content": blocks}));
            }
            "tool" => {
                let tool_use_id =
                    msg.get("tool_call_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            ApiError::invalid_request("tool message requires tool_call_id")
                        })?;
                let content = extract_text_content(msg.get("content"));
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": tool_use_id,
                    "content": content
                });
                if let Some(last) = converted_messages.last_mut()
                    && last["role"] == "user"
                    && let Some(arr) = last["content"].as_array_mut()
                {
                    arr.push(block);
                } else {
                    converted_messages.push(json!({"role": "user", "content": [block]}));
                }
            }
            _ => {
                return Err(ApiError::invalid_request("Unsupported message role"));
            }
        }
    }

    if converted_messages.is_empty() {
        return Err(ApiError::invalid_request(
            "messages must contain at least one non-system message",
        ));
    }

    if optional_params.remove("response_format").is_some() {
        system_blocks.push(json!({
            "type": "text",
            "text": "Respond with a valid JSON object only."
        }));
    }

    // Anthropic Messages API requires max_tokens. When the caller omits an
    // explicit output cap, use the model's effective output capacity (with
    // thinking headroom if extended thinking is enabled) rather than a
    // hardcoded 4096 cap.
    let explicit_max = optional_params.get("max_tokens").and_then(Value::as_u64);
    if explicit_max.is_none() {
        let thinking_budget = optional_params
            .get("thinking")
            .and_then(|v| v.get("budget_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let base_max = if model_max_output_tokens > 0 {
            model_max_output_tokens
        } else {
            crate::config::DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS as u64
        };
        let default_max = base_max
            .max(thinking_budget.saturating_add(4_096))
            .min(1_000_000);
        optional_params.insert("max_tokens".to_owned(), json!(default_max));
    }

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(upstream_model.to_owned()));
    body.insert("messages".to_owned(), Value::Array(converted_messages));
    if !system_blocks.is_empty() {
        body.insert("system".to_owned(), Value::Array(system_blocks));
    }
    body.extend(optional_params);
    Ok(Value::Object(body))
}

fn build_bedrock_request_body(
    messages: &[Value],
    mut optional_params: Map<String, Value>,
) -> Result<Value, ApiError> {
    let mut system_blocks: Vec<Value> = Vec::new();
    let mut converted_messages: Vec<Value> = Vec::new();

    for msg in messages {
        let role = msg
            .get("role")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::invalid_request("Each message requires a role"))?;
        match role {
            "system" | "developer" => {
                let text = extract_text_content(msg.get("content"));
                if !text.is_empty() {
                    system_blocks.push(json!({"text": text}));
                }
            }
            "user" => {
                let text = extract_text_content(msg.get("content"));
                let block = json!({"text": text});
                if let Some(last) = converted_messages.last_mut()
                    && last["role"] == "user"
                    && let Some(arr) = last["content"].as_array_mut()
                {
                    arr.push(block);
                } else {
                    converted_messages.push(json!({"role": "user", "content": [block]}));
                }
            }
            "assistant" => {
                let mut blocks = Vec::new();
                let text = extract_text_content(msg.get("content"));
                if !text.is_empty() {
                    blocks.push(json!({"text": text}));
                }
                if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("call_unknown");
                        let func = call.get("function");
                        let name = func
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                ApiError::invalid_request("tool_calls entry missing function name")
                            })?;
                        let args_str = func
                            .and_then(|f| f.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        let input: Value = serde_json::from_str(args_str)
                            .unwrap_or_else(|_| Value::Object(Map::new()));
                        blocks.push(json!({
                            "toolUse": {
                                "toolUseId": id,
                                "name": name,
                                "input": input
                            }
                        }));
                    }
                }
                if blocks.is_empty() {
                    blocks.push(json!({"text": ""}));
                }
                converted_messages.push(json!({"role": "assistant", "content": blocks}));
            }
            "tool" => {
                let tool_use_id =
                    msg.get("tool_call_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            ApiError::invalid_request("tool message requires tool_call_id")
                        })?;
                let content = extract_text_content(msg.get("content"));
                let block = json!({
                    "toolResult": {
                        "toolUseId": tool_use_id,
                        "content": [{"text": content}]
                    }
                });
                if let Some(last) = converted_messages.last_mut()
                    && last["role"] == "user"
                    && let Some(arr) = last["content"].as_array_mut()
                {
                    arr.push(block);
                } else {
                    converted_messages.push(json!({"role": "user", "content": [block]}));
                }
            }
            _ => {
                return Err(ApiError::invalid_request("Unsupported message role"));
            }
        }
    }

    if converted_messages.is_empty() {
        return Err(ApiError::invalid_request(
            "messages must contain at least one non-system message",
        ));
    }

    if optional_params.remove("response_format").is_some() {
        system_blocks.push(json!({"text": "Respond with a valid JSON object only."}));
    }

    let mut inference_config = Map::new();
    for key in ["maxTokens", "temperature", "topP", "stopSequences"] {
        if let Some(v) = optional_params.remove(key) {
            inference_config.insert(key.to_owned(), v);
        }
    }

    let mut body = Map::new();
    body.insert("messages".to_owned(), Value::Array(converted_messages));
    if !system_blocks.is_empty() {
        body.insert("system".to_owned(), Value::Array(system_blocks));
    }
    if !inference_config.is_empty() {
        body.insert(
            "inferenceConfig".to_owned(),
            Value::Object(inference_config),
        );
    }
    for key in ["toolConfig", "outputConfig", "additionalModelRequestFields"] {
        if let Some(v) = optional_params.remove(key) {
            body.insert(key.to_owned(), v);
        }
    }
    Ok(Value::Object(body))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn map_stop_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("tool_use") => "tool_calls",
        Some("max_tokens") => "length",
        Some("content_filtered" | "guardrail_intervened") => "content_filter",
        _ => "stop",
    }
}

type NativeChatResponseParts = (
    Value,
    Option<(u64, u64)>,
    Option<niu_storage::RequestTokenCategories>,
);

fn translate_anthropic_response(
    raw: &Value,
    public_model: &str,
) -> Result<NativeChatResponseParts, ApiError> {
    let content = raw
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(ApiError::upstream_invalid_response)?;

    let mut text = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(Value::as_str) {
                    text.push_str(t);
                }
            }
            Some("thinking") => {
                if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                    reasoning.push_str(t);
                }
            }
            Some("tool_use") => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(ApiError::upstream_invalid_response)?;
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(ApiError::upstream_invalid_response)?;
                let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                let arguments = serde_json::to_string(&input)
                    .map_err(|_| ApiError::upstream_invalid_response())?;
                tool_calls.push(json!({
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments
                    }
                }));
            }
            _ => {}
        }
    }

    let mut message = Map::new();
    message.insert("role".to_owned(), json!("assistant"));
    if !text.is_empty() || tool_calls.is_empty() {
        message.insert("content".to_owned(), json!(text));
    } else {
        message.insert("content".to_owned(), Value::Null);
    }
    if !reasoning.is_empty() {
        message.insert("reasoning_content".to_owned(), json!(reasoning));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".to_owned(), Value::Array(tool_calls));
    }

    let usage_obj = raw.get("usage").and_then(Value::as_object);
    let (usage_json, usage_totals, token_categories) = if let Some(u) = usage_obj {
        let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
        let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        let cache_read = u
            .get("cache_read_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = u
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let prompt_total = input.saturating_add(cache_read).saturating_add(cache_write);
        let total = prompt_total.saturating_add(output);
        let totals = (prompt_total > 0).then_some((prompt_total, output));
        let cats = totals.and_then(|_| {
            if cache_read == 0 && cache_write == 0 {
                None
            } else {
                Some(niu_storage::RequestTokenCategories {
                    cached_input_tokens: i64::try_from(cache_read).ok(),
                    cache_write_input_tokens: i64::try_from(cache_write).ok(),
                    reasoning_output_tokens: None,
                })
            }
        });
        (
            json!({
                "prompt_tokens": prompt_total,
                "completion_tokens": output,
                "total_tokens": total,
                "prompt_tokens_details": {
                    "text_tokens": input,
                    "cached_tokens": cache_read,
                    "cache_creation_tokens": cache_write
                }
            }),
            totals,
            cats,
        )
    } else {
        (Value::Null, None, None)
    };

    let finish_reason = map_stop_reason(raw.get("stop_reason").and_then(Value::as_str));
    let mut out = json!({
        "id": format!("chatcmpl-{}", Uuid::new_v4()),
        "object": "chat.completion",
        "created": unix_now(),
        "model": public_model,
        "choices": [{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": finish_reason
        }]
    });
    if !usage_json.is_null() {
        out["usage"] = usage_json;
    }
    Ok((out, usage_totals, token_categories))
}

fn translate_bedrock_response(
    raw: &Value,
    public_model: &str,
) -> Result<NativeChatResponseParts, ApiError> {
    let content = raw
        .pointer("/output/message/content")
        .and_then(Value::as_array)
        .ok_or_else(ApiError::upstream_invalid_response)?;

    let mut text = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    for block in content {
        if let Some(t) = block.get("text").and_then(Value::as_str) {
            text.push_str(t);
        }
        if let Some(t) = block
            .pointer("/reasoningContent/reasoningText/text")
            .and_then(Value::as_str)
        {
            reasoning.push_str(t);
        }
        if let Some(tu) = block.get("toolUse").and_then(Value::as_object) {
            let id = tu
                .get("toolUseId")
                .and_then(Value::as_str)
                .ok_or_else(ApiError::upstream_invalid_response)?;
            let name = tu
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(ApiError::upstream_invalid_response)?;
            let input = tu.get("input").cloned().unwrap_or_else(|| json!({}));
            let arguments =
                serde_json::to_string(&input).map_err(|_| ApiError::upstream_invalid_response())?;
            tool_calls.push(json!({
                "id": id,
                "type": "function",
                "function": {
                    "name": name,
                    "arguments": arguments
                }
            }));
        }
    }

    let mut message = Map::new();
    message.insert("role".to_owned(), json!("assistant"));
    if !text.is_empty() || tool_calls.is_empty() {
        message.insert("content".to_owned(), json!(text));
    } else {
        message.insert("content".to_owned(), Value::Null);
    }
    if !reasoning.is_empty() {
        message.insert("reasoning_content".to_owned(), json!(reasoning));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".to_owned(), Value::Array(tool_calls));
    }

    let usage_obj = raw.get("usage").and_then(Value::as_object);
    let (usage_json, usage_totals, token_categories) = if let Some(u) = usage_obj {
        let input = u.get("inputTokens").and_then(Value::as_u64).unwrap_or(0);
        let output = u.get("outputTokens").and_then(Value::as_u64).unwrap_or(0);
        let cache_read = u
            .get("cacheReadInputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = u
            .get("cacheWriteInputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let prompt_total = input.saturating_add(cache_read).saturating_add(cache_write);
        let total = u
            .get("totalTokens")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| prompt_total.saturating_add(output));
        let totals = (prompt_total > 0).then_some((prompt_total, output));
        let cats = totals.and_then(|_| {
            if cache_read == 0 && cache_write == 0 {
                None
            } else {
                Some(niu_storage::RequestTokenCategories {
                    cached_input_tokens: i64::try_from(cache_read).ok(),
                    cache_write_input_tokens: i64::try_from(cache_write).ok(),
                    reasoning_output_tokens: None,
                })
            }
        });
        (
            json!({
                "prompt_tokens": prompt_total,
                "completion_tokens": output,
                "total_tokens": total,
                "prompt_tokens_details": {
                    "text_tokens": input,
                    "cached_tokens": cache_read,
                    "cache_creation_tokens": cache_write
                }
            }),
            totals,
            cats,
        )
    } else {
        (Value::Null, None, None)
    };

    let finish_reason = map_stop_reason(raw.get("stopReason").and_then(Value::as_str));
    let mut out = json!({
        "id": format!("chatcmpl-{}", Uuid::new_v4()),
        "object": "chat.completion",
        "created": unix_now(),
        "model": public_model,
        "choices": [{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": finish_reason
        }]
    });
    if !usage_json.is_null() {
        out["usage"] = usage_json;
    }
    Ok((out, usage_totals, token_categories))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_native_chat(
    state: &AppState,
    public_model: &str,
    model: &ModelConfig,
    api_key: &str,
    messages: &Value,
    optional_params: Map<String, Value>,
    timeout: Duration,
    upstream_client: reqwest::Client,
) -> Result<ProviderResponse, ApiError> {
    let messages_slice = messages
        .as_array()
        .ok_or_else(|| ApiError::invalid_request("messages must be an array"))?;
    let endpoint = native_endpoint_url(model)?;
    let is_anthropic = model.provider == "anthropic";
    let model_max_output = u64::try_from(model.effective_max_output_tokens().max(1))
        .unwrap_or(crate::config::DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS as u64);
    let payload = if is_anthropic {
        build_anthropic_request_body(
            &model.upstream_model,
            messages_slice,
            optional_params,
            model_max_output,
        )?
    } else {
        build_bedrock_request_body(messages_slice, optional_params)?
    };

    let usage_attempt = state.usage.begin();
    let mut request_builder = upstream_client
        .post(&endpoint)
        .timeout(timeout)
        .header(header::CONTENT_TYPE, "application/json")
        .json(&payload);
    if is_anthropic {
        request_builder = request_builder
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01");
    } else {
        request_builder = request_builder.bearer_auth(api_key);
    }

    let upstream = request_builder.send().await.map_err(|error| {
        tracing::warn!(
            model = public_model,
            provider = model.provider,
            timeout = error.is_timeout(),
            connect = error.is_connect(),
            "Native chat upstream request failed"
        );
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_transport(&error)
    })?;
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    if !status.is_success() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let raw = provider_json(upstream).await.map_err(|_| {
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_invalid_response()
    })?;
    let provider_model = provider_reported_model(&raw);
    let (mut value, usage, token_categories) = if is_anthropic {
        translate_anthropic_response(&raw, public_model)?
    } else {
        translate_bedrock_response(&raw, public_model)?
    };
    if let Some((prompt, completion)) = usage {
        usage_attempt.report(&json!({
            "prompt_tokens": prompt,
            "completion_tokens": completion
        }));
    }
    crate::customer_response::sanitize(&mut value);
    Ok(ProviderResponse {
        finish_reasons: niu_storage::RequestChoiceFinish::from_chat_response(&value),
        token_categories,
        response: buffered_json_response(value),
        completed: true,
        usage,
        provider_model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_default_max_tokens_uses_model_effective_capacity_instead_of_4096() {
        let messages = [json!({"role": "user", "content": "Build a snake game"})];
        let body = build_anthropic_request_body("claude-sonnet-4-5", &messages, Map::new(), 64_000)
            .unwrap();
        assert_eq!(body["max_tokens"], 64_000);

        // Explicit caller max_tokens is always honored.
        let mut explicit = Map::new();
        explicit.insert("max_tokens".to_owned(), json!(1024));
        let explicit_body =
            build_anthropic_request_body("claude-sonnet-4-5", &messages, explicit, 64_000).unwrap();
        assert_eq!(explicit_body["max_tokens"], 1024);

        // Extended thinking headroom is respected when it exceeds the model base default.
        let mut thinking = Map::new();
        thinking.insert(
            "thinking".to_owned(),
            json!({"type": "enabled", "budget_tokens": 16_000}),
        );
        let thinking_body =
            build_anthropic_request_body("claude-sonnet-4-5", &messages, thinking, 8_192).unwrap();
        assert_eq!(thinking_body["max_tokens"], 20_096);

        // Zero fallback uses DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS (16_384).
        let fallback_body =
            build_anthropic_request_body("claude-sonnet-4-5", &messages, Map::new(), 0).unwrap();
        assert_eq!(
            fallback_body["max_tokens"],
            crate::config::DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS
        );
    }
}
