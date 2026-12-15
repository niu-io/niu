use super::{ProviderAdapter, types::*};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub struct TypeSafe;
pub static ADAPTER: TypeSafe = TypeSafe;

/// Official first-party TypeSafe / Jev public pricing page (serves Markdown for `Accept: text/markdown`).
/// Never hardcodes rates or infers free output without an explicit published statement.
pub const OFFICIAL_PRICE_SOURCE: &str = "https://typesafe.ai/pricing";

impl ProviderAdapter for TypeSafe {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "typesafe",
            name: "TypeSafe",
            protocol: "openai",
            api_base: crate::typesafe::BASE,
            website: "https://console.typesafe.ai/keys",
            api_key_url: Some("https://console.typesafe.ai/keys"),
            api_key_url_kind: Some(ApiKeyHelpKind::Direct),
            model_families: &["typesafe", "jev", "systemone", "system one"],
            known_model_names: Vec::new(),
            price_support: PriceSupport::OfficialMarkdown,
            price_source: OFFICIAL_PRICE_SOURCE,
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "official_endpoint",
                "model_catalog_discovery",
                "official_markdown_prices",
                "explicit_free_output",
                "fail_closed_schema",
            ],
            price_currency: Some("USD"),
        }
    }

    fn pricing(&self, document: &Value) -> Pricing {
        self.parse(document).unwrap_or_else(|| {
            Pricing::unavailable_with_recovery(
                self.descriptor().price_source,
                "official_price_schema_changed",
                recovery::REVIEW_SOURCE_CONTRACT,
            )
        })
    }
}

fn extract_frontmatter_published(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("---")?;
    let end = rest.find("\n---")?;
    let header = &rest[..end];
    for line in header.lines() {
        let l = line.trim();
        if let Some(after) = l.strip_prefix("published:") {
            let val = after.trim().trim_matches('"').trim_matches('\'').trim();
            if !val.is_empty() && val.len() <= 120 {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn parse_usd_before_phrase(text: &str, phrase: &str) -> BTreeSet<String> {
    let lower = text.to_ascii_lowercase();
    let mut found = BTreeSet::new();
    let mut search_from = 0usize;
    while let Some(pos) = lower[search_from..].find(phrase) {
        let abs_pos = search_from + pos;
        // Look backwards up to 48 bytes for `$<decimal>` (handles `# $0.042\n\nper million input tokens`,
        // `Jev costs $0.042 per million input tokens`, and `Available now, $0.042, per million input tokens`)
        let window_start = abs_pos.saturating_sub(48);
        // Ensure valid UTF-8 char boundary
        let mut safe_start = window_start;
        while safe_start < abs_pos && !text.is_char_boundary(safe_start) {
            safe_start += 1;
        }
        let prefix = &text[safe_start..abs_pos];
        if let Some(dollar_idx) = prefix.rfind('$') {
            let candidate_slice = &prefix[dollar_idx + 1..];
            let mut end = 0usize;
            let mut seen_dot = false;
            for (idx, ch) in candidate_slice.char_indices() {
                if ch.is_ascii_digit() {
                    end = idx + ch.len_utf8();
                } else if ch == '.' && !seen_dot {
                    seen_dot = true;
                    end = idx + ch.len_utf8();
                } else {
                    break;
                }
            }
            if end > 0 {
                let between = candidate_slice[end..].trim();
                // Allow only whitespace, punctuation (`,`, `.`), or markdown separators between `$amount` and phrase
                if between
                    .chars()
                    .all(|c| c.is_whitespace() || matches!(c, ',' | '.' | '*' | '`'))
                    && let Some(norm) = decimal(&Value::String(candidate_slice[..end].to_owned()))
                {
                    found.insert(norm);
                }
            }
        }
        search_from = abs_pos + phrase.len();
    }
    found
}

impl TypeSafe {
    /// Fail-closed parser for `https://typesafe.ai/pricing` (`Accept: text/markdown`).
    /// Requires:
    /// 1. Explicit USD `$<decimal>` paired with `per million input tokens` (all occurrences must agree).
    /// 2. Explicit statement that output tokens are free (`Output tokens are free` or `Free, output tokens`).
    ///
    /// Never infers zero output when absent; never treats Custom Plan as PAYG.
    fn parse(&self, document: &Value) -> Option<Pricing> {
        let text = document.as_str()?;
        let lower = text.to_ascii_lowercase();
        if !lower.contains("typesafe") && !lower.contains("jev") {
            return None;
        }

        let input_amounts = parse_usd_before_phrase(text, "per million input tokens");
        if input_amounts.len() != 1 {
            // Zero matches OR conflicting input prices on the same page -> fail closed!
            return None;
        }
        let input_amount = input_amounts.into_iter().next()?;

        let explicit_free_output =
            lower.contains("output tokens are free") || lower.contains("free, output tokens");
        if !explicit_free_output {
            // Never assume missing output pricing is zero!
            return None;
        }

        let source_version = extract_frontmatter_published(text);
        let shared_state_once = lower.contains("reads the `state` once per request")
            || lower.contains("pay for the state once");

        let mut ambiguities = vec![Ambiguity {
            kind: "public_list_not_account_invoice",
            detail: "Published TypeSafe Pay-as-you-go public list price; account-specific Custom Plan agreements or enterprise terms are not inferred from this document."
                .to_owned(),
        }];
        if lower.contains("custom plan") {
            ambiguities.push(Ambiguity {
                kind: "custom_plan_excluded_from_public_payg",
                detail: "TypeSafe also publishes a negotiated Custom Plan; public PAYG rates apply only to standard self-serve accounts unless an explicit contract specifies otherwise."
                    .to_owned(),
            });
        }

        let price = ModelPrice {
            source_rules: Some(json!({
                "applies_to_families": ["jev", "systemone", "system-one"],
                "explicit_free_output": true,
                "shared_state_billed_once_per_request": shared_state_once,
                "paid_tier": "pay_as_you_go",
            })),
            model: "jev".to_owned(),
            rates: vec![
                Rate {
                    condition: None,
                    meter: "input_tokens",
                    amount: input_amount,
                    currency: "USD",
                    per_units: 1_000_000,
                    unit: "token",
                },
                // Valid explicit zero rate backed directly by published `Output tokens are free.`
                Rate {
                    condition: None,
                    meter: "output_tokens",
                    amount: "0".to_owned(),
                    currency: "USD",
                    per_units: 1_000_000,
                    unit: "token",
                },
            ],
            unsupported_dimensions: vec![],
        };

        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version,
            conditions: vec![],
            observed_at_ms: None,
            status: "available",
            source: self.descriptor().price_source,
            basis: "official_list",
            prices: vec![price],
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
    use super::*;

    const SAMPLE_TYPESAFE_MD: &str = r#"---
title: Pricing - TypeSafe AI
description: Jev costs $0.042 per million input tokens. Output tokens are free.
published: "Dec 4, 2026, 11:42 PM UTC"
---

Jev.Pricing

# $0.042

per million input tokens

Output tokens are free.

### Pay as you go
Available now, $0.042, per million input tokens, Free, output tokens

### Custom Plan
Talk to us

## Pay For The State Once
Jev reads the `state` once per request and evaluates every question against it in parallel.
"#;

    #[test]
    fn parses_typesafe_official_markdown_with_explicit_free_output() {
        let quote = ADAPTER.pricing(&Value::String(SAMPLE_TYPESAFE_MD.to_owned()));
        assert_eq!(quote.status, "available");
        assert_eq!(quote.basis, "official_list");
        assert_eq!(quote.source, OFFICIAL_PRICE_SOURCE);
        assert_eq!(
            quote.source_version.as_deref(),
            Some("Dec 4, 2026, 11:42 PM UTC")
        );
        assert_eq!(quote.prices.len(), 1);
        let jev = &quote.prices[0];
        assert_eq!(jev.model, "jev");
        assert_eq!(jev.rates.len(), 2);
        assert_eq!(jev.rates[0].meter, "input_tokens");
        assert_eq!(jev.rates[0].amount, "0.042");
        assert_eq!(jev.rates[0].currency, "USD");
        assert_eq!(jev.rates[0].per_units, 1_000_000);
        assert_eq!(jev.rates[0].unit, "token");
        assert_eq!(jev.rates[1].meter, "output_tokens");
        assert_eq!(jev.rates[1].amount, "0");
        assert_eq!(jev.rates[1].currency, "USD");
        assert_eq!(
            jev.source_rules.as_ref().unwrap()["explicit_free_output"],
            true
        );
        assert_eq!(
            jev.source_rules.as_ref().unwrap()["shared_state_billed_once_per_request"],
            true
        );
    }

    #[test]
    fn fails_closed_when_free_output_statement_missing_or_rates_conflict() {
        let missing_free = "---\ntitle: Pricing - TypeSafe AI\n---\nJev costs $0.042 per million input tokens.";
        let q1 = ADAPTER.pricing(&Value::String(missing_free.to_owned()));
        assert_eq!(q1.status, "unavailable");
        assert_eq!(q1.reason, Some("official_price_schema_changed"));

        let conflicting = "TypeSafe Jev costs $0.042 per million input tokens. Also $0.08 per million input tokens. Output tokens are free.";
        let q2 = ADAPTER.pricing(&Value::String(conflicting.to_owned()));
        assert_eq!(q2.status, "unavailable");
        assert_eq!(q2.reason, Some("official_price_schema_changed"));
    }
}
