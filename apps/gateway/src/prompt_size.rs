//! Input estimates for priced generation. HTTP size limits operate on the
//! original body. Neither an admission estimate nor a hold is billable usage.

use crate::guardrails::input::Protocol;
use serde_json::{Map, Value};

#[derive(Default)]
pub(crate) struct PromptSize {
    text_bytes: usize,
    attachments: usize,
}

impl PromptSize {
    pub(crate) fn measure(object: &Map<String, Value>, protocol: Protocol) -> Self {
        let fields: &[&str] = match protocol {
            Protocol::Chat => &[
                "messages",
                "tools",
                "tool_choice",
                "response_format",
                "parallel_tool_calls",
            ],
            Protocol::Responses => &["input", "instructions", "tools", "tool_choice", "text"],
            Protocol::Messages => &[
                "system",
                "messages",
                "tools",
                "tool_choice",
                "output_config",
            ],
            Protocol::GenerateContent => &[
                "systemInstruction",
                "system_instruction",
                "contents",
                "tools",
                "toolConfig",
                "tool_config",
            ],
            Protocol::Embeddings => &["input"],
            Protocol::Decisions => &["state", "questions"],
            Protocol::VideoText => &[],
        };
        let mut size = Self::default();
        for field in fields {
            if let Some(value) = object.get(*field) {
                // A tool schema can describe an image or file. Keep its
                // properties in the text estimate even if it looks like media.
                let content = matches!(*field, "messages" | "input" | "contents");
                if let Value::String(text) = value {
                    size.add(text.len());
                } else {
                    size.walk(value, protocol, content);
                }
            }
        }
        if protocol == Protocol::GenerateContent {
            for key in ["generationConfig", "generation_config"] {
                if let Some(config) = object.get(key) {
                    for schema in [
                        "responseSchema",
                        "responseJsonSchema",
                        "response_schema",
                        "response_json_schema",
                    ] {
                        if let Some(value) = config.get(schema) {
                            size.walk(value, protocol, false);
                        }
                    }
                }
            }
        }
        size
    }

    fn add(&mut self, bytes: usize) {
        self.text_bytes = self.text_bytes.saturating_add(bytes);
    }

    fn walk(&mut self, value: &Value, protocol: Protocol, content: bool) {
        match value {
            Value::Null => self.add(4),
            Value::Bool(_) => self.add(5),
            Value::Number(number) => self.add(number.to_string().len()),
            Value::String(text) => self.add(text.len().saturating_add(2)),
            Value::Array(items) => {
                self.add(2 + items.len().saturating_sub(1));
                for item in items {
                    self.walk(item, protocol, content);
                }
            }
            Value::Object(fields) => {
                self.add(2 + fields.len().saturating_sub(1));
                let kind = fields.get("type").and_then(Value::as_str);
                for (key, child) in fields {
                    // Include schema names, structural punctuation and textual
                    // document sources without building another JSON buffer.
                    self.add(key.len().saturating_add(3));
                    if content && attachment(protocol, kind, key, child) {
                        self.attachments = self.attachments.saturating_add(1);
                    } else {
                        let nested = content
                            && (matches!(key.as_str(), "content" | "parts" | "source")
                                || (protocol == Protocol::Responses
                                    && kind == Some("function_call_output")
                                    && key == "output")
                                || (protocol == Protocol::GenerateContent
                                    && matches!(
                                        key.as_str(),
                                        "functionResponse" | "function_response"
                                    )));
                        self.walk(child, protocol, nested);
                    }
                }
            }
        }
    }

    // Three UTF-8 bytes per text token is the existing funding heuristic.
    // Keep attachment tokens separate so a byte conversion cannot divide
    // their allowance or multiply it by the size of base64 data.
    fn tokens(&self, per_attachment: usize) -> usize {
        self.text_bytes
            .div_ceil(3)
            .saturating_add(self.attachments.saturating_mul(per_attachment))
            .max(1)
    }

    pub(crate) fn input_tokens(&self) -> usize {
        self.tokens(1_024)
    }

    pub(crate) fn hold_tokens(&self) -> i64 {
        i64::try_from(self.tokens(2_000))
            .unwrap_or(i64::MAX)
            .saturating_add(16)
    }
}

fn attachment(protocol: Protocol, kind: Option<&str>, key: &str, child: &Value) -> bool {
    match (protocol, kind, key) {
        (Protocol::Chat, Some("image_url"), "image_url")
        | (Protocol::Responses, Some("input_image" | "image_url"), "image_url" | "file_id")
        | (Protocol::Responses, Some("input_file"), "file_data" | "file_url" | "file_id")
        | (Protocol::Chat | Protocol::Responses, Some("input_audio"), "input_audio") => {
            !child.is_null()
        }
        (Protocol::Messages, Some("image" | "document"), "source") => {
            matches!(
                child.get("type").and_then(Value::as_str),
                Some("base64" | "url" | "file")
            )
        }
        (Protocol::GenerateContent, _, "inlineData" | "inline_data" | "fileData" | "file_data") => {
            child.is_object()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn structured_prompts_keep_schema_text_and_exclude_binary_data() {
        let text = "海".repeat(6_000);
        for (protocol, field, media) in [
            (
                Protocol::Chat,
                "messages",
                json!({"type":"image_url","image_url":{"url":text}}),
            ),
            (
                Protocol::Responses,
                "input",
                json!({"type":"input_image","image_url":text}),
            ),
            (
                Protocol::Messages,
                "messages",
                json!({"type":"document","source":{"type":"base64","data":text}}),
            ),
            (
                Protocol::GenerateContent,
                "contents",
                json!({"inlineData":{"mimeType":"image/png","data":text}}),
            ),
        ] {
            let parts = if protocol == Protocol::GenerateContent {
                "parts"
            } else {
                "content"
            };
            let mut body = json!({field:[{parts:[media]}]});
            let measure = |body: &Value| PromptSize::measure(body.as_object().unwrap(), protocol);
            let size = measure(&body);
            assert!((1_024..1_100).contains(&size.input_tokens()));
            assert!((2_000..2_100).contains(&size.hold_tokens()));
            body["tools"] = json!([{"type":"image","description":text}]);
            assert!(measure(&body).input_tokens() >= 7_024);
        }
    }

    #[test]
    fn text_document_sources_count_as_input() {
        let body = json!({"messages":[{"role":"user","content":[
            {"type":"document","source":{"type":"text","data":"a".repeat(96_000)}}
        ]}]});
        let size = PromptSize::measure(body.as_object().unwrap(), Protocol::Messages);
        assert_eq!(size.attachments, 0);
        assert!(size.input_tokens() > 32_000);
    }

    #[test]
    fn tool_result_attachments_exclude_binary_across_protocols() {
        let blob = "B".repeat(150_000);

        let responses = json!({
            "input": [{
                "type": "function_call_output",
                "call_id": "call_1",
                "output": [
                    {"type": "input_text", "text": "screenshot"},
                    {"type": "input_image", "image_url": format!("data:image/png;base64,{blob}")},
                    {"type": "input_file", "filename": "deck.pdf", "file_data": format!("data:application/pdf;base64,{blob}")}
                ]
            }]
        });
        let r_size = PromptSize::measure(responses.as_object().unwrap(), Protocol::Responses);
        assert_eq!(r_size.attachments, 2);
        assert!((2_048..2_200).contains(&r_size.input_tokens()));

        // Plain string function_call_output still counts as text input.
        let responses_text = json!({
            "input": [{
                "type": "function_call_output",
                "call_id": "call_2",
                "output": "x".repeat(9_000)
            }]
        });
        let rt_size = PromptSize::measure(responses_text.as_object().unwrap(), Protocol::Responses);
        assert_eq!(rt_size.attachments, 0);
        assert!(rt_size.input_tokens() >= 3_000);

        let messages = json!({
            "messages": [{
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": "tu_1",
                    "content": [{
                        "type": "image",
                        "source": {"type": "base64", "media_type": "image/png", "data": blob}
                    }]
                }]
            }]
        });
        let m_size = PromptSize::measure(messages.as_object().unwrap(), Protocol::Messages);
        assert_eq!(m_size.attachments, 1);
        assert!((1_024..1_200).contains(&m_size.input_tokens()));

        let gemini = json!({
            "contents": [{
                "role": "user",
                "parts": [{
                    "functionResponse": {
                        "name": "capture",
                        "response": {"status": "ok", "inlineData": {"note": "x".repeat(6_000)}},
                        "parts": [{
                            "inlineData": {"mimeType": "image/png", "data": blob}
                        }]
                    }
                }]
            }]
        });
        let g_size = PromptSize::measure(gemini.as_object().unwrap(), Protocol::GenerateContent);
        assert_eq!(g_size.attachments, 1);
        // Tool response JSON (6,000 bytes -> ~2,000 tokens) is counted as text,
        // while the nested parts.inlineData binary blob is excluded as 1 attachment.
        assert!((3_000..3_250).contains(&g_size.input_tokens()));
    }
}
