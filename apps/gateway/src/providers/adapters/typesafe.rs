use super::{ProviderAdapter, types::*};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Official TypeSafe (Jev / System One) pricing reader & System One structured-judgment
/// verification rules.
///
/// Parses the machine-readable official Markdown pricing page (`https://typesafe.ai/pricing`
/// requested with `Accept: text/markdown`):
/// - Extracts explicit `jev-*` model IDs (e.g. `jev-1.14`, `jev-1.14.0`, `jev-1.13.0`)
/// - Preserves exact per-1M-token USD input rate for shared text+image `state`
///   (billed ONCE per call, never multiplied by the number of named questions)
/// - Emits `output_tokens = "0"` ONLY when the official document explicitly declares
///   output tokens as free or `$0`
/// - Fails closed (`unavailable`) when the schema changes or verified rates are absent
///   (never fabricating default rates or applying dynamic-router prices to direct Jev).
pub struct TypeSafe;
pub static ADAPTER: TypeSafe = TypeSafe;

pub const TYPESAFE_PRICING_SOURCE: &str = "https://typesafe.ai/pricing";

impl ProviderAdapter for TypeSafe {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "typesafe",
            name: "TypeSafe",
            protocol: "openai",
            api_base: "https://api.typesafe.ai/v1",
            website: "https://typesafe.ai",
            price_support: PriceSupport::OfficialMarkdown,
            price_source: TYPESAFE_PRICING_SOURCE,
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "official_endpoint",
                "official_markdown_prices",
                "systemone_structured_judgment",
                "shared_state_input_once",
                "fail_closed_schema",
            ],
            price_currency: Some("USD"),
        }
    }

    fn pricing(&self, document: &Value) -> Pricing {
        self.parse(document).unwrap_or_else(|| {
            Pricing::unavailable_with_recovery(
                TYPESAFE_PRICING_SOURCE,
                "official_price_schema_changed",
                recovery::REVIEW_SOURCE_CONTRACT,
            )
        })
    }
}

/// Verdict of a System One (`/v1/systemone`) structured-judgment probe.
/// Never accepts a chat stream or missing named answers as valid System One verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SystemOneProbeVerdict {
    Verified {
        response_model: String,
        prompt_tokens: i64,
        completion_tokens: i64,
    },
    /// HTTP 451 legal/region block — distinct from 401/403 authentication errors.
    RegionBlocked451,
    /// HTTP 2xx returned with valid usage, but response lacks named answers, model ID,
    /// or structured System One contract (e.g. returned a generic chat completion).
    CapabilityUnconfirmed {
        prompt_tokens: i64,
        completion_tokens: i64,
        reason: &'static str,
    },
    /// HTTP 2xx with unparseable body or missing usage — execution uncertain, do not retry.
    Uncertain { reason: &'static str },
}

/// Strictly verify a `/v1/systemone` qualification-probe response against submitted
/// typed questions `(question_name, expected_type)` per the official TypeSafe OpenAPI spec.
/// Used ONLY by onboarding/readiness probes — live dispatched traffic follows Gateway Pass-Through.
pub(crate) fn verify_systemone_response(
    http_status: u16,
    body: &Value,
    expected_questions: &[(&str, &str)],
) -> SystemOneProbeVerdict {
    if http_status == 451 {
        return SystemOneProbeVerdict::RegionBlocked451;
    }
    let Some(obj) = body.as_object() else {
        return SystemOneProbeVerdict::Uncertain {
            reason: "systemone_response_not_json_object",
        };
    };
    let usage = obj.get("usage").and_then(Value::as_object);
    let prompt_tokens = usage.and_then(|u| {
        u.get("input_tokens")
            .or_else(|| u.get("prompt_tokens"))
            .and_then(Value::as_i64)
    });
    let completion_tokens = usage.and_then(|u| {
        u.get("output_tokens")
            .or_else(|| u.get("completion_tokens"))
            .and_then(Value::as_i64)
    });
    let (Some(prompt_tokens), Some(completion_tokens)) = (
        prompt_tokens.filter(|&v| v >= 0),
        completion_tokens.filter(|&v| v >= 0),
    ) else {
        return SystemOneProbeVerdict::Uncertain {
            reason: "systemone_missing_usage_tokens",
        };
    };

    // Reject OpenAI chat completion shape masquerading as System One.
    if obj.contains_key("choices") && !obj.contains_key("answers") {
        return SystemOneProbeVerdict::CapabilityUnconfirmed {
            prompt_tokens,
            completion_tokens,
            reason: "chat_completion_not_systemone",
        };
    }

    let Some(response_model) = obj
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return SystemOneProbeVerdict::CapabilityUnconfirmed {
            prompt_tokens,
            completion_tokens,
            reason: "systemone_missing_model_field",
        };
    };

    let Some(answers) = obj.get("answers").and_then(Value::as_object) else {
        return SystemOneProbeVerdict::CapabilityUnconfirmed {
            prompt_tokens,
            completion_tokens,
            reason: "systemone_missing_answers_object",
        };
    };
    if expected_questions.is_empty()
        || !expected_questions
            .iter()
            .all(|(name, expected_type)| verify_typed_answer(answers.get(*name), expected_type))
    {
        return SystemOneProbeVerdict::CapabilityUnconfirmed {
            prompt_tokens,
            completion_tokens,
            reason: "systemone_missing_or_invalid_typed_answers",
        };
    }

    SystemOneProbeVerdict::Verified {
        response_model: response_model.to_owned(),
        prompt_tokens,
        completion_tokens,
    }
}

fn is_unit_interval_number(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
}

fn verify_typed_answer(value: Option<&Value>, expected_type: &str) -> bool {
    let Some(answer) = value.and_then(Value::as_object) else {
        return false;
    };
    if answer.get("type").and_then(Value::as_str) != Some(expected_type) {
        return false;
    }
    match expected_type {
        "noul" => is_unit_interval_number(answer.get("noul")),
        "choice" => {
            answer
                .get("choice")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
                && is_unit_interval_number(answer.get("confidence"))
                && answer
                    .get("probabilities")
                    .and_then(Value::as_object)
                    .is_some()
        }
        "score" => {
            answer
                .get("score")
                .and_then(Value::as_f64)
                .is_some_and(f64::is_finite)
                && is_unit_interval_number(answer.get("confidence"))
                && answer.get("legend").and_then(Value::as_object).is_some()
                && answer
                    .get("probabilities")
                    .and_then(Value::as_object)
                    .is_some()
        }
        "box" => {
            let box_ok = answer
                .get("box")
                .and_then(Value::as_object)
                .is_some_and(|b| {
                    ["top", "bottom", "left", "right"]
                        .iter()
                        .all(|edge| is_unit_interval_number(b.get(*edge)))
                });
            let conf_ok = match answer.get("confidence") {
                Some(Value::Null) => true,
                other => is_unit_interval_number(other),
            };
            box_ok && conf_ok
        }
        _ => true,
    }
}

fn extract_usd_decimal(cell: &str) -> Option<String> {
    let idx = cell.find('$')?;
    let rest = cell[idx + 1..].trim_start();
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    decimal(&Value::String(num))
}

fn is_explicit_free_or_zero(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("free") || lower.contains("免费") || lower.contains("no charge") {
        return true;
    }
    if let Some(amount) = extract_usd_decimal(&lower) {
        return amount.bytes().all(|b| b == b'0' || b == b'.');
    }
    false
}

fn extract_jev_model_ids(text: &str) -> Vec<String> {
    let mut ids = BTreeSet::new();
    let bytes = text.as_bytes();
    for (i, _) in text.char_indices() {
        let rest = &text[i..];
        if rest
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("jev-"))
        {
            let valid_boundary = i == 0
                || !matches!(
                    bytes[i - 1],
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-'
                );
            if valid_boundary {
                let candidate: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '.'))
                    .collect();
                let candidate = candidate.trim_end_matches('.').to_ascii_lowercase();
                // Must contain a version digit (exclude marketing words like `jev-router` unless versioned).
                if candidate.len() >= 5
                    && candidate.chars().any(|c| c.is_ascii_digit())
                    && !candidate.contains("router")
                {
                    ids.insert(candidate);
                }
            }
        }
    }
    ids.into_iter().collect()
}

fn has_per_million_unit(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("1m")
        || lower.contains("1 m")
        || lower.contains("million")
        || lower.contains("每百万")
}

impl TypeSafe {
    fn parse(&self, document: &Value) -> Option<Pricing> {
        let text = document.as_str()?;
        if text.trim().is_empty() || !has_per_million_unit(text) {
            return None;
        }

        let mut prices: Vec<ModelPrice> = Vec::new();
        let mut seen_models: BTreeSet<String> = BTreeSet::new();

        // Strategy 1: Markdown table rows declaring explicit `jev-*` models with input & output columns.
        let mut in_pricing_table = false;
        let mut input_col: Option<usize> = None;
        let mut output_col: Option<usize> = None;

        for raw_line in text.lines() {
            let trimmed = raw_line.trim();
            if !trimmed.starts_with('|') {
                in_pricing_table = false;
                input_col = None;
                output_col = None;
                continue;
            }
            let cells: Vec<&str> = trimmed
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if cells.len() < 2 {
                continue;
            }
            if cells
                .iter()
                .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' '))
            {
                continue;
            }
            let lower_cells: Vec<String> = cells.iter().map(|c| c.to_ascii_lowercase()).collect();
            if !in_pricing_table
                && lower_cells
                    .iter()
                    .any(|c| c.contains("input") || c.contains("输入"))
            {
                input_col = lower_cells
                    .iter()
                    .position(|c| c.contains("input") || c.contains("输入"));
                output_col = lower_cells
                    .iter()
                    .position(|c| c.contains("output") || c.contains("输出"));
                in_pricing_table = true;
                continue;
            }
            if in_pricing_table {
                let row_ids = extract_jev_model_ids(cells[0]);
                if row_ids.is_empty() {
                    continue;
                }
                let Some(in_idx) = input_col.filter(|&idx| idx < cells.len()) else {
                    continue;
                };
                let Some(input_amount) = extract_usd_decimal(cells[in_idx]) else {
                    continue;
                };
                let output_amount = output_col.and_then(|idx| cells.get(idx)).and_then(|cell| {
                    if is_explicit_free_or_zero(cell) {
                        Some("0".to_owned())
                    } else {
                        extract_usd_decimal(cell)
                    }
                });
                let Some(output_amount) = output_amount else {
                    // Fail closed if output price is neither explicit USD nor explicitly free/zero.
                    continue;
                };
                for model_id in row_ids {
                    if !seen_models.insert(model_id.clone()) {
                        continue;
                    }
                    let mut explicit = vec![model_id.clone()];
                    // Canonicalize major.minor <-> major.minor.0 alias when explicitly declared in row.
                    if let Some(short) = model_id.strip_suffix(".0")
                        && !explicit.iter().any(|e| e == short)
                    {
                        explicit.push(short.to_owned());
                    }
                    prices.push(ModelPrice {
                        model: model_id,
                        rates: vec![
                            Rate {
                                condition: None,
                                meter: "input_tokens",
                                amount: input_amount.clone(),
                                currency: "USD",
                                per_units: 1_000_000,
                                unit: "token",
                            },
                            Rate {
                                condition: None,
                                meter: "output_tokens",
                                amount: output_amount.clone(),
                                currency: "USD",
                                per_units: 1_000_000,
                                unit: "token",
                            },
                        ],
                        unsupported_dimensions: vec!["enterprise_custom_contract_separate".into()],
                        source_rules: Some(json!({
                            "explicit_model_ids": explicit,
                            "endpoint": "/v1/systemone",
                            "shared_state_input_billed_once": true,
                            "explicit_zero_output": output_amount == "0",
                        })),
                    });
                }
            }
        }

        // Strategy 2: Prose / section layout on typesafe.ai/pricing (e.g., heading or summary
        // listing `jev-1.14` / `jev-1.14.0`, `$0.042 per 1M input tokens`, and explicit free output).
        if prices.is_empty() {
            let doc_ids = extract_jev_model_ids(text);
            let input_line = text.lines().find(|line| {
                let l = line.to_ascii_lowercase();
                l.contains('$')
                    && (l.contains("input") || l.contains("state") || l.contains("输入"))
                    && has_per_million_unit(&l)
            });
            let output_line = text.lines().find(|line| {
                let l = line.to_ascii_lowercase();
                (l.contains("output") || l.contains("answer") || l.contains("输出"))
                    && (is_explicit_free_or_zero(&l) || extract_usd_decimal(&l).is_some())
            });
            if let (Some(in_line), Some(out_line)) = (input_line, output_line)
                && let Some(input_amount) = extract_usd_decimal(in_line)
            {
                let output_amount = if is_explicit_free_or_zero(out_line) {
                    Some("0".to_owned())
                } else {
                    extract_usd_decimal(out_line)
                };
                if let Some(output_amount) = output_amount {
                    let target_ids = if doc_ids.is_empty() {
                        // If the page is clearly TypeSafe Jev pricing (mentions "jev" and "system one")
                        // without a versioned row, fail closed instead of inventing a version!
                        vec![]
                    } else {
                        doc_ids
                    };
                    for model_id in target_ids {
                        if !seen_models.insert(model_id.clone()) {
                            continue;
                        }
                        let mut explicit = vec![model_id.clone()];
                        if let Some(short) = model_id.strip_suffix(".0")
                            && !explicit.iter().any(|e| e == short)
                        {
                            explicit.push(short.to_owned());
                        }
                        prices.push(ModelPrice {
                            model: model_id,
                            rates: vec![
                                Rate {
                                    condition: None,
                                    meter: "input_tokens",
                                    amount: input_amount.clone(),
                                    currency: "USD",
                                    per_units: 1_000_000,
                                    unit: "token",
                                },
                                Rate {
                                    condition: None,
                                    meter: "output_tokens",
                                    amount: output_amount.clone(),
                                    currency: "USD",
                                    per_units: 1_000_000,
                                    unit: "token",
                                },
                            ],
                            unsupported_dimensions: vec![
                                "enterprise_custom_contract_separate".into(),
                            ],
                            source_rules: Some(json!({
                                "explicit_model_ids": explicit,
                                "endpoint": "/v1/systemone",
                                "shared_state_input_billed_once": true,
                                "explicit_zero_output": output_amount == "0",
                            })),
                        });
                    }
                }
            }
        }

        if prices.is_empty() {
            return None;
        }

        let ambiguities = vec![Ambiguity {
            kind: "shared_state_input_and_enterprise_scope",
            detail: "Shared text/image state input is billed once per /v1/systemone call (never multiplied by question count). Enterprise or custom agreements require separate account terms.".to_owned(),
        }];

        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version: None,
            conditions: vec![],
            observed_at_ms: None,
            status: "available",
            source: TYPESAFE_PRICING_SOURCE,
            basis: "official_list",
            prices,
            native_ratios: vec![],
            group_multipliers: Default::default(),
            discounts: vec![],
            ambiguities,
            recovery: None,
            reason: None,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn model_ids_respect_utf8_boundaries() {
        assert_eq!(
            super::extract_jev_model_ids("价格 · JEV-1.14 🧾 jev-1.13.0"),
            ["jev-1.13.0", "jev-1.14"]
        );
    }

    use super::*;

    #[test]
    fn parses_official_typesafe_markdown_table_and_prose_with_explicit_free_output() {
        let md_table = r#"# TypeSafe Pricing

All Jev models bill shared text and image state input once per 1M tokens.

| Model | Input (per 1M tokens) | Output (per 1M tokens) |
| --- | --- | --- |
| `jev-1.14.0` | $0.042 | Free ($0) |
| `jev-1.13.0` | $0.042 | Free |
"#;
        let pricing = ADAPTER.pricing(&Value::String(md_table.to_owned()));
        assert_eq!(pricing.status, "available");
        assert_eq!(pricing.basis, "official_list");
        assert_eq!(pricing.prices.len(), 2);
        let j14 = pricing
            .prices
            .iter()
            .find(|p| p.model == "jev-1.14.0")
            .unwrap();
        assert_eq!(j14.rates[0].meter, "input_tokens");
        assert_eq!(j14.rates[0].amount, "0.042");
        assert_eq!(j14.rates[0].per_units, 1_000_000);
        assert_eq!(j14.rates[1].meter, "output_tokens");
        assert_eq!(j14.rates[1].amount, "0");
        assert_eq!(
            j14.source_rules.as_ref().unwrap()["shared_state_input_billed_once"],
            true
        );

        let md_prose = r#"# TypeSafe Jev Pricing
Supported models: `jev-1.14.0`
- Input tokens (text and images in shared state): **$0.042 per 1M tokens**
- Output tokens (named answers): **Free**
"#;
        let prose_pricing = ADAPTER.pricing(&Value::String(md_prose.to_owned()));
        assert_eq!(prose_pricing.status, "available");
        assert_eq!(prose_pricing.prices.len(), 1);
        assert_eq!(prose_pricing.prices[0].model, "jev-1.14.0");
        assert_eq!(prose_pricing.prices[0].rates[0].amount, "0.042");
        assert_eq!(prose_pricing.prices[0].rates[1].amount, "0");
    }

    #[test]
    fn fails_closed_when_output_price_is_omitted_or_schema_drifts() {
        let missing_output = "# Pricing\n`jev-1.14.0`: $0.042 per 1M input tokens\n";
        let quote = ADAPTER.pricing(&Value::String(missing_output.to_owned()));
        assert_eq!(quote.status, "unavailable");
        assert_eq!(quote.reason, Some("official_price_schema_changed"));
    }

    #[test]
    fn verifies_systemone_typed_answers_and_distinguishes_451_and_chat_responses() {
        assert_eq!(
            verify_systemone_response(451, &json!({"error":"region"}), &[("is_ok", "noul")]),
            SystemOneProbeVerdict::RegionBlocked451
        );
        // Chat completion shape MUST NOT verify System One!
        let chat_shape = json!({
            "model": "jev-1.14.0",
            "choices": [{"message": {"content": "yes"}}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 2}
        });
        assert!(matches!(
            verify_systemone_response(200, &chat_shape, &[("is_ok", "noul")]),
            SystemOneProbeVerdict::CapabilityUnconfirmed {
                reason: "chat_completion_not_systemone",
                ..
            }
        ));
        // Bare primitive answer (non-typed) MUST NOT verify official System One!
        let bare_answer = json!({
            "model": "jev-1.14.0",
            "answers": {"is_ok": true},
            "usage": {"input_tokens": 48, "output_tokens": 6}
        });
        assert!(matches!(
            verify_systemone_response(200, &bare_answer, &[("is_ok", "noul")]),
            SystemOneProbeVerdict::CapabilityUnconfirmed {
                reason: "systemone_missing_or_invalid_typed_answers",
                ..
            }
        ));
        // Missing output_tokens in probe response stays Uncertain.
        let missing_output = json!({
            "model": "jev-1.14.0",
            "answers": {"is_ok": {"type": "noul", "noul": 0.99}},
            "usage": {"input_tokens": 48}
        });
        assert_eq!(
            verify_systemone_response(200, &missing_output, &[("is_ok", "noul")]),
            SystemOneProbeVerdict::Uncertain {
                reason: "systemone_missing_usage_tokens",
            }
        );
        // Valid official typed answers (noul + choice + score + box) verify cleanly.
        let valid = json!({
            "model": "jev-1.14.0",
            "answers": {
                "is_ok": {"type": "noul", "noul": 0.98},
                "tone": {
                    "type": "choice",
                    "choice": "calm",
                    "confidence": 0.7,
                    "probabilities": {"angry": 0.15, "calm": 0.8, "excited": 0.05}
                },
                "urgency": {
                    "type": "score",
                    "score": 1.7,
                    "confidence": 0.55,
                    "legend": {"0": "Can wait", "1": "This week", "2": "Today"},
                    "probabilities": {"0": 0.1, "1": 0.1, "2": 0.8}
                },
                "region": {
                    "type": "box",
                    "box": {"top": 0.2, "bottom": 0.66, "left": 0.19, "right": 0.68},
                    "confidence": null
                }
            },
            "usage": {"input_tokens": 120, "output_tokens": 12}
        });
        assert_eq!(
            verify_systemone_response(
                200,
                &valid,
                &[
                    ("is_ok", "noul"),
                    ("tone", "choice"),
                    ("urgency", "score"),
                    ("region", "box"),
                ],
            ),
            SystemOneProbeVerdict::Verified {
                response_model: "jev-1.14.0".into(),
                prompt_tokens: 120,
                completion_tokens: 12,
            }
        );
        // Wrong answer type or missing requested question stays capability_unconfirmed.
        assert!(matches!(
            verify_systemone_response(200, &valid, &[("is_ok", "choice")]),
            SystemOneProbeVerdict::CapabilityUnconfirmed {
                reason: "systemone_missing_or_invalid_typed_answers",
                ..
            }
        ));
    }
}
