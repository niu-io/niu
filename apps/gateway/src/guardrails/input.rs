#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

//! Bounded local text inspection. Protocol extraction and dispatch integration are separate.
use regex::{Regex, RegexBuilder};

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Block,
    Redact,
}

pub struct TextRule {
    expression: Regex,
    action: Action,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Chat,
    Messages,
    GenerateContent,
    Responses,
    Embeddings,
    Decisions,
    VideoText,
}

#[derive(Debug, PartialEq, Eq, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    pub action: Action,
}

/// Compile the effective rule set together so an optional redaction can never
/// conceal original text from a mandatory block rule. No content is logged.
pub struct CompiledInputPolicy {
    rules: Vec<TextRule>,
}

impl CompiledInputPolicy {
    /// Video text extraction only; media coverage and dispatch integration are
    /// separate. Reuses the same original-text block/redaction composition.
    pub fn inspect_video_text(
        &self,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, InspectionError> {
        let content = body
            .get("content")
            .and_then(serde_json::Value::as_array)
            .filter(|items| !items.is_empty())
            .ok_or(InspectionError::UnsupportedContent)?;
        if content.len() > 32 {
            return Err(InspectionError::ResourceLimit);
        }
        let mut total_bytes = 0usize;
        let mut messages = Vec::with_capacity(content.len());
        for item in content {
            let object = item
                .as_object()
                .ok_or(InspectionError::UnsupportedContent)?;
            if object
                .keys()
                .any(|key| !["type", "text", "role"].contains(&key.as_str()))
                || item.get("type").and_then(serde_json::Value::as_str) != Some("text")
            {
                return Err(InspectionError::UnsupportedContent);
            }
            let text = item
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or(InspectionError::UnsupportedContent)?;
            total_bytes = total_bytes
                .checked_add(text.len())
                .filter(|size| *size <= 65_536)
                .ok_or(InspectionError::ResourceLimit)?;
            messages.push(serde_json::json!({"role":"user","content":text}));
        }
        let inspected = inspect_chat(&serde_json::json!({"messages":messages}), &self.rules)?;
        let mut output = body.clone();
        let Some(content) = output["content"].as_array_mut() else {
            return Err(InspectionError::UnsupportedContent);
        };
        for (index, item) in content.iter_mut().enumerate() {
            item["text"] = inspected["messages"][index]["content"].clone();
        }
        Ok(output)
    }

    pub fn compile(configs: &[RuleConfig]) -> Result<Self, InspectionError> {
        if configs.len() > 32 {
            return Err(InspectionError::ResourceLimit);
        }
        let rules = configs
            .iter()
            .map(|config| match (&config.pattern, config.preset) {
                (Some(pattern), None) => TextRule::compile(pattern.as_str(), config.action),
                (None, Some(preset)) => Ok(TextRule::from_preset(preset, config.action)),
                _ => Err(InspectionError::InvalidPattern),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { rules })
    }

    pub fn inspect_output(
        &self,
        protocol: Protocol,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, InspectionError> {
        super::output::inspect(protocol, body, &self.rules)
    }

    pub fn inspect(
        &self,
        protocol: Protocol,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, InspectionError> {
        self.inspect_cow(protocol, body)
            .map(std::borrow::Cow::into_owned)
    }

    pub fn inspect_cow<'a>(
        &self,
        protocol: Protocol,
        body: &'a serde_json::Value,
    ) -> Result<std::borrow::Cow<'a, serde_json::Value>, InspectionError> {
        match protocol {
            Protocol::Chat => inspect_chat_cow(body, &self.rules),
            Protocol::Messages => inspect_messages(body, &self.rules).map(std::borrow::Cow::Owned),
            Protocol::GenerateContent => {
                inspect_generate_content(body, &self.rules).map(std::borrow::Cow::Owned)
            }
            Protocol::Responses => {
                inspect_responses(body, &self.rules).map(std::borrow::Cow::Owned)
            }
            Protocol::Embeddings => {
                inspect_embeddings(body, &self.rules).map(std::borrow::Cow::Owned)
            }
            Protocol::Decisions => {
                inspect_decisions(body, &self.rules).map(std::borrow::Cow::Owned)
            }
            Protocol::VideoText => self.inspect_video_text(body).map(std::borrow::Cow::Owned),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum InspectionError {
    InvalidPattern,
    ResourceLimit,
    Blocked,
    UnsupportedContent,
}

const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PATHS: usize = 65_536;
const MAX_JSON_WALK_DEPTH: usize = 32;

fn escape_pointer_segment(segment: &str) -> String {
    if segment.contains('~') || segment.contains('/') {
        segment.replace('~', "~0").replace('/', "~1")
    } else {
        segment.to_owned()
    }
}

fn push_path(paths: &mut Vec<String>, path: String) -> Result<(), InspectionError> {
    if paths.len() >= MAX_PATHS {
        return Err(InspectionError::ResourceLimit);
    }
    paths.push(path);
    Ok(())
}

/// Recursively collect JSON pointer paths for every string leaf inside a JSON
/// payload (such as tool-call arguments or function responses), preserving all
/// non-string structure untouched.
pub(crate) fn collect_json_string_leaves(
    value: &serde_json::Value,
    base_path: &str,
    paths: &mut Vec<String>,
    depth: usize,
) -> Result<(), InspectionError> {
    if depth > MAX_JSON_WALK_DEPTH {
        return Err(InspectionError::ResourceLimit);
    }
    match value {
        serde_json::Value::String(_) => push_path(paths, base_path.to_owned())?,
        serde_json::Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                collect_json_string_leaves(item, &format!("{base_path}/{idx}"), paths, depth + 1)?;
            }
        }
        serde_json::Value::Object(map) => {
            for (key, val) in map {
                let escaped = escape_pointer_segment(key);
                collect_json_string_leaves(
                    val,
                    &format!("{base_path}/{escaped}"),
                    paths,
                    depth + 1,
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn inspect_paths_cow<'a>(
    body: &'a serde_json::Value,
    paths: &[String],
    rules: &[TextRule],
) -> Result<std::borrow::Cow<'a, serde_json::Value>, InspectionError> {
    if rules.len() > 32 || paths.len() > MAX_PATHS {
        return Err(InspectionError::ResourceLimit);
    }
    let mut total = 0usize;
    for path in paths {
        let text = body
            .pointer(path)
            .and_then(serde_json::Value::as_str)
            .ok_or(InspectionError::UnsupportedContent)?;
        total = total
            .checked_add(text.len())
            .filter(|n| *n <= MAX_TEXT_BYTES)
            .ok_or(InspectionError::ResourceLimit)?;
        if rules
            .iter()
            .any(|rule| matches!(rule.action, Action::Block) && rule.expression.is_match(text))
        {
            return Err(InspectionError::Blocked);
        }
    }
    let has_redact_rules = rules
        .iter()
        .any(|rule| matches!(rule.action, Action::Redact));
    if !has_redact_rules || paths.is_empty() {
        return Ok(std::borrow::Cow::Borrowed(body));
    }
    let mut output: Option<serde_json::Value> = None;
    let mut transformed_bytes = 0usize;
    for path in paths {
        let original = body
            .pointer(path)
            .and_then(serde_json::Value::as_str)
            .ok_or(InspectionError::UnsupportedContent)?;
        let text = inspect_text(original, rules)?;
        transformed_bytes = transformed_bytes
            .checked_add(text.len())
            .filter(|n| *n <= MAX_TEXT_BYTES)
            .ok_or(InspectionError::ResourceLimit)?;
        if text != original {
            let owned = output.get_or_insert_with(|| body.clone());
            *owned
                .pointer_mut(path)
                .ok_or(InspectionError::UnsupportedContent)? = serde_json::Value::String(text);
        }
    }
    Ok(match output {
        Some(owned) => std::borrow::Cow::Owned(owned),
        None => std::borrow::Cow::Borrowed(body),
    })
}

/// Textual message subset only. Returns a transformed clone; failures never mutate input.
/// Native cache metadata contains no inspectable text and is preserved verbatim.
pub(crate) fn valid_message_cache_control(value: &serde_json::Value) -> bool {
    value.as_object().is_some_and(|object| {
        object
            .keys()
            .all(|key| ["type", "ttl"].contains(&key.as_str()))
            && value["type"] == "ephemeral"
            && value
                .get("ttl")
                .is_none_or(|ttl| ttl == "5m" || ttl == "1h")
    })
}

fn collect_generate_content_paths(
    body: &serde_json::Value,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    let invalid = || InspectionError::UnsupportedContent;
    let _object = body.as_object().ok_or_else(invalid)?;
    let contents = body
        .get("contents")
        .and_then(serde_json::Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 8192)
        .ok_or_else(invalid)?;

    let mut content_paths: Vec<String> = Vec::with_capacity(contents.len() + 1);
    if body.get("systemInstruction").is_some_and(|v| !v.is_null()) {
        content_paths.push("/systemInstruction".into());
    }
    for i in 0..contents.len() {
        content_paths.push(format!("/contents/{i}"));
    }

    for path in content_paths {
        let content = body.pointer(&path).ok_or_else(invalid)?;
        let Some(parts) = content.get("parts").and_then(serde_json::Value::as_array) else {
            return Err(invalid());
        };
        if parts.is_empty() || parts.len() > 2048 {
            return Err(invalid());
        }
        for (i, part) in parts.iter().enumerate() {
            let pobj = part.as_object().ok_or_else(invalid)?;
            let part_base = format!("{path}/parts/{i}");
            if pobj.get("text").is_some_and(serde_json::Value::is_string) {
                push_path(paths, format!("{part_base}/text"))?;
            }
            if let Some(call) = pobj
                .get("functionCall")
                .and_then(serde_json::Value::as_object)
                && let Some(args) = call.get("args")
            {
                collect_json_string_leaves(
                    args,
                    &format!("{part_base}/functionCall/args"),
                    paths,
                    0,
                )?;
            }
            if let Some(resp) = pobj
                .get("functionResponse")
                .and_then(serde_json::Value::as_object)
                && let Some(response_val) = resp.get("response")
            {
                collect_json_string_leaves(
                    response_val,
                    &format!("{part_base}/functionResponse/response"),
                    paths,
                    0,
                )?;
            }
            if let Some(code) = pobj
                .get("executableCode")
                .and_then(serde_json::Value::as_object)
                && code.get("code").is_some_and(serde_json::Value::is_string)
            {
                push_path(paths, format!("{part_base}/executableCode/code"))?;
            }
            if let Some(result) = pobj
                .get("codeExecutionResult")
                .and_then(serde_json::Value::as_object)
                && result
                    .get("output")
                    .is_some_and(serde_json::Value::is_string)
            {
                push_path(paths, format!("{part_base}/codeExecutionResult/output"))?;
            }
            // Media parts (inlineData, fileData) and thoughtSignature metadata
            // are preserved untouched without rejecting the request.
        }
    }
    Ok(())
}

/// Native text, thinking, and tool fields are inspected together while
/// preserving media (`inlineData`/`fileData`), `tools`, and `thinkingConfig`.
fn inspect_generate_content(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    let mut paths = Vec::new();
    collect_generate_content_paths(body, &mut paths)?;
    inspect_paths_cow(body, &paths, rules).map(std::borrow::Cow::into_owned)
}

fn collect_messages_paths(
    body: &serde_json::Value,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    let invalid = || InspectionError::UnsupportedContent;
    let _object = body.as_object().ok_or_else(invalid)?;
    if let Some(system) = body.get("system").filter(|v| !v.is_null()) {
        if system.is_string() {
            push_path(paths, "/system".into())?;
        } else if let Some(parts) = system.as_array() {
            for (idx, part) in parts.iter().enumerate() {
                let pobj = part.as_object().ok_or_else(invalid)?;
                if pobj.get("text").is_some_and(serde_json::Value::is_string) {
                    push_path(paths, format!("/system/{idx}/text"))?;
                }
            }
        } else {
            return Err(invalid());
        }
    }
    let messages = body
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .filter(|m| !m.is_empty())
        .ok_or_else(invalid)?;
    for (msg_idx, message) in messages.iter().enumerate() {
        let mobj = message.as_object().ok_or_else(invalid)?;
        let content = mobj.get("content").ok_or_else(invalid)?;
        if content.is_string() {
            push_path(paths, format!("/messages/{msg_idx}/content"))?;
        } else if let Some(blocks) = content.as_array() {
            for (block_idx, block) in blocks.iter().enumerate() {
                let bobj = block.as_object().ok_or_else(invalid)?;
                let base = format!("/messages/{msg_idx}/content/{block_idx}");
                match bobj.get("type").and_then(serde_json::Value::as_str) {
                    Some("text") => {
                        if bobj.get("text").is_some_and(serde_json::Value::is_string) {
                            push_path(paths, format!("{base}/text"))?;
                        }
                    }
                    Some("thinking") => {
                        if bobj
                            .get("thinking")
                            .is_some_and(serde_json::Value::is_string)
                        {
                            push_path(paths, format!("{base}/thinking"))?;
                        }
                    }
                    Some("tool_use") => {
                        if let Some(input) = bobj.get("input") {
                            collect_json_string_leaves(input, &format!("{base}/input"), paths, 0)?;
                        }
                    }
                    Some("tool_result") => {
                        if let Some(res_content) = bobj.get("content") {
                            if res_content.is_string() {
                                push_path(paths, format!("{base}/content"))?;
                            } else if let Some(nested) = res_content.as_array() {
                                for (nested_idx, item) in nested.iter().enumerate() {
                                    if item.get("text").is_some_and(serde_json::Value::is_string) {
                                        push_path(
                                            paths,
                                            format!("{base}/content/{nested_idx}/text"),
                                        )?;
                                    }
                                }
                            }
                        }
                    }
                    // image, document, redacted_thinking, compaction, etc.:
                    // inspect any top-level text field if present, otherwise preserve untouched.
                    _ => {
                        if bobj.get("text").is_some_and(serde_json::Value::is_string) {
                            push_path(paths, format!("{base}/text"))?;
                        }
                    }
                }
            }
        } else {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn inspect_messages(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    let mut paths = Vec::new();
    collect_messages_paths(body, &mut paths)?;
    inspect_paths_cow(body, &paths, rules).map(std::borrow::Cow::into_owned)
}

pub fn inspect_chat(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    inspect_chat_cow(body, rules).map(std::borrow::Cow::into_owned)
}

fn collect_chat_paths(
    body: &serde_json::Value,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    let messages = body
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .filter(|messages| !messages.is_empty())
        .ok_or(InspectionError::UnsupportedContent)?;
    for (index, message) in messages.iter().enumerate() {
        let mobj = message
            .as_object()
            .ok_or(InspectionError::UnsupportedContent)?;
        let role = mobj
            .get("role")
            .and_then(serde_json::Value::as_str)
            .ok_or(InspectionError::UnsupportedContent)?;
        if ![
            "system",
            "developer",
            "user",
            "assistant",
            "tool",
            "function",
        ]
        .contains(&role)
        {
            return Err(InspectionError::UnsupportedContent);
        }
        let has_tool_calls = mobj
            .get("tool_calls")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|calls| !calls.is_empty())
            || mobj
                .get("function_call")
                .is_some_and(serde_json::Value::is_object);
        let has_refusal = mobj
            .get("refusal")
            .is_some_and(serde_json::Value::is_string);
        match mobj.get("content") {
            Some(serde_json::Value::String(_)) => {
                push_path(paths, format!("/messages/{index}/content"))?;
            }
            Some(serde_json::Value::Array(parts)) => {
                for (part_index, part) in parts.iter().enumerate() {
                    let pobj = part
                        .as_object()
                        .ok_or(InspectionError::UnsupportedContent)?;
                    let base = format!("/messages/{index}/content/{part_index}");
                    if pobj.get("text").is_some_and(serde_json::Value::is_string) {
                        push_path(paths, format!("{base}/text"))?;
                    }
                    if pobj
                        .get("thinking")
                        .is_some_and(serde_json::Value::is_string)
                    {
                        push_path(paths, format!("{base}/thinking"))?;
                    }
                    if pobj
                        .get("refusal")
                        .is_some_and(serde_json::Value::is_string)
                    {
                        push_path(paths, format!("{base}/refusal"))?;
                    }
                    // image_url, input_image, image, document, input_audio, file, etc.
                    // are preserved untouched without rejecting the request.
                }
            }
            None | Some(serde_json::Value::Null)
                if role == "assistant" || has_tool_calls || has_refusal => {}
            _ => return Err(InspectionError::UnsupportedContent),
        }
        for field in ["refusal", "reasoning", "reasoning_content"] {
            if mobj.get(field).is_some_and(serde_json::Value::is_string) {
                push_path(paths, format!("/messages/{index}/{field}"))?;
            }
        }
        if let Some(calls) = mobj.get("tool_calls").and_then(serde_json::Value::as_array) {
            for (call_idx, call) in calls.iter().enumerate() {
                if call
                    .pointer("/function/arguments")
                    .is_some_and(serde_json::Value::is_string)
                {
                    push_path(
                        paths,
                        format!("/messages/{index}/tool_calls/{call_idx}/function/arguments"),
                    )?;
                }
            }
        }
        if message
            .pointer("/function_call/arguments")
            .is_some_and(serde_json::Value::is_string)
        {
            push_path(paths, format!("/messages/{index}/function_call/arguments"))?;
        }
    }
    Ok(())
}

pub fn inspect_chat_cow<'a>(
    body: &'a serde_json::Value,
    rules: &[TextRule],
) -> Result<std::borrow::Cow<'a, serde_json::Value>, InspectionError> {
    if rules.len() > 32 {
        return Err(InspectionError::ResourceLimit);
    }
    let mut paths = Vec::new();
    collect_chat_paths(body, &mut paths)?;
    inspect_paths_cow(body, &paths, rules)
}

fn collect_responses_paths(
    body: &serde_json::Value,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    // Stateful server-side references cannot be inspected locally and remain fail-closed.
    if ["previous_response_id", "conversation", "prompt"]
        .iter()
        .any(|key| body.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err(InspectionError::UnsupportedContent);
    }
    match body.get("instructions") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(_)) => push_path(paths, "/instructions".into())?,
        Some(_) => return Err(InspectionError::UnsupportedContent),
    }
    let input = body
        .get("input")
        .ok_or(InspectionError::UnsupportedContent)?;
    if input.is_string() {
        push_path(paths, "/input".into())?;
    } else if let Some(items) = input.as_array().filter(|items| !items.is_empty()) {
        for (idx, item) in items.iter().enumerate() {
            let obj = item
                .as_object()
                .ok_or(InspectionError::UnsupportedContent)?;
            let base = format!("/input/{idx}");
            match obj.get("type").and_then(serde_json::Value::as_str) {
                Some("function_call") => {
                    if obj
                        .get("arguments")
                        .is_some_and(serde_json::Value::is_string)
                    {
                        push_path(paths, format!("{base}/arguments"))?;
                    }
                }
                Some("function_call_output") => match obj.get("output") {
                    Some(serde_json::Value::String(_)) => {
                        push_path(paths, format!("{base}/output"))?;
                    }
                    Some(serde_json::Value::Array(parts)) => {
                        for (part_idx, part) in parts.iter().enumerate() {
                            if part.get("text").is_some_and(serde_json::Value::is_string) {
                                push_path(paths, format!("{base}/output/{part_idx}/text"))?;
                            }
                        }
                    }
                    _ => {}
                },
                Some("reasoning") => {
                    if let Some(summary) = obj.get("summary").and_then(serde_json::Value::as_array)
                    {
                        for (part_idx, part) in summary.iter().enumerate() {
                            if part.get("text").is_some_and(serde_json::Value::is_string) {
                                push_path(paths, format!("{base}/summary/{part_idx}/text"))?;
                            }
                        }
                    }
                    if let Some(content) = obj.get("content").and_then(serde_json::Value::as_array)
                    {
                        for (part_idx, part) in content.iter().enumerate() {
                            if part.get("text").is_some_and(serde_json::Value::is_string) {
                                push_path(paths, format!("{base}/content/{part_idx}/text"))?;
                            }
                        }
                    }
                }
                _ => {
                    if let Some(content) = obj.get("content") {
                        if content.is_string() {
                            push_path(paths, format!("{base}/content"))?;
                        } else if let Some(parts) = content.as_array() {
                            for (part_idx, part) in parts.iter().enumerate() {
                                if part.get("text").is_some_and(serde_json::Value::is_string) {
                                    push_path(paths, format!("{base}/content/{part_idx}/text"))?;
                                }
                                if part
                                    .get("refusal")
                                    .is_some_and(serde_json::Value::is_string)
                                {
                                    push_path(paths, format!("{base}/content/{part_idx}/refusal"))?;
                                }
                                // input_image, input_file, input_audio preserved untouched.
                            }
                        }
                    } else if obj.get("text").is_some_and(serde_json::Value::is_string) {
                        push_path(paths, format!("{base}/text"))?;
                    }
                }
            }
        }
    } else {
        return Err(InspectionError::UnsupportedContent);
    }
    Ok(())
}

/// Self-contained Responses inspection. Inspects instructions, message text,
/// reasoning text, tool calls, and tool outputs while preserving tools,
/// vision/PDF inputs, and encrypted reasoning untouched. Stateful references
/// (`previous_response_id`, `conversation`, `prompt`) remain fail-closed.
pub fn inspect_responses(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    if rules.len() > 32 {
        return Err(InspectionError::ResourceLimit);
    }
    let mut paths = Vec::new();
    collect_responses_paths(body, &mut paths)?;
    inspect_paths_cow(body, &paths, rules).map(std::borrow::Cow::into_owned)
}

/// Text Embeddings inputs only. Encoded token IDs are not inspectable text.
pub fn inspect_embeddings(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    let input = body
        .get("input")
        .ok_or(InspectionError::UnsupportedContent)?;
    let mut paths = Vec::new();
    if input.is_string() {
        push_path(&mut paths, "/input".into())?;
    } else if let Some(items) = input
        .as_array()
        .filter(|items| !items.is_empty() && items.len() <= 4096)
    {
        for (idx, item) in items.iter().enumerate() {
            if !item.is_string() {
                return Err(InspectionError::UnsupportedContent);
            }
            push_path(&mut paths, format!("/input/{idx}"))?;
        }
    } else {
        return Err(InspectionError::UnsupportedContent);
    }
    inspect_paths_cow(body, &paths, rules).map(std::borrow::Cow::into_owned)
}

fn collect_decisions_value_paths(
    value: &serde_json::Value,
    prefix: &str,
    depth: usize,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    if depth > MAX_JSON_WALK_DEPTH {
        return Err(InspectionError::ResourceLimit);
    }
    match value {
        serde_json::Value::String(_) => push_path(paths, prefix.to_owned())?,
        serde_json::Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                collect_decisions_value_paths(item, &format!("{prefix}/{idx}"), depth + 1, paths)?;
            }
        }
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let escaped = escape_pointer_segment(key);
                collect_decisions_value_paths(
                    child,
                    &format!("{prefix}/{escaped}"),
                    depth + 1,
                    paths,
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn collect_decisions_paths(
    body: &serde_json::Value,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    let Some(obj) = body.as_object() else {
        return Err(InspectionError::UnsupportedContent);
    };
    if let Some(state) = obj.get("state")
        && !state.is_null()
    {
        collect_decisions_value_paths(state, "/state", 1, paths)?;
    }
    if let Some(questions) = obj.get("questions")
        && !questions.is_null()
    {
        collect_decisions_value_paths(questions, "/questions", 1, paths)?;
    }
    Ok(())
}

pub fn inspect_decisions(
    body: &serde_json::Value,
    rules: &[TextRule],
) -> Result<serde_json::Value, InspectionError> {
    let mut paths = Vec::new();
    collect_decisions_paths(body, &mut paths)?;
    inspect_paths_cow(body, &paths, rules).map(std::borrow::Cow::into_owned)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    EmailV1,
    ApiKeyPrefixV1,
    NiuApiKeyV1,
}

impl Preset {
    pub fn pattern(self) -> &'static str {
        match self {
            Self::NiuApiKeyV1 => r"\bniu_[a-f0-9]{64}\b",
            Self::EmailV1 => r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b",
            Self::ApiKeyPrefixV1 => {
                r"\b(?:sk-(?:or-v1-|proj-)?|ghp_|github_pat_)[A-Za-z0-9_-]{16,}\b"
            }
        }
    }

    /// Preset patterns are fixed at compile time; the regression test below
    /// proves every preset builds. The expect is therefore infallible.
    #[allow(clippy::expect_used)]
    pub fn regex(self) -> &'static Regex {
        static NIU_API_KEY: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
            RegexBuilder::new(Preset::NiuApiKeyV1.pattern())
                .size_limit(256 * 1024)
                .dfa_size_limit(256 * 1024)
                .nest_limit(64)
                .build()
                .expect("valid preset regex")
        });
        static EMAIL: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
            RegexBuilder::new(Preset::EmailV1.pattern())
                .size_limit(256 * 1024)
                .dfa_size_limit(256 * 1024)
                .nest_limit(64)
                .build()
                .expect("valid preset regex")
        });
        static API_KEY_PREFIX: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
            RegexBuilder::new(Preset::ApiKeyPrefixV1.pattern())
                .size_limit(256 * 1024)
                .dfa_size_limit(256 * 1024)
                .nest_limit(64)
                .build()
                .expect("valid preset regex")
        });
        match self {
            Self::NiuApiKeyV1 => &NIU_API_KEY,
            Self::EmailV1 => &EMAIL,
            Self::ApiKeyPrefixV1 => &API_KEY_PREFIX,
        }
    }
}

#[derive(Default)]
struct RegexCache {
    entries: std::collections::HashMap<String, Regex>,
    order: std::collections::VecDeque<String>,
}

impl TextRule {
    pub fn from_preset(preset: Preset, action: Action) -> Self {
        Self {
            expression: preset.regex().clone(),
            action,
        }
    }

    pub fn compile(pattern: &str, action: Action) -> Result<Self, InspectionError> {
        if pattern.is_empty() || pattern.len() > 4096 {
            return Err(InspectionError::ResourceLimit);
        }
        static COMPILED_REGEX_CACHE: std::sync::LazyLock<std::sync::Mutex<RegexCache>> =
            std::sync::LazyLock::new(|| std::sync::Mutex::new(RegexCache::default()));
        if let Ok(cache) = COMPILED_REGEX_CACHE.lock()
            && let Some(expression) = cache.entries.get(pattern)
        {
            return Ok(Self {
                expression: expression.clone(),
                action,
            });
        }
        let expression = RegexBuilder::new(pattern)
            .size_limit(256 * 1024)
            .dfa_size_limit(256 * 1024)
            .nest_limit(64)
            .build()
            .map_err(|_| InspectionError::InvalidPattern)?;
        if let Ok(mut cache) = COMPILED_REGEX_CACHE.lock()
            && !cache.entries.contains_key(pattern)
        {
            while cache.entries.len() >= 512 {
                if let Some(evict_key) = cache.order.pop_front() {
                    cache.entries.remove(&evict_key);
                } else {
                    break;
                }
            }
            let owned = pattern.to_owned();
            cache.order.push_back(owned.clone());
            cache.entries.insert(owned, expression.clone());
        }
        Ok(Self { expression, action })
    }
}

pub fn inspect_text(text: &str, rules: &[TextRule]) -> Result<String, InspectionError> {
    if text.len() > MAX_TEXT_BYTES || rules.len() > 32 {
        return Err(InspectionError::ResourceLimit);
    }
    // Block checks inspect originals: earlier redaction cannot hide a mandatory denial.
    if rules
        .iter()
        .any(|rule| matches!(rule.action, Action::Block) && rule.expression.is_match(text))
    {
        return Err(InspectionError::Blocked);
    }
    let mut output = text.to_owned();
    for rule in rules
        .iter()
        .filter(|rule| matches!(rule.action, Action::Redact))
    {
        let mut matches = rule.expression.find_iter(&output).peekable();
        if matches.peek().is_none() {
            continue;
        }
        let mut transformed = String::with_capacity(output.len());
        let mut offset = 0;
        for found in matches {
            let additional = found.start() - offset + "[REDACTED]".len();
            if transformed
                .len()
                .checked_add(additional)
                .is_none_or(|n| n > MAX_TEXT_BYTES)
            {
                return Err(InspectionError::ResourceLimit);
            }
            transformed.push_str(&output[offset..found.start()]);
            transformed.push_str("[REDACTED]");
            offset = found.end();
        }
        if transformed
            .len()
            .checked_add(output.len() - offset)
            .is_none_or(|n| n > MAX_TEXT_BYTES)
        {
            return Err(InspectionError::ResourceLimit);
        }
        transformed.push_str(&output[offset..]);
        output = transformed;
    }
    Ok(output)
}

#[derive(Debug)]
pub enum WorkerError {
    Busy,
    Failed,
    Deadline,
}

/// No unbounded work queue. A cancelled waiter cannot release a running job's slot.
pub async fn run_bounded<T: Send + 'static>(
    slots: std::sync::Arc<tokio::sync::Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, WorkerError> {
    let permit = match slots.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => tokio::time::timeout(std::time::Duration::from_millis(25), slots.acquire_owned())
            .await
            .map_err(|_| WorkerError::Busy)?
            .map_err(|_| WorkerError::Busy)?,
    };
    let job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), job)
        .await
        .map_err(|_| WorkerError::Deadline)?
        .map_err(|_| WorkerError::Failed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_preset_regex_compiles() {
        for preset in [
            super::Preset::NiuApiKeyV1,
            super::Preset::EmailV1,
            super::Preset::ApiKeyPrefixV1,
        ] {
            let _ = preset.regex();
        }
    }

    use super::*;

    #[test]
    fn video_detector_text_preserves_order_and_rejects_uncovered_media() {
        let body = serde_json::json!({"content":[{"type":"text","text":"雪 first"},
            {"type":"text","text":"second"}]});
        assert_eq!(
            detector_text(Protocol::VideoText, &body).unwrap(),
            "雪 first\nsecond"
        );
        let media = serde_json::json!({"content":[{"type":"text","text":"first"},
            {"type":"image_url","image_url":{"url":"https://fixture.example/a"}}]});
        assert_eq!(
            detector_text(Protocol::VideoText, &media),
            Err(InspectionError::UnsupportedContent)
        );
        assert_eq!(
            CompiledInputPolicy::compile(&[]).unwrap().inspect_output(
                Protocol::VideoText,
                &serde_json::json!({"status":"succeeded"})
            ),
            Err(InspectionError::UnsupportedContent)
        );
    }

    #[test]
    fn video_text_extraction_rejects_excess_items_and_bytes() {
        let policy = CompiledInputPolicy::compile(&[]).unwrap();
        let item = serde_json::json!({"type":"text","text":"short"});
        let many = serde_json::json!({"content": vec![item; 33]});
        assert_eq!(
            policy.inspect_video_text(&many),
            Err(InspectionError::ResourceLimit)
        );
        let large = serde_json::json!({"content":[{"type":"text","text":"x".repeat(65_537)}]});
        assert_eq!(
            policy.inspect_video_text(&large),
            Err(InspectionError::ResourceLimit)
        );
        let split = serde_json::json!({"content":[{"type":"text","text":"x".repeat(32_769)},
            {"type":"text","text":"y".repeat(32_768)}]});
        assert_eq!(
            policy.inspect_video_text(&split),
            Err(InspectionError::ResourceLimit)
        );
    }

    #[test]
    fn video_text_preserves_controls_and_never_claims_media_coverage() {
        let redact = RuleConfig {
            pattern: Some("secret".into()),
            preset: None,
            action: Action::Redact,
        };
        let policy = CompiledInputPolicy::compile(std::slice::from_ref(&redact)).unwrap();
        let body = serde_json::json!({"model":"video","duration":5,"content":[
            {"type":"text","text":"雪 secret","role":"prompt"},
            {"type":"text","text":"second"}]});
        let output = policy.inspect_video_text(&body).unwrap();
        assert_eq!(output["duration"], body["duration"]);
        assert_eq!(output["model"], body["model"]);
        assert_eq!(output["content"][0]["role"], "prompt");
        assert_eq!(output["content"][0]["text"], "雪 [REDACTED]");
        assert_eq!(output["content"][1], body["content"][1]);
        let block = RuleConfig {
            action: Action::Block,
            ..redact.clone()
        };
        let combined = CompiledInputPolicy::compile(&[redact, block]).unwrap();
        assert_eq!(
            combined.inspect_video_text(&body),
            Err(InspectionError::Blocked)
        );
        let media = serde_json::json!({"content":[{"type":"image_url","image_url":{"url":"https://fixture.example/a"}}]});
        assert_eq!(
            policy.inspect_video_text(&media),
            Err(InspectionError::UnsupportedContent)
        );
        assert_eq!(body["content"][0]["text"], "雪 secret");
    }

    #[test]
    fn compiled_effective_policy_blocks_original_text_across_protocols() {
        let configs = vec![
            RuleConfig {
                pattern: Some("fixture-secret".into()),
                preset: None,
                action: Action::Redact,
            },
            RuleConfig {
                pattern: Some("fixture-secret".into()),
                preset: None,
                action: Action::Block,
            },
        ];
        let policy = CompiledInputPolicy::compile(&configs).unwrap();
        for (protocol, body) in [
            (
                Protocol::Chat,
                serde_json::json!({"messages":[{"role":"user","content":"雪 fixture-secret"}]}),
            ),
            (
                Protocol::Responses,
                serde_json::json!({"input":"雪 fixture-secret"}),
            ),
            (
                Protocol::Embeddings,
                serde_json::json!({"input":["clean","雪 fixture-secret"]}),
            ),
        ] {
            let original = body.clone();
            assert_eq!(
                policy.inspect(protocol, &body),
                Err(InspectionError::Blocked)
            );
            assert_eq!(body, original);
        }
    }

    #[test]
    fn shared_rule_configuration_is_versioned_exact_and_bounded() {
        let preset: RuleConfig =
            serde_json::from_value(serde_json::json!({"preset":"email_v1","action":"redact"}))
                .unwrap();
        assert_eq!(
            serde_json::to_value(&preset).unwrap(),
            serde_json::json!({"preset":"email_v1","action":"redact"})
        );
        let body = serde_json::json!({"input":"雪 test@example.com"});
        assert_eq!(
            CompiledInputPolicy::compile(std::slice::from_ref(&preset))
                .unwrap()
                .inspect(Protocol::Embeddings, &body)
                .unwrap(),
            serde_json::json!({"input":"雪 [REDACTED]"})
        );
        assert!(matches!(
            CompiledInputPolicy::compile(&vec![preset.clone(); 33]),
            Err(InspectionError::ResourceLimit)
        ));
        let mut conflicting = preset;
        conflicting.pattern = Some("other".into());
        assert!(matches!(
            CompiledInputPolicy::compile(&[conflicting]),
            Err(InspectionError::InvalidPattern)
        ));
        for input in [
            serde_json::json!({"preset":"unversioned","action":"redact"}),
            serde_json::json!({"pattern":"fixture","action":"redact","extra":"ignored"}),
        ] {
            assert!(serde_json::from_value::<RuleConfig>(input).is_err());
        }
    }
    #[tokio::test]
    async fn cancelled_waiter_keeps_worker_slot_until_work_finishes() {
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = tokio::sync::oneshot::channel();
        let worker_slots = slots.clone();
        let task = tokio::spawn(async move {
            run_bounded(worker_slots, move || {
                started_tx.send(()).unwrap();
                finish_rx.blocking_recv().unwrap();
            })
            .await
        });
        started_rx.await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(slots.available_permits(), 0);
        assert!(matches!(
            run_bounded(slots.clone(), || ()).await,
            Err(WorkerError::Busy)
        ));
        finish_tx.send(()).unwrap();
        let permit = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            slots.clone().acquire_owned(),
        )
        .await
        .unwrap()
        .unwrap();
        drop(permit);
        assert_eq!(run_bounded(slots, || 7).await.unwrap(), 7);
    }

    #[tokio::test]
    async fn deadline_keeps_running_worker_bounded_and_recovers_after_completion() {
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = tokio::sync::oneshot::channel();
        let worker_slots = slots.clone();
        let task = tokio::spawn(async move {
            run_bounded(worker_slots, move || {
                started_tx.send(()).unwrap();
                finish_rx.blocking_recv().unwrap();
            })
            .await
        });
        started_rx.await.unwrap();
        let result = task.await.unwrap();
        assert!(matches!(result, Err(WorkerError::Deadline)));
        assert_eq!(slots.available_permits(), 0);
        assert!(matches!(
            run_bounded(slots.clone(), || ()).await,
            Err(WorkerError::Busy)
        ));
        finish_tx.send(()).unwrap();
        let permit = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            slots.clone().acquire_owned(),
        )
        .await
        .unwrap()
        .unwrap();
        drop(permit);
        assert_eq!(run_bounded(slots, || 7).await.unwrap(), 7);
    }

    #[tokio::test]
    async fn failed_worker_releases_capacity_without_returning_its_payload() {
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let result: Result<(), WorkerError> = run_bounded(slots.clone(), || {
            panic!("synthetic worker failure");
        })
        .await;
        assert!(matches!(result, Err(WorkerError::Failed)));
        assert_eq!(slots.available_permits(), 1);
        assert_eq!(run_bounded(slots, || 7).await.unwrap(), 7);
    }

    #[test]
    fn niu_key_preset_matches_issued_shape_without_changing_existing_preset() {
        let token = format!("niu_{}", "a".repeat(64));
        let block = TextRule::compile(Preset::NiuApiKeyV1.pattern(), Action::Block).unwrap();
        assert_eq!(
            inspect_text(&token, &[block]),
            Err(InspectionError::Blocked)
        );
        let redact = TextRule::compile(Preset::NiuApiKeyV1.pattern(), Action::Redact).unwrap();
        assert_eq!(
            inspect_text(&format!("授权 '{token}' 🐂"), &[redact]).unwrap(),
            "授权 '[REDACTED]' 🐂"
        );
        for text in [
            format!("niu_{}", "a".repeat(63)),
            format!("niu_{}", "a".repeat(65)),
            format!("niu_{}", "z".repeat(64)),
            format!("prefix{token}"),
            "niu_example".to_owned(),
        ] {
            let rule = TextRule::compile(Preset::NiuApiKeyV1.pattern(), Action::Block).unwrap();
            assert_eq!(inspect_text(&text, &[rule]).unwrap(), text);
        }
        let prior = TextRule::compile(Preset::ApiKeyPrefixV1.pattern(), Action::Block).unwrap();
        assert_eq!(inspect_text(&token, &[prior]).unwrap(), token);
        let config: RuleConfig =
            serde_json::from_value(serde_json::json!({"preset":"niu_api_key_v1","action":"block"}))
                .unwrap();
        assert_eq!(config.preset, Some(Preset::NiuApiKeyV1));
    }

    #[test]
    fn preset_coverage_is_explicit_and_does_not_claim_universal_detection() {
        let email = TextRule::compile(Preset::EmailV1.pattern(), Action::Redact).unwrap();
        assert_eq!(
            inspect_text("Contact fixture@example.test 🐂", &[email]).unwrap(),
            "Contact [REDACTED] 🐂"
        );
        let keys = TextRule::compile(Preset::ApiKeyPrefixV1.pattern(), Action::Block).unwrap();
        let token = format!("{}{}", "sk-or-v1-", "x".repeat(20));
        assert_eq!(inspect_text(&token, &[keys]), Err(InspectionError::Blocked));
        for text in [
            "sk-short",
            "opaque credentials without a known prefix",
            "name@example",
            "用户@例子.测试",
        ] {
            let rules = [
                TextRule::compile(Preset::EmailV1.pattern(), Action::Block).unwrap(),
                TextRule::compile(Preset::ApiKeyPrefixV1.pattern(), Action::Block).unwrap(),
            ];
            assert_eq!(inspect_text(text, &rules).unwrap(), text);
        }
        // Example addresses are still matches: this preset is syntax matching, not classification.
        assert_eq!(
            inspect_text(
                "docs@example.test",
                &[TextRule::compile(Preset::EmailV1.pattern(), Action::Block).unwrap()]
            ),
            Err(InspectionError::Blocked)
        );
    }

    #[test]
    fn unicode_redaction_preserves_boundaries_and_block_precedence() {
        let redact = TextRule::compile("秘密", Action::Redact).unwrap();
        assert_eq!(
            inspect_text("hello 秘密 🐂", &[redact]).unwrap(),
            "hello [REDACTED] 🐂"
        );
        let rules = [
            TextRule::compile("secret", Action::Redact).unwrap(),
            TextRule::compile("secret", Action::Block).unwrap(),
        ];
        assert_eq!(
            inspect_text("secret", &rules),
            Err(InspectionError::Blocked)
        );
        assert_eq!(inspect_text("benign", &rules).unwrap(), "benign");
    }
    #[test]
    fn patterns_inputs_and_output_growth_are_bounded() {
        assert!(TextRule::compile("(", Action::Block).is_err());
        assert!(TextRule::compile(&"a".repeat(4097), Action::Block).is_err());
        assert_eq!(
            inspect_text(&"a".repeat(MAX_TEXT_BYTES + 1), &[]),
            Err(InspectionError::ResourceLimit)
        );
        let rule = TextRule::compile("a", Action::Redact).unwrap();
        assert_eq!(
            inspect_text(&"a".repeat(2_000_000), &[rule]),
            Err(InspectionError::ResourceLimit)
        );
    }

    #[test]
    fn responses_inspects_instructions_and_nested_text_without_changing_protocol() {
        use serde_json::json;
        let original = json!({"model":"secret-model","instructions":"秘密", "input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"hello 秘密"}]}],"stream":true});
        let transformed = inspect_responses(
            &original,
            &[TextRule::compile("秘密", Action::Redact).unwrap()],
        )
        .unwrap();
        assert_eq!(transformed["instructions"], "[REDACTED]");
        assert_eq!(
            transformed["input"][0]["content"][0],
            json!({"type":"input_text","text":"hello [REDACTED]"})
        );
        assert_eq!(transformed["model"], original["model"]);
        assert_eq!(transformed["stream"], true);
        assert_eq!(original["instructions"], "秘密");
        let rules = [
            TextRule::compile("secret", Action::Redact).unwrap(),
            TextRule::compile("secret", Action::Block).unwrap(),
        ];
        assert_eq!(
            inspect_responses(&json!({"instructions":"secret","input":"benign"}), &rules),
            Err(InspectionError::Blocked)
        );
        // Tools, function_call_output, and vision inputs succeed cleanly while still inspecting text.
        assert!(inspect_responses(&json!({"input":"safe","tools":[]}), &rules).is_ok());
        assert_eq!(
            inspect_responses(
                &json!({"input":[{"type":"function_call_output","output":"secret"}]}),
                &rules
            ),
            Err(InspectionError::Blocked)
        );
        assert!(
            inspect_responses(
                &json!({"input":[{"role":"user","content":[{"type":"input_image","image_url":"data:image/png;base64,AAAA"},{"type":"input_text","text":"safe"}]}]}),
                &rules
            )
            .is_ok()
        );
        for body in [
            json!({"input":"safe","previous_response_id":"hidden"}),
            json!({"input":"safe","conversation":"hidden"}),
            json!({"input":[],"instructions":"safe"}),
        ] {
            assert_eq!(
                inspect_responses(&body, &rules),
                Err(InspectionError::UnsupportedContent)
            );
        }
    }

    #[test]
    fn embeddings_text_is_inspected_as_a_batch_and_encoded_tokens_fail_closed() {
        use serde_json::json;
        let original = json!({"model":"secret-model","input":["hello 秘密 🐂","benign"],"dimensions":32,"encoding_format":"base64"});
        let output = inspect_embeddings(
            &original,
            &[TextRule::compile("秘密", Action::Redact).unwrap()],
        )
        .unwrap();
        assert_eq!(output["input"], json!(["hello [REDACTED] 🐂", "benign"]));
        assert_eq!(output["dimensions"], 32);
        assert_eq!(output["encoding_format"], "base64");
        assert_eq!(original["input"][0], "hello 秘密 🐂");
        let rules = [
            TextRule::compile("secret", Action::Redact).unwrap(),
            TextRule::compile("secret", Action::Block).unwrap(),
        ];
        assert_eq!(
            inspect_embeddings(&json!({"input":["safe","secret"]}), &rules),
            Err(InspectionError::Blocked)
        );
        for input in [
            json!([1, 2]),
            json!([[1, 2], [3]]),
            json!(["text", 1]),
            json!([]),
            json!(null),
        ] {
            assert_eq!(
                inspect_embeddings(&json!({"input":input}), &rules),
                Err(InspectionError::UnsupportedContent)
            );
        }
        assert_eq!(
            inspect_embeddings(
                &json!({"input":["x".repeat(9_000_000),"x".repeat(9_000_000)]}),
                &[]
            ),
            Err(InspectionError::ResourceLimit)
        );
    }

    #[test]
    fn chat_redaction_preserves_tools_vision_and_inspects_tool_arguments() {
        use serde_json::json;
        let body = json!({
            "model":"secret-model",
            "tools":[{"type":"function","function":{"name":"lookup"}}],
            "messages":[
                {"role":"system","content":"秘密"},
                {"role":"user","content":[{"type":"text","text":"hello 秘密"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]},
                {"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"lookup","arguments":"{\"q\":\"秘密\"}"}}]}
            ]
        });
        let rule = TextRule::compile("秘密", Action::Redact).unwrap();
        let transformed = inspect_chat(&body, &[rule]).unwrap();
        assert_eq!(transformed["model"], "secret-model");
        assert_eq!(
            transformed["messages"][1]["content"][0]["text"],
            "hello [REDACTED]"
        );
        assert_eq!(
            transformed["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AAAA"
        );
        assert_eq!(
            transformed["messages"][2]["tool_calls"][0]["function"]["arguments"],
            "{\"q\":\"[REDACTED]\"}"
        );
        assert_eq!(body["messages"][0]["content"], "秘密");
        assert_eq!(
            inspect_chat(&json!({"messages":[{"role":"user","content":null}]}), &[]),
            Err(InspectionError::UnsupportedContent)
        );
    }

    #[test]
    fn all_protocols_allow_tools_thinking_and_vision_while_enforcing_secret_rules() {
        use serde_json::json;
        let redact = TextRule::compile("sk-secret-123", Action::Redact).unwrap();
        let block = TextRule::compile("BLOCKME", Action::Block).unwrap();

        // Messages (Claude Code style): tools + thinking + tool_use + tool_result + image/PDF
        let msg = json!({
            "system":[{"type":"text","text":"sys sk-secret-123","cache_control":{"type":"ephemeral"}}],
            "tools":[{"name":"read_file","input_schema":{"type":"object"}}],
            "thinking":{"type":"enabled","budget_tokens":4096},
            "messages":[
                {"role":"user","content":[
                    {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}},
                    {"type":"document","source":{"type":"base64","media_type":"application/pdf","data":"AAAA"}},
                    {"type":"text","text":"check sk-secret-123"}
                ]},
                {"role":"assistant","content":[
                    {"type":"thinking","thinking":"plan sk-secret-123","signature":"sig1"},
                    {"type":"redacted_thinking","data":"opaque"},
                    {"type":"tool_use","id":"t1","name":"read_file","input":{"path":"/tmp/sk-secret-123"}}
                ]},
                {"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"found sk-secret-123"}]}
                ]}
            ]
        });
        let redacted = inspect_messages(&msg, &[redact]).unwrap();
        assert_eq!(redacted["system"][0]["text"], "sys [REDACTED]");
        assert_eq!(
            redacted["messages"][0]["content"][2]["text"],
            "check [REDACTED]"
        );
        assert_eq!(
            redacted["messages"][1]["content"][0]["thinking"],
            "plan [REDACTED]"
        );
        assert_eq!(redacted["messages"][1]["content"][1]["data"], "opaque");
        assert_eq!(
            redacted["messages"][1]["content"][2]["input"]["path"],
            "/tmp/[REDACTED]"
        );
        assert_eq!(
            redacted["messages"][2]["content"][0]["content"][0]["text"],
            "found [REDACTED]"
        );

        let msg_blocked = json!({
            "tools":[{"name":"read_file","input_schema":{"type":"object"}}],
            "messages":[{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"read_file","input":{"path":"BLOCKME"}}]}]
        });
        assert_eq!(
            inspect_messages(&msg_blocked, &[block]),
            Err(InspectionError::Blocked)
        );

        // GenerateContent: tools + thinkingConfig + inlineData + functionCall/functionResponse
        let redact2 = TextRule::compile("sk-secret-123", Action::Redact).unwrap();
        let gc = json!({
            "tools":[{"functionDeclarations":[{"name":"lookup"}]}],
            "generationConfig":{"thinkingConfig":{"thinkingBudget":-1,"includeThoughts":true}},
            "contents":[
                {"role":"user","parts":[{"inlineData":{"mimeType":"image/png","data":"AAAA"}},{"text":"ask sk-secret-123"}]},
                {"role":"model","parts":[{"functionCall":{"name":"lookup","args":{"q":"sk-secret-123"}},"thoughtSignature":"sig"}]},
                {"role":"user","parts":[{"functionResponse":{"name":"lookup","response":{"out":"sk-secret-123"}}}]}
            ]
        });
        let gc_out = inspect_generate_content(&gc, &[redact2]).unwrap();
        assert_eq!(gc_out["contents"][0]["parts"][1]["text"], "ask [REDACTED]");
        assert_eq!(
            gc_out["contents"][1]["parts"][0]["functionCall"]["args"]["q"],
            "[REDACTED]"
        );
        assert_eq!(
            gc_out["contents"][2]["parts"][0]["functionResponse"]["response"]["out"],
            "[REDACTED]"
        );
    }
}

/// Validates the same bounded textual subset as local input rules, then sends
/// content fields only. Field boundaries are explicit newline separators.
pub fn detector_text(
    protocol: Protocol,
    body: &serde_json::Value,
) -> Result<String, InspectionError> {
    if protocol == Protocol::VideoText {
        let validated = CompiledInputPolicy::compile(&[])?.inspect_cow(protocol, body)?;
        let mut texts = Vec::new();
        for item in validated["content"]
            .as_array()
            .ok_or(InspectionError::UnsupportedContent)?
        {
            if let Some(text) = item.get("text").and_then(serde_json::Value::as_str) {
                texts.push(text.to_owned());
            }
        }
        let text = texts.join("\n");
        if text.len() > 65_536 {
            return Err(InspectionError::ResourceLimit);
        }
        return Ok(text);
    }
    let mut paths = Vec::new();
    match protocol {
        Protocol::Chat => collect_chat_paths(body, &mut paths)?,
        Protocol::Messages => collect_messages_paths(body, &mut paths)?,
        Protocol::GenerateContent => collect_generate_content_paths(body, &mut paths)?,
        Protocol::Responses => collect_responses_paths(body, &mut paths)?,
        Protocol::Embeddings => {
            let input = body
                .get("input")
                .ok_or(InspectionError::UnsupportedContent)?;
            if input.is_string() {
                push_path(&mut paths, "/input".into())?;
            } else if let Some(items) = input
                .as_array()
                .filter(|items| !items.is_empty() && items.len() <= 4096)
            {
                for (idx, item) in items.iter().enumerate() {
                    if !item.is_string() {
                        return Err(InspectionError::UnsupportedContent);
                    }
                    push_path(&mut paths, format!("/input/{idx}"))?;
                }
            } else {
                return Err(InspectionError::UnsupportedContent);
            }
        }
        Protocol::Decisions => collect_decisions_paths(body, &mut paths)?,
        Protocol::VideoText => unreachable!(),
    }
    let mut texts = Vec::with_capacity(paths.len());
    for path in &paths {
        if let Some(text) = body.pointer(path).and_then(serde_json::Value::as_str) {
            texts.push(text);
        }
    }
    let text = texts.join("\n");
    if text.len() > 65_536 {
        return Err(InspectionError::ResourceLimit);
    }
    Ok(text)
}

#[cfg(test)]
mod detector_extraction_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn detector_text_extracts_only_validated_content_with_unicode_and_boundaries() {
        assert_eq!(detector_text(Protocol::Chat, &json!({"model":"do-not-send","messages":[{"role":"user","name":"do-not-send","content":[{"type":"text","text":"牛元"},{"type":"text","text":"hello"}]}]})).unwrap(), "牛元\nhello");
        assert_eq!(detector_text(Protocol::Responses, &json!({"instructions":"rules","input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"牛元"}]}]})).unwrap(), "rules\n牛元");
        assert_eq!(
            detector_text(Protocol::Embeddings, &json!({"input":["one","two"]})).unwrap(),
            "one\ntwo"
        );
        assert_eq!(
            detector_text(
                Protocol::Chat,
                &json!({"messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"https://example.com"}},{"type":"text","text":"caption"}]}]})
            )
            .unwrap(),
            "caption"
        );
        assert_eq!(
            detector_text(
                Protocol::Responses,
                &json!({"input":"hello","previous_response_id":"private-reference"})
            ),
            Err(InspectionError::UnsupportedContent)
        );
        assert_eq!(
            detector_text(Protocol::Embeddings, &json!({"input":[1,2,3]})),
            Err(InspectionError::UnsupportedContent)
        );
        assert_eq!(
            detector_text(
                Protocol::Chat,
                &json!({"messages":[{"role":"user","content":"x".repeat(65_537)}]})
            ),
            Err(InspectionError::ResourceLimit)
        );
    }

    #[test]
    fn inspect_cow_borrows_unchanged_chat_and_regex_cache_stays_bounded() {
        let policy = CompiledInputPolicy::compile(&[RuleConfig {
            pattern: None,
            preset: Some(Preset::EmailV1),
            action: Action::Redact,
        }])
        .unwrap();
        let unchanged = json!({"messages":[{"role":"user","content":"hello world"}]});
        assert!(matches!(
            policy.inspect_cow(Protocol::Chat, &unchanged).unwrap(),
            std::borrow::Cow::Borrowed(_)
        ));
        let redacted = json!({"messages":[{"role":"user","content":"contact test@example.com"}]});
        let out = policy.inspect_cow(Protocol::Chat, &redacted).unwrap();
        assert!(matches!(out, std::borrow::Cow::Owned(_)));
        assert_eq!(out["messages"][0]["content"], "contact [REDACTED]");

        for i in 0..520 {
            let pattern = format!(r"\btoken_{i}\b");
            assert!(TextRule::compile(&pattern, Action::Block).is_ok());
        }
    }
}
