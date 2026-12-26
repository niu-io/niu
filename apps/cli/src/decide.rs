//! Concise `-q` parser and body builder for `niu decide` (`POST /v1/decisions`).
//!
//! Syntax: `type:name:instructions[:opt1,opt2,...]` or a JSON question object.
//! Types: `predicate` (alias `noul`), `choice`, `score`, `span`, `box`.

use serde_json::{Value, json};

pub fn parse_question(spec: &str) -> Result<Value, String> {
    let trimmed = spec.trim();
    if trimmed.starts_with('{') {
        return serde_json::from_str(trimmed).map_err(|e| format!("invalid JSON question: {e}"));
    }
    let (raw_kind, rest) = trimmed.split_once(':').unwrap_or((trimmed, ""));
    let kind = match raw_kind.trim().to_ascii_lowercase().as_str() {
        "noul" | "predicate" => "predicate",
        "choice" => "choice",
        "score" => "score",
        "span" => "span",
        "box" => "box",
        other => {
            return Err(format!(
                "unknown question type '{other}' (expected predicate, choice, score, span, or box)"
            ));
        }
    };
    let (name, rest) = rest.split_once(':').unwrap_or((rest, ""));
    let name = name.trim();
    if name.is_empty() {
        return Err("question requires a name: type:name:instructions[:options]".into());
    }
    // Options trail the last colon for choice/score so instructions may contain colons.
    let (instructions, options_raw) = match kind {
        "choice" | "score" => rest.rsplit_once(':').unwrap_or((rest, "")),
        _ => (rest, ""),
    };
    let instructions = instructions.trim();
    let options: Vec<&str> = options_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let mut q = json!({ "type": kind, "name": name });
    if !instructions.is_empty() {
        q["instructions"] = json!(instructions);
    }
    match kind {
        "choice" => {
            if options.is_empty() {
                return Err(format!(
                    "choice question '{name}' requires options: choice:{name}:instructions:a,b,c"
                ));
            }
            q["choices"] = json!(
                options
                    .iter()
                    .map(|o| json!({ "value": o }))
                    .collect::<Vec<_>>()
            );
        }
        "score" => {
            if options.len() < 2 {
                return Err(format!(
                    "score question '{name}' requires at least 2 levels: score:{name}:instructions:low,mid,high"
                ));
            }
            q["levels"] = json!(
                options
                    .iter()
                    .map(|o| json!({ "label": o }))
                    .collect::<Vec<_>>()
            );
        }
        _ => {}
    }
    Ok(q)
}

pub fn build_body(model: &str, input_raw: &str, specs: &[String]) -> Result<Value, String> {
    if model.trim().is_empty() {
        return Err("model is required".into());
    }
    if specs.is_empty() {
        return Err("at least one -q question is required".into());
    }
    let input = match serde_json::from_str::<Value>(input_raw) {
        Ok(v @ (Value::Object(_) | Value::Array(_))) => v,
        _ => json!(input_raw),
    };
    let mut questions = Vec::with_capacity(specs.len());
    for spec in specs {
        questions.push(parse_question(spec)?);
    }
    Ok(json!({
        "model": model,
        "input": input,
        "questions": questions,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_concise_question_specs_and_validates_options() {
        let body = build_body(
            "demo/judge",
            r#"{"refund_usd": 600}"#,
            &[
                "noul:risk:Is this risky?".into(),
                "choice:action:Rule: over 500 requires review:allow,ask,deny".into(),
                "score:severity:Severity level:low,mid,high".into(),
                "span:secrets:Find keys".into(),
            ],
        )
        .unwrap();
        assert_eq!(body["questions"][0]["type"], "predicate");
        assert_eq!(
            body["questions"][1]["instructions"],
            "Rule: over 500 requires review"
        );
        assert_eq!(body["questions"][1]["choices"][2]["value"], "deny");
        assert_eq!(body["questions"][2]["levels"][1]["label"], "mid");
        assert_eq!(body["questions"][3]["type"], "span");
        assert!(build_body("demo/judge", "hi", &["choice:c:x".into()]).is_err());
        assert!(build_body("demo/judge", "hi", &["score:s:x:onlyone".into()]).is_err());
    }
}
