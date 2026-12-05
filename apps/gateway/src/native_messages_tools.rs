//! Native client tools for Anthropic Messages. Under the Gateway Pass-Through
//! Charter, the gateway validates transport shape and transports tool blocks
//! faithfully without acting as an offline schema referee.
use serde_json::Value;

const MAX_MEDIA_BASE64_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOOL_COUNT: usize = 512;
const MAX_TOOL_RESULT_ITEMS: usize = 2048;

pub(crate) fn requested(body: &Value) -> bool {
    body.get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty())
        || body.get("tool_choice").is_some_and(|v| !v.is_null())
        || body["messages"].as_array().is_some_and(|messages| {
            messages.iter().any(|m| {
                m["content"].as_array().is_some_and(|parts| {
                    parts
                        .iter()
                        .any(|p| matches!(p["type"].as_str(), Some("tool_use" | "tool_result")))
                })
            })
        })
}

pub(crate) fn valid_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() > "https://".len()
        && url.len() <= 8192
        && !url
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
}

pub(crate) fn valid_base64_payload(data: &str, max_bytes: usize) -> bool {
    !data.is_empty()
        && data.len() <= max_bytes
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\n' | b'\r'))
}

pub(crate) fn valid_image_block(part: &Value) -> bool {
    if part.get("type").and_then(Value::as_str) != Some("image") {
        return false;
    }
    let Some(source) = part.get("source").and_then(Value::as_object) else {
        return false;
    };
    match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            source
                .get("media_type")
                .and_then(Value::as_str)
                .is_some_and(|mime| mime.starts_with("image/"))
                && source
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|data| valid_base64_payload(data, MAX_MEDIA_BASE64_BYTES))
        }
        Some("url") => source
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(valid_https_url),
        Some("file") => source
            .get("file_id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty()),
        _ => false,
    }
}

fn valid_tool_result_content(part: &Value) -> bool {
    match part.get("content") {
        None | Some(Value::Null) | Some(Value::String(_)) => true,
        Some(Value::Array(items)) if items.len() <= MAX_TOOL_RESULT_ITEMS => {
            items.iter().all(|item| {
                let Some(kind) = item.get("type").and_then(Value::as_str) else {
                    return false;
                };
                match kind {
                    "text" => item.get("text").is_some_and(Value::is_string),
                    "image" => valid_image_block(item),
                    // Allow document and future content block types inside tool_result.
                    _ => item.is_object(),
                }
            })
        }
        _ => false,
    }
}

/// Validate basic transport shape of Messages tools & tool history without
/// rejecting compacted histories, unknown fields, or complex JSON schemas.
pub(crate) fn validate_tools(body: &Value) -> Result<bool, ()> {
    if let Some(tools_val) = body.get("tools").filter(|v| !v.is_null()) {
        let tools = tools_val.as_array().ok_or(())?;
        if tools.len() > MAX_TOOL_COUNT {
            return Err(());
        }
        for tool in tools {
            let obj = tool.as_object().ok_or(())?;
            if obj
                .get("name")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(());
            }
            if obj
                .get("description")
                .filter(|v| !v.is_null())
                .is_some_and(|v| !v.is_string())
            {
                return Err(());
            }
            if obj
                .get("input_schema")
                .filter(|v| !v.is_null())
                .is_some_and(|v| !v.is_object())
            {
                return Err(());
            }
        }
    }
    if let Some(choice) = body.get("tool_choice").filter(|v| !v.is_null()) {
        let obj = choice.as_object().ok_or(())?;
        if obj
            .get("disable_parallel_tool_use")
            .filter(|v| !v.is_null())
            .is_some_and(|v| !v.is_boolean())
        {
            return Err(());
        }
        match obj.get("type").and_then(Value::as_str) {
            Some("auto" | "any" | "none") => {}
            Some("tool")
                if obj
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty()) => {}
            _ => return Err(()),
        }
    }
    if let Some(messages) = body.get("messages").and_then(Value::as_array) {
        for message in messages {
            if let Some(parts) = message.get("content").and_then(Value::as_array) {
                for part in parts {
                    match part.get("type").and_then(Value::as_str) {
                        Some("tool_use") => {
                            if part
                                .get("id")
                                .and_then(Value::as_str)
                                .is_none_or(str::is_empty)
                                || part
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .is_none_or(str::is_empty)
                            {
                                return Err(());
                            }
                        }
                        Some("tool_result")
                            if part
                                .get("tool_use_id")
                                .and_then(Value::as_str)
                                .is_none_or(str::is_empty)
                                || !valid_tool_result_content(part)
                                || part
                                    .get("is_error")
                                    .filter(|v| !v.is_null())
                                    .is_some_and(|v| !v.is_boolean()) =>
                        {
                            return Err(());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(requested(body))
}
