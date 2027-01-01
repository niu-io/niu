//! Complete textual output extraction. No streaming or activation guarantee is implied.
use super::input::{
    InspectionError, Protocol, TextRule, collect_json_string_leaves, inspect_paths_cow,
};
use serde_json::Value;

const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_OUTPUT_PATHS: usize = 65_536;

/// Non-text timing counters from OpenAI-compatible inference servers may
/// change on every chunk. Do not treat arbitrary nested text as metadata.
pub fn numeric_chat_timings(key: &str, value: &Value) -> bool {
    key == "timings"
        && value
            .as_object()
            .is_some_and(|fields| fields.values().all(Value::is_number))
}

/// Inspect every supported output field (text, visible reasoning, tool-call
/// arguments, annotations, citations) against original text before redacting
/// any, without withholding valid tool-calling, thinking, or media-annotated
/// responses.
pub fn inspect(
    protocol: Protocol,
    body: &Value,
    rules: &[TextRule],
) -> Result<Value, InspectionError> {
    crate::json_serialized_len_within(body, MAX_OUTPUT_BYTES)
        .map_err(|_| InspectionError::ResourceLimit)?;
    let object = body
        .as_object()
        .ok_or(InspectionError::UnsupportedContent)?;
    let allowed: &[&str] = match protocol {
        Protocol::GenerateContent => &[
            "candidates",
            "usageMetadata",
            "modelVersion",
            "responseId",
            "promptFeedback",
            "createTime",
        ],
        Protocol::Messages => &[
            "id",
            "type",
            "role",
            "model",
            "content",
            "stop_reason",
            "stop_sequence",
            "usage",
            "container",
            "context_management",
        ],
        Protocol::Chat => &[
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
        ],
        Protocol::Responses => &[
            "id",
            "object",
            "created",
            "created_at",
            "status",
            "model",
            "output",
            "output_text",
            "usage",
            "completed_at",
            "error",
            "incomplete_details",
            "instructions",
            "metadata",
            "parallel_tool_calls",
            "frequency_penalty",
            "presence_penalty",
            "temperature",
            "top_p",
            "tool_choice",
            "tools",
            "background",
            "max_output_tokens",
            "max_tool_calls",
            "previous_response_id",
            "prompt",
            "prompt_cache_key",
            "prompt_cache_options",
            "prompt_cache_retention",
            "reasoning",
            "safety_identifier",
            "service_tier",
            "store",
            "text",
            "top_logprobs",
            "truncation",
            "user",
            "billing",
        ],
        Protocol::Embeddings | Protocol::Decisions | Protocol::VideoText => {
            return Err(InspectionError::UnsupportedContent);
        }
    };
    if object.iter().any(|(key, value)| {
        !allowed.contains(&key.as_str())
            && !(protocol == Protocol::Chat && numeric_chat_timings(key, value))
    }) {
        return Err(InspectionError::UnsupportedContent);
    }
    let mut paths = Vec::new();
    match protocol {
        Protocol::GenerateContent => {
            if let Some(candidates) = body.get("candidates").and_then(Value::as_array) {
                for (c_idx, candidate) in candidates.iter().enumerate() {
                    if let Some(parts) = candidate
                        .pointer("/content/parts")
                        .and_then(Value::as_array)
                    {
                        for (p_idx, part) in parts.iter().enumerate() {
                            let base = format!("/candidates/{c_idx}/content/parts/{p_idx}");
                            if part.get("text").is_some_and(Value::is_string) {
                                paths.push(format!("{base}/text"));
                            }
                            if let Some(args) = part.pointer("/functionCall/args") {
                                collect_json_string_leaves(
                                    args,
                                    &format!("{base}/functionCall/args"),
                                    &mut paths,
                                    0,
                                )?;
                            }
                            if part
                                .pointer("/executableCode/code")
                                .is_some_and(Value::is_string)
                            {
                                paths.push(format!("{base}/executableCode/code"));
                            }
                            if part
                                .pointer("/codeExecutionResult/output")
                                .is_some_and(Value::is_string)
                            {
                                paths.push(format!("{base}/codeExecutionResult/output"));
                            }
                        }
                    }
                }
            } else if !body.get("promptFeedback").is_some_and(Value::is_object) {
                return Err(InspectionError::UnsupportedContent);
            }
        }
        Protocol::Messages => {
            if body.get("type").and_then(Value::as_str) != Some("message")
                || body.get("role").and_then(Value::as_str) != Some("assistant")
            {
                return Err(InspectionError::UnsupportedContent);
            }
            let blocks = body
                .get("content")
                .and_then(Value::as_array)
                .ok_or(InspectionError::UnsupportedContent)?;
            for (index, block) in blocks.iter().enumerate() {
                let bobj = block
                    .as_object()
                    .ok_or(InspectionError::UnsupportedContent)?;
                let base = format!("/content/{index}");
                match bobj.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if bobj.get("text").is_some_and(Value::is_string) {
                            paths.push(format!("{base}/text"));
                        }
                        if let Some(citations) = bobj.get("citations").and_then(Value::as_array) {
                            for (cit_idx, cit) in citations.iter().enumerate() {
                                if cit.get("cited_text").is_some_and(Value::is_string) {
                                    paths.push(format!("{base}/citations/{cit_idx}/cited_text"));
                                }
                            }
                        }
                    }
                    Some("thinking") => {
                        if bobj.get("thinking").is_some_and(Value::is_string) {
                            paths.push(format!("{base}/thinking"));
                        }
                    }
                    Some("redacted_thinking") => {
                        // Encrypted opaque block; preserve untouched.
                    }
                    Some("tool_use") | Some("server_tool_use") => {
                        if let Some(input) = bobj.get("input") {
                            collect_json_string_leaves(
                                input,
                                &format!("{base}/input"),
                                &mut paths,
                                0,
                            )?;
                        }
                    }
                    _ => {
                        if bobj.get("text").is_some_and(Value::is_string) {
                            paths.push(format!("{base}/text"));
                        }
                        if bobj.get("content").is_some_and(Value::is_string) {
                            paths.push(format!("{base}/content"));
                        }
                    }
                }
            }
            optional_label(body, "/stop_sequence", &mut paths)?;
        }
        Protocol::Chat => {
            // OpenRouter adds these textual labels to its normalized Chat envelope.
            // Inspect their values too; never admit arbitrary nested metadata here.
            optional_label(body, "/provider", &mut paths)?;
            if let Some(citations) = body.get("citations").and_then(Value::as_array) {
                for (cit_idx, cit) in citations.iter().enumerate() {
                    if cit.is_string() {
                        paths.push(format!("/citations/{cit_idx}"));
                    }
                }
            }
            let choices = body
                .get("choices")
                .and_then(Value::as_array)
                .filter(|items| !items.is_empty())
                .ok_or(InspectionError::UnsupportedContent)?;
            for (index, choice) in choices.iter().enumerate() {
                optional_label(
                    body,
                    &format!("/choices/{index}/native_finish_reason"),
                    &mut paths,
                )?;
                let message = choice
                    .get("message")
                    .and_then(Value::as_object)
                    .ok_or(InspectionError::UnsupportedContent)?;
                if message.get("role").and_then(Value::as_str) != Some("assistant") {
                    return Err(InspectionError::UnsupportedContent);
                }
                for field in ["content", "refusal", "reasoning", "reasoning_content"] {
                    match message.get(field) {
                        Some(Value::String(_)) => {
                            paths.push(format!("/choices/{index}/message/{field}"));
                        }
                        Some(Value::Array(parts)) if field == "content" => {
                            for (part_idx, part) in parts.iter().enumerate() {
                                if part.get("text").is_some_and(Value::is_string) {
                                    paths.push(format!(
                                        "/choices/{index}/message/content/{part_idx}/text"
                                    ));
                                }
                            }
                        }
                        None | Some(Value::Null) => {}
                        _ => return Err(InspectionError::UnsupportedContent),
                    }
                }
                if let Some(details) = message.get("reasoning_details").and_then(Value::as_array) {
                    for (det_idx, detail) in details.iter().enumerate() {
                        for key in ["text", "summary"] {
                            if detail.get(key).is_some_and(Value::is_string) {
                                paths.push(format!(
                                    "/choices/{index}/message/reasoning_details/{det_idx}/{key}"
                                ));
                            }
                        }
                    }
                }
                if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                    for (call_idx, call) in calls.iter().enumerate() {
                        if call
                            .pointer("/function/arguments")
                            .is_some_and(Value::is_string)
                        {
                            paths.push(format!(
                                "/choices/{index}/message/tool_calls/{call_idx}/function/arguments"
                            ));
                        }
                    }
                }
                if choice
                    .pointer("/message/function_call/arguments")
                    .is_some_and(Value::is_string)
                {
                    paths.push(format!("/choices/{index}/message/function_call/arguments"));
                }
                if let Some(annotations) = message.get("annotations").and_then(Value::as_array) {
                    for (ann_idx, ann) in annotations.iter().enumerate() {
                        if ann.get("text").is_some_and(Value::is_string) {
                            paths.push(format!(
                                "/choices/{index}/message/annotations/{ann_idx}/text"
                            ));
                        }
                        if ann
                            .pointer("/url_citation/content")
                            .is_some_and(Value::is_string)
                        {
                            paths.push(format!(
                                "/choices/{index}/message/annotations/{ann_idx}/url_citation/content"
                            ));
                        }
                    }
                }
                if let Some(citations) = message.get("citations").and_then(Value::as_array) {
                    for (cit_idx, cit) in citations.iter().enumerate() {
                        if cit.is_string() {
                            paths.push(format!("/choices/{index}/message/citations/{cit_idx}"));
                        }
                    }
                }
            }
        }
        Protocol::Responses => {
            inspect_response_metadata(body, &mut paths)?;
            if body.get("output_text").is_some_and(|v| !v.is_null()) {
                require_text(body, "/output_text", &mut paths)?;
            }
            let output = body
                .get("output")
                .and_then(Value::as_array)
                .ok_or(InspectionError::UnsupportedContent)?;
            for (index, item) in output.iter().enumerate() {
                let item_type = item.get("type").and_then(Value::as_str);
                match item_type {
                    Some("reasoning") => {
                        if let Some(summary) = item.get("summary").and_then(Value::as_array) {
                            for (part, value) in summary.iter().enumerate() {
                                if value.get("text").is_some_and(Value::is_string) {
                                    paths.push(format!("/output/{index}/summary/{part}/text"));
                                }
                            }
                        }
                        if let Some(content) = item.get("content").and_then(Value::as_array) {
                            for (part, value) in content.iter().enumerate() {
                                if value.get("text").is_some_and(Value::is_string) {
                                    paths.push(format!("/output/{index}/content/{part}/text"));
                                }
                            }
                        }
                        // encrypted_content is opaque provider state; preserve untouched.
                    }
                    Some("function_call") => {
                        if item.get("arguments").is_some_and(Value::is_string) {
                            paths.push(format!("/output/{index}/arguments"));
                        }
                    }
                    Some("message") => {
                        if let Some(content) = item.get("content").and_then(Value::as_array) {
                            for (part, part_val) in content.iter().enumerate() {
                                match part_val.get("type").and_then(Value::as_str) {
                                    Some("output_text") => {
                                        if part_val.get("text").is_some_and(Value::is_string) {
                                            paths.push(format!(
                                                "/output/{index}/content/{part}/text"
                                            ));
                                        }
                                        if let Some(annotations) =
                                            part_val.get("annotations").and_then(Value::as_array)
                                        {
                                            for (ann_idx, ann) in annotations.iter().enumerate() {
                                                if ann.get("text").is_some_and(Value::is_string) {
                                                    paths.push(format!(
                                                        "/output/{index}/content/{part}/annotations/{ann_idx}/text"
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    Some("refusal") => {
                                        if part_val.get("refusal").is_some_and(Value::is_string) {
                                            paths.push(format!(
                                                "/output/{index}/content/{part}/refusal"
                                            ));
                                        }
                                    }
                                    _ => {
                                        if part_val.get("text").is_some_and(Value::is_string) {
                                            paths.push(format!(
                                                "/output/{index}/content/{part}/text"
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        if item.get("text").is_some_and(Value::is_string) {
                            paths.push(format!("/output/{index}/text"));
                        }
                        if item.get("content").is_some_and(Value::is_string) {
                            paths.push(format!("/output/{index}/content"));
                        }
                    }
                }
            }
        }
        Protocol::Embeddings | Protocol::Decisions | Protocol::VideoText => {
            return Err(InspectionError::UnsupportedContent);
        }
    }
    if paths.len() > MAX_OUTPUT_PATHS {
        return Err(InspectionError::ResourceLimit);
    }
    let transformed = inspect_paths_cow(body, &paths, rules)?.into_owned();
    if matches!(protocol, Protocol::Responses) {
        inspect_response_metadata(&transformed, &mut Vec::new())?;
    }
    crate::json_serialized_len_within(&transformed, MAX_OUTPUT_BYTES)
        .map_err(|_| InspectionError::ResourceLimit)?;
    Ok(transformed)
}

/// Bound supplemental textual labels and include them in inspection.
fn optional_label(
    body: &Value,
    path: &str,
    paths: &mut Vec<String>,
) -> Result<(), InspectionError> {
    match body.pointer(path) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(value)) if value.len() <= 512 => {
            paths.push(path.to_owned());
            Ok(())
        }
        _ => Err(InspectionError::UnsupportedContent),
    }
}

/// Accept standard response configuration while still inspecting textual
/// instructions/user/metadata fields.
fn inspect_response_metadata(body: &Value, paths: &mut Vec<String>) -> Result<(), InspectionError> {
    for field in ["instructions", "user"] {
        if body.get(field).is_some_and(|value| !value.is_null()) {
            require_text(body, &format!("/{field}"), paths)?;
        }
    }
    if let Some(metadata) = body.get("metadata").filter(|value| !value.is_null()) {
        let metadata = metadata
            .as_object()
            .filter(|values| values.len() <= 64)
            .ok_or(InspectionError::UnsupportedContent)?;
        for (key, value) in metadata {
            if key.len() > 128 || !value.as_str().is_some_and(|text| text.len() <= 512) {
                return Err(InspectionError::UnsupportedContent);
            }
            // Metadata keys are protocol labels; values are observable text.
            let escaped = key.replace('~', "~0").replace('/', "~1");
            require_text(body, &format!("/metadata/{escaped}"), paths)?;
        }
    }
    if body.get("error").is_some_and(|value| !value.is_null()) {
        return Err(InspectionError::UnsupportedContent);
    }
    Ok(())
}

fn require_text(body: &Value, path: &str, paths: &mut Vec<String>) -> Result<(), InspectionError> {
    if !body.pointer(path).is_some_and(Value::is_string) {
        return Err(InspectionError::UnsupportedContent);
    }
    paths.push(path.to_owned());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Action;
    use serde_json::json;

    #[test]
    fn openrouter_chat_labels_preserve_envelope_and_cannot_hide_text() {
        let body = json!({"id":"completion-fixture","object":"chat.completion","created":1,"model":"fixture",
            "provider":"fixture-secret","choices":[{"index":0,"native_finish_reason":"fixture-secret","finish_reason":"stop","logprobs":null,
            "message":{"role":"assistant","content":"fixture-secret","reasoning":null,"refusal":null}}],"usage":{"prompt_tokens":1,"completion_tokens":1}});
        let redacted = inspect(
            Protocol::Chat,
            &body,
            &[TextRule::compile("fixture-secret", Action::Redact).unwrap()],
        )
        .unwrap();
        assert_eq!(redacted["provider"], "[REDACTED]");
        assert_eq!(redacted["choices"][0]["native_finish_reason"], "[REDACTED]");
        assert_eq!(redacted["choices"][0]["message"]["content"], "[REDACTED]");
        assert_eq!(redacted["usage"], body["usage"]);
        assert_eq!(
            inspect(
                Protocol::Chat,
                &body,
                &[TextRule::compile("fixture-secret", Action::Block).unwrap()]
            ),
            Err(InspectionError::Blocked)
        );
        for path in ["/provider", "/choices/0/native_finish_reason"] {
            for value in [
                json!({"text":"opaque"}),
                json!(["opaque"]),
                json!("x".repeat(513)),
            ] {
                let mut invalid = body.clone();
                *invalid.pointer_mut(path).unwrap() = value;
                assert_eq!(
                    inspect(Protocol::Chat, &invalid, &[]),
                    Err(InspectionError::UnsupportedContent)
                );
            }
        }
        let mut unknown = body.clone();
        unknown["unrecognized"] = json!("opaque");
        assert_eq!(
            inspect(Protocol::Chat, &unknown, &[]),
            Err(InspectionError::UnsupportedContent)
        );
    }

    #[test]
    fn standard_responses_metadata_tools_and_reasoning_are_inspected() {
        let body: Value = serde_json::from_str(r#"{"id":"response-fixture","object":"response","created_at":1,"completed_at":2,"status":"completed","model":"fixture",
        "error":null,"incomplete_details":null,"instructions":"fixture-secret","metadata":{"note/~":"fixture-secret"},
        "frequency_penalty":null,"presence_penalty":null,"temperature":1,"top_p":1,"max_output_tokens":100,"max_tool_calls":null,
        "parallel_tool_calls":false,"tools":[{"type":"function","name":"lookup"}],"tool_choice":"auto","background":false,"store":false,
        "previous_response_id":null,"prompt":null,"prompt_cache_key":null,"safety_identifier":null,"service_tier":"default",
        "reasoning":{"effort":"low","summary":"auto"},"text":{"format":{"type":"json_schema","schema":{}},"verbosity":"medium"},"top_logprobs":0,"truncation":"disabled","user":null,
        "usage":{"input_tokens":2,"output_tokens":1},"output":[
            {"type":"reasoning","id":"reasoning-fixture","status":"completed","encrypted_content":"opaque-blob","summary":[{"type":"summary_text","text":"fixture-secret"}]},
            {"type":"function_call","id":"fc_1","call_id":"call_1","name":"lookup","arguments":"{\"q\":\"fixture-secret\"}"},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"ordinary","annotations":[{"type":"url_citation","text":"fixture-secret"}]}]}
        ]}"#).unwrap();
        let redacted = inspect(
            Protocol::Responses,
            &body,
            &[TextRule::compile("fixture-secret", Action::Redact).unwrap()],
        )
        .unwrap();
        assert_eq!(redacted["metadata"]["note/~"], "[REDACTED]");
        assert_eq!(redacted["instructions"], "[REDACTED]");
        assert_eq!(redacted["output"][0]["summary"][0]["text"], "[REDACTED]");
        assert_eq!(redacted["output"][0]["encrypted_content"], "opaque-blob");
        assert_eq!(redacted["output"][1]["arguments"], "{\"q\":\"[REDACTED]\"}");
        assert_eq!(
            redacted["output"][2]["content"][0]["annotations"][0]["text"],
            "[REDACTED]"
        );
        assert_eq!(redacted["usage"], body["usage"]);
        assert_eq!(
            inspect(
                Protocol::Responses,
                &body,
                &[TextRule::compile("fixture-secret", Action::Block).unwrap()]
            ),
            Err(InspectionError::Blocked)
        );
        let mut growing = body.clone();
        growing["metadata"] = json!({"note":"x".repeat(100)});
        assert_eq!(
            inspect(
                Protocol::Responses,
                &growing,
                &[TextRule::compile("x", Action::Redact).unwrap()]
            ),
            Err(InspectionError::UnsupportedContent)
        );
    }

    #[test]
    fn all_candidates_refusals_and_visible_reasoning_are_inspected() {
        let rules = [TextRule::compile("秘密", Action::Redact).unwrap()];
        let body = json!({"id":"fixture","usage":{"prompt_tokens":7,"completion_tokens":9},"choices":[
            {"index":0,"message":{"role":"assistant","content":"秘密","reasoning_content":"秘密"}},
            {"index":1,"message":{"role":"assistant","content":null,"refusal":"秘密"}}
        ]});
        let result = inspect(Protocol::Chat, &body, &rules).unwrap();
        assert_eq!(result["usage"], body["usage"]);
        assert_eq!(result["choices"][0]["message"]["content"], "[REDACTED]");
        assert_eq!(
            result["choices"][0]["message"]["reasoning_content"],
            "[REDACTED]"
        );
        assert_eq!(result["choices"][1]["message"]["refusal"], "[REDACTED]");
        assert_eq!(body["choices"][0]["message"]["content"], "秘密");
    }

    #[test]
    fn responses_duplicate_text_and_nested_parts_are_transformed_together() {
        let body = json!({"output_text":"fixture-secret","output":[{"type":"message","role":"assistant","content":[
            {"type":"output_text","text":"fixture-secret","annotations":[]},
            {"type":"refusal","refusal":"fixture-secret"}
        ]}]});
        let redact = TextRule::compile("fixture-secret", Action::Redact).unwrap();
        let result = inspect(Protocol::Responses, &body, &[redact]).unwrap();
        assert!(!result.to_string().contains("fixture-secret"));
        let rules = [
            TextRule::compile("fixture-secret", Action::Redact).unwrap(),
            TextRule::compile("fixture-secret", Action::Block).unwrap(),
        ];
        assert_eq!(
            inspect(Protocol::Responses, &body, &rules),
            Err(InspectionError::Blocked)
        );
    }

    #[test]
    fn tool_only_and_thinking_outputs_succeed_across_all_protocols() {
        let redact = TextRule::compile("sk-secret-999", Action::Redact).unwrap();
        let block = TextRule::compile("FORBIDDEN", Action::Block).unwrap();

        // Chat tool-only turn with reasoning_details + annotations
        let chat_tool = json!({
            "id": "chat_1",
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning_details": [{"type": "reasoning.text", "text": "plan sk-secret-999"}],
                    "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "write", "arguments": "{\"val\":\"sk-secret-999\"}"}}]
                }
            }]
        });
        let chat_out = inspect(Protocol::Chat, &chat_tool, std::slice::from_ref(&redact)).unwrap();
        assert_eq!(
            chat_out["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            "{\"val\":\"[REDACTED]\"}"
        );
        assert_eq!(
            chat_out["choices"][0]["message"]["reasoning_details"][0]["text"],
            "plan [REDACTED]"
        );

        // Messages tool-only turn with thinking + redacted_thinking + tool_use
        let msg_tool = json!({
            "id": "msg_1",
            "type": "message",
            "role": "assistant",
            "model": "claude",
            "stop_reason": "tool_use",
            "content": [
                {"type": "thinking", "thinking": "thought sk-secret-999", "signature": "sig"},
                {"type": "redacted_thinking", "data": "opaque"},
                {"type": "tool_use", "id": "tu_1", "name": "bash", "input": {"cmd": "echo sk-secret-999"}}
            ]
        });
        let msg_out =
            inspect(Protocol::Messages, &msg_tool, std::slice::from_ref(&redact)).unwrap();
        assert_eq!(msg_out["content"][0]["thinking"], "thought [REDACTED]");
        assert_eq!(msg_out["content"][1]["data"], "opaque");
        assert_eq!(msg_out["content"][2]["input"]["cmd"], "echo [REDACTED]");

        // Responses tool-only turn (no message item!)
        let resp_tool = json!({
            "id": "resp_1",
            "object": "response",
            "status": "completed",
            "output": [{"type": "function_call", "call_id": "c1", "name": "bash", "arguments": "{\"cmd\":\"FORBIDDEN\"}"}]
        });
        assert_eq!(
            inspect(
                Protocol::Responses,
                &resp_tool,
                std::slice::from_ref(&block)
            ),
            Err(InspectionError::Blocked)
        );

        // GenerateContent tool-only turn with thoughtSignature + functionCall
        let gc_tool = json!({
            "candidates": [{
                "index": 0,
                "finishReason": "STOP",
                "content": {
                    "role": "model",
                    "parts": [
                        {"text": "think sk-secret-999", "thought": true, "thoughtSignature": "sig-1"},
                        {"functionCall": {"name": "lookup", "args": {"q": "sk-secret-999"}}, "thoughtSignature": "sig-2"}
                    ]
                }
            }],
            "modelVersion": "gemini-2.5-pro"
        });
        let gc_out = inspect(
            Protocol::GenerateContent,
            &gc_tool,
            std::slice::from_ref(&redact),
        )
        .unwrap();
        assert_eq!(
            gc_out["candidates"][0]["content"]["parts"][0]["text"],
            "think [REDACTED]"
        );
        assert_eq!(
            gc_out["candidates"][0]["content"]["parts"][1]["functionCall"]["args"]["q"],
            "[REDACTED]"
        );

        // Truly malformed responses remain rejected
        assert_eq!(
            inspect(Protocol::Chat, &json!({"choices":[]}), &[]),
            Err(InspectionError::UnsupportedContent)
        );
        assert_eq!(
            inspect(Protocol::Embeddings, &json!({"data":[]}), &[]),
            Err(InspectionError::UnsupportedContent)
        );
    }

    #[test]
    fn complete_response_size_and_redaction_growth_are_bounded() {
        let body = json!({"choices":[{"message":{"role":"assistant","content":"x".repeat(MAX_OUTPUT_BYTES + 1)}}]});
        assert_eq!(
            inspect(Protocol::Chat, &body, &[]),
            Err(InspectionError::ResourceLimit)
        );
        let body =
            json!({"choices":[{"message":{"role":"assistant","content":"x".repeat(2_000_000)}}]});
        let rule = TextRule::compile("x", Action::Redact).unwrap();
        assert_eq!(
            inspect(Protocol::Chat, &body, &[rule]),
            Err(InspectionError::ResourceLimit)
        );
    }
}
