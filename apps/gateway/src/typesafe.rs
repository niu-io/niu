//! System One uses bearer credentials but has a structured decision wire format.
use crate::error::ApiError;
use serde_json::{Value, json};

pub const BASE: &str = "https://api.typesafe.ai/v1";

pub fn matches(base: &str) -> bool {
    base.trim_end_matches('/') == BASE
}

pub fn chat_endpoint(base: &str) -> String {
    let path = if matches(base) {
        "systemone"
    } else {
        "chat/completions"
    };
    format!("{}/{path}", base.trim_end_matches('/'))
}

pub fn request(body: &Value, stream: bool) -> Result<Value, ApiError> {
    if stream
        || ["tools", "tool_choice", "functions", "response_format"]
            .iter()
            .any(|key| body.get(key).is_some_and(|v| !v.is_null()))
    {
        return Err(ApiError::invalid_request(
            "Jev accepts non-streaming decisions without Chat tools or response_format",
        ));
    }
    let invalid = || {
        ApiError::invalid_request(
            "Jev requires one user message containing a JSON object with state and non-empty questions",
        )
    };
    let [message] = body["messages"].as_array().ok_or_else(invalid)?.as_slice() else {
        return Err(invalid());
    };
    if message["role"] != "user" {
        return Err(invalid());
    }
    let input: Value = serde_json::from_str(message["content"].as_str().ok_or_else(invalid)?)
        .map_err(|_| invalid())?;
    if !matches!(
        input["state"],
        Value::String(_) | Value::Array(_) | Value::Object(_)
    ) || !input["questions"]
        .as_object()
        .is_some_and(|q| !q.is_empty())
    {
        return Err(invalid());
    }
    Ok(input)
}

pub fn completion(response: Value) -> Value {
    let usage = &response["usage"];
    let tokens = usage["input_tokens"].as_u64().zip(usage["output_tokens"].as_u64()).map(|(input, output)|json!({
        "prompt_tokens": input, "completion_tokens": output, "total_tokens": input.saturating_add(output)
    }));
    json!({
        "model": response["model"],
        "created": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
        "choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":response.get("answers").unwrap_or(&response).to_string()}}],
        "usage":tokens
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decision_contract() {
        let input = json!({"state":{"count":2},"questions":{"duplicate":{"type":"noul","instructions":"Charged twice?"}}});
        let body = json!({"messages":[{"role":"user","content":input.to_string()}]});
        assert_eq!(request(&body, false).unwrap(), input);
        assert!(request(&body, true).is_err());
        assert!(!matches("https://api.typesafe.ai/v1/proxy"));
        let result = completion(
            json!({"answers":{"duplicate":{"noul":0.95}},"usage":{"input_tokens":12,"output_tokens":3}}),
        );
        assert_eq!(result["usage"]["total_tokens"], 15);
        assert_eq!(
            result["choices"][0]["message"]["content"],
            r#"{"duplicate":{"noul":0.95}}"#
        );
    }

    #[test]
    fn shared_state_multi_question_bills_input_once_and_preserves_explicit_zero_or_missing_usage() {
        let multi = json!({
            "state": { "invoice_id": "inv-42", "lines": ["a", "b", "c"] },
            "questions": {
                "duplicate": { "type": "noul", "instructions": "Charged twice?" },
                "refund": { "type": "noul", "instructions": "Needs refund?" },
                "priority": { "type": "noul", "instructions": "Urgent?" }
            }
        });
        let body = json!({"messages":[{"role":"user","content":multi.to_string()}]});
        let upstream_payload = request(&body, false).unwrap();
        assert_eq!(upstream_payload["questions"].as_object().unwrap().len(), 3);
        assert_eq!(upstream_payload["state"]["invoice_id"], "inv-42");

        // Shared state is billed ONCE per request, NEVER multiplied by questions.len() (3).
        let billed_once = completion(json!({
            "model": "jev-1.15",
            "answers": {
                "duplicate": {"noul": 0.91},
                "refund": {"noul": 0.12},
                "priority": {"noul": 0.05}
            },
            "usage": { "input_tokens": 1000, "output_tokens": 0 }
        }));
        assert_eq!(billed_once["usage"]["prompt_tokens"], 1000);
        assert_eq!(billed_once["usage"]["completion_tokens"], 0);
        assert_eq!(billed_once["usage"]["total_tokens"], 1000);

        // Missing usage MUST remain null (never silently coerced to 0).
        let missing_usage = completion(json!({
            "model": "jev-1.15",
            "answers": { "duplicate": {"noul": 0.5} }
        }));
        assert!(missing_usage["usage"].is_null());
    }
}
