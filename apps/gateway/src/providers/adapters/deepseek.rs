use super::{ProviderAdapter, types::*};
use serde_json::Value;

pub struct DeepSeek;
pub static ADAPTER: DeepSeek = DeepSeek;

impl ProviderAdapter for DeepSeek {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "deepseek",
            name: "DeepSeek",
            protocol: "openai",
            api_base: "https://api.deepseek.com",
            website: "https://platform.deepseek.com/api_keys",
            price_support: PriceSupport::OfficialMarkdown,
            price_source: "https://api-docs.deepseek.com/quick_start/pricing.md",
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "official_markdown_prices",
                "cache_hit_miss_meters",
                "peak_off_peak_conditions",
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
impl DeepSeek {
    /// Parse either the official English USD page (`https://api-docs.deepseek.com/quick_start/pricing.md`)
    /// or the official Chinese CNY page (`https://api-docs.deepseek.com/zh-cn/quick_start/pricing.md`)
    /// as completely independent native-currency tables (never dividing CNY/USD as an exchange rate).
    /// Fail closed on changed units, unknown currencies (e.g. EUR), missing/duplicate rows, or missing
    /// peak/off-peak holiday rules.
    fn parse(&self, document: &Value) -> Option<Pricing> {
        let text = document.as_str()?;
        if text.contains("per 1M tokens") {
            self.parse_usd(text)
        } else if text.contains("每百万")
            || text.contains("百万 tokens")
            || text.contains("百万tokens")
        {
            self.parse_cny(text)
        } else {
            None
        }
    }

    fn parse_usd(&self, text: &str) -> Option<Pricing> {
        let rule = text.lines().find(|line| {
            line.contains("Peak hours are")
                && line.contains("UTC")
                && line.contains("Chinese public holidays")
        })?;
        if rule.len() > 2000 {
            return None;
        }
        let discount_rule = text
            .lines()
            .find(|line| line.contains("Off-peak rates are half of the peak rates"));
        let rows: Vec<Vec<&str>> = text
            .lines()
            .filter(|line| line.starts_with('|'))
            .map(|line| {
                line.trim()
                    .trim_matches('|')
                    .split('|')
                    .map(str::trim)
                    .collect()
            })
            .collect();
        let headers: Vec<_> = rows
            .iter()
            .filter(|row| row.first() == Some(&"MODEL"))
            .collect();
        if headers.len() != 1 || headers[0].len() != 5 {
            return None;
        }
        let mut prices = Vec::new();
        for label in &headers[0][3..] {
            let id = label.split('(').next()?.trim();
            if !id.starts_with("deepseek-")
                || id.len() > 200
                || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                || prices.iter().any(|p: &ModelPrice| p.model == id)
            {
                return None;
            }
            prices.push(ModelPrice {
                source_rules: None,
                model: id.to_owned(),
                rates: vec![],
                unsupported_dimensions: vec!["server_side_search_and_fetch_not_included".into()],
            });
        }
        let mut seen = std::collections::BTreeSet::new();
        for row in rows
            .iter()
            .filter(|row| row.first().is_some_and(|v| v.starts_with("PRICING")))
        {
            if row.len() != 5 {
                return None;
            }
            let meter = match row[1] {
                "1M INPUT TOKENS / (CACHE HIT)" => "cached_input_tokens",
                "1M INPUT TOKENS / (CACHE MISS)" => "input_tokens",
                "1M OUTPUT TOKENS" => "output_tokens",
                _ => return None,
            };
            let condition = match row[2] {
                "OFF-PEAK" => "off_peak",
                "PEAK" => "peak",
                _ => return None,
            };
            if !seen.insert((meter, condition)) {
                return None;
            }
            for (price, raw) in prices.iter_mut().zip(&row[3..]) {
                price.rates.push(Rate {
                    meter,
                    condition: Some(condition),
                    amount: decimal(&Value::String(raw.strip_prefix('$')?.to_owned()))?,
                    currency: "USD",
                    per_units: 1_000_000,
                    unit: "token",
                });
            }
        }
        if seen.len() != 6 {
            return None;
        }
        let mut discounts = Vec::new();
        if let Some(line) = discount_rule {
            discounts.push(Discount {
                model: None,
                kind: "off_peak_discount",
                description: line.to_owned(),
                source_rules: None,
            });
        }
        let mut ambiguities = vec![Ambiguity {
            kind: "time_condition",
            detail: "Peak and off-peak rates are separately published. No time window or holiday calendar is selected automatically; estimates require an explicit condition.".to_owned(),
        }];
        if text.contains("Search & Fetch Pricing") {
            ambiguities.push(Ambiguity {
                kind: "separate_search_fetch_pricing",
                detail: "Search and Fetch are billed per successful request, not per token. Those rates are outside this token quote and remain unsupported dimensions.".to_owned(),
            });
        }
        if discount_rule.is_none() {
            ambiguities.push(Ambiguity {
                kind: "discount_relation_not_stated",
                detail: "The page did not state the off-peak/peak discount relation in the qualified form; the separate rates are still preserved."
                    .to_owned(),
            });
        }
        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version: None,
            observed_at_ms: None,
            status: "partial",
            source: self.descriptor().price_source,
            basis: "advertised",
            prices,
            native_ratios: vec![],
            group_multipliers: Default::default(),
            conditions: vec![
                PriceCondition {
                    id: "peak",
                    description: rule.to_owned(),
                },
                PriceCondition {
                    id: "off_peak",
                    description: rule.to_owned(),
                },
            ],
            discounts,
            ambiguities,
            recovery: Some(recovery::SELECT_CONDITION),
            reason: Some("explicit_time_condition_required_search_and_fetch_excluded"),
        })
    }

    /// Independent official Chinese CNY table (`https://api-docs.deepseek.com/zh-cn/quick_start/pricing.md`).
    /// Preserves native CNY rates (e.g. off-peak 0.02 / 1 / 4 CNY per 1M tokens, peak 2x) without
    /// ever deriving an FX rate against the USD table. When Chinese public holiday calendar data is
    /// absent, budgeting uses the conservative `peak` upper bound while actual off-peak billing awaits reconciliation.
    fn parse_cny(&self, text: &str) -> Option<Pricing> {
        let rule = text.lines().find(|line| {
            (line.contains("高峰") || line.contains("标准时段") || line.contains("优惠时段"))
                && (line.contains("UTC") || line.contains("北京"))
                && (line.contains("节假日") || line.contains("公休日"))
        })?;
        if rule.len() > 2000 {
            return None;
        }
        let rows: Vec<Vec<&str>> = text
            .lines()
            .filter(|line| line.trim_start().starts_with('|'))
            .map(|line| {
                line.trim()
                    .trim_matches('|')
                    .split('|')
                    .map(str::trim)
                    .collect()
            })
            .collect();
        let header = rows
            .iter()
            .find(|row| row.len() >= 4 && row.iter().any(|cell| cell.contains("deepseek-")))?;
        let model_start = header.iter().position(|cell| cell.contains("deepseek-"))?;
        let mut prices = Vec::new();
        for label in &header[model_start..] {
            let cleaned = label.trim_matches('`').split(['(', '（']).next()?.trim();
            if !cleaned.starts_with("deepseek-")
                || cleaned.len() > 200
                || !cleaned
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
                || prices.iter().any(|p: &ModelPrice| p.model == cleaned)
            {
                return None;
            }
            prices.push(ModelPrice {
                source_rules: Some(serde_json::json!({
                    "independent_currency_table": "CNY",
                    "conservative_budget_condition": "peak",
                    "holiday_calendar_absent_uses_peak_upper_bound": true,
                    "no_cross_currency_fx_inference": true,
                })),
                model: cleaned.to_owned(),
                rates: vec![],
                unsupported_dimensions: vec!["server_side_search_and_fetch_not_included".into()],
            });
        }
        if prices.is_empty() {
            return None;
        }
        let mut seen = std::collections::BTreeSet::new();
        for row in &rows {
            if row.len() != header.len() {
                continue;
            }
            let prefix = row[..model_start].join(" ");
            let meter = if prefix.contains("缓存命中") {
                "cached_input_tokens"
            } else if prefix.contains("缓存未命中") {
                "input_tokens"
            } else if prefix.contains("输出") {
                "output_tokens"
            } else {
                continue;
            };
            let condition = if prefix.contains("低谷")
                || prefix.contains("优惠")
                || prefix.contains("OFF-PEAK")
            {
                "off_peak"
            } else if prefix.contains("高峰") || prefix.contains("标准") || prefix.contains("PEAK")
            {
                "peak"
            } else {
                return None;
            };
            if !seen.insert((meter, condition)) {
                return None;
            }
            for (price, raw) in prices.iter_mut().zip(&row[model_start..]) {
                let stripped = raw
                    .trim()
                    .strip_prefix('¥')
                    .or_else(|| raw.trim().strip_prefix('￥'))
                    .or_else(|| raw.trim().strip_suffix("元"))?
                    .trim();
                price.rates.push(Rate {
                    meter,
                    condition: Some(condition),
                    amount: decimal(&Value::String(stripped.to_owned()))?,
                    currency: "CNY",
                    per_units: 1_000_000,
                    unit: "token",
                });
            }
        }
        if seen.len() != 6 {
            return None;
        }
        let ambiguities = vec![
            Ambiguity {
                kind: "time_condition",
                detail: "CNY peak and off-peak rates are published independently from USD. Never divide CNY/USD as an exchange rate; when the Chinese public holiday calendar is unavailable, use peak as the conservative upper bound and mark actual off-peak settlement pending reconciliation.".to_owned(),
            },
            Ambiguity {
                kind: "separate_search_fetch_pricing",
                detail: "Standalone Search and Fetch are billed per successful request outside token rates; do not double-count built-in search context as external tools.".to_owned(),
            },
        ];
        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version: None,
            observed_at_ms: None,
            status: "partial",
            source: "https://api-docs.deepseek.com/zh-cn/quick_start/pricing.md",
            basis: "official_list",
            prices,
            native_ratios: vec![],
            group_multipliers: Default::default(),
            conditions: vec![
                PriceCondition {
                    id: "peak",
                    description: rule.to_owned(),
                },
                PriceCondition {
                    id: "off_peak",
                    description: rule.to_owned(),
                },
            ],
            discounts: vec![],
            ambiguities,
            recovery: Some(recovery::SELECT_CONDITION),
            reason: Some("explicit_time_condition_required_search_and_fetch_excluded"),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::adapters::{Quantity, estimate};
    fn fixture() -> String {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/provider-pricing/deepseek.pricing.md"
        ))
        .to_owned()
    }
    fn synthetic() -> String {
        let mut text="per 1M tokens\nPeak hours are source-defined UTC hours, excluding Chinese public holidays.\n| MODEL | MODEL | MODEL | deepseek-example(1) | deepseek-test |\n".to_owned();
        for meter in [
            "1M INPUT TOKENS / (CACHE HIT)",
            "1M INPUT TOKENS / (CACHE MISS)",
            "1M OUTPUT TOKENS",
        ] {
            for condition in ["OFF-PEAK", "PEAK"] {
                text += &format!("| PRICING(2) | {meter} | {condition} | $0.1 | $0.2 |\n");
            }
        }
        text
    }
    #[test]
    fn official_markdown_keeps_time_conditions_and_discount_evidence() {
        let quote = ADAPTER.pricing(&Value::String(fixture()));
        assert_eq!(quote.status, "partial");
        assert_eq!(quote.normalization_version, 2);
        assert_eq!(quote.prices.len(), 2);
        assert_eq!(quote.prices[0].rates.len(), 6);
        assert_eq!(quote.prices[0].rates[0].per_units, 1_000_000);
        assert_eq!(quote.prices[0].rates[0].currency, "USD");
        assert_eq!(quote.conditions.len(), 2);
        assert!(
            quote
                .discounts
                .iter()
                .any(|item| item.kind == "off_peak_discount")
        );
        assert_eq!(quote.recovery, Some("select_condition_explicitly"));
    }
    #[test]
    fn official_markdown_fails_closed_on_schema_drift() {
        let raw = synthetic();
        let quote = ADAPTER.pricing(&Value::String(raw.clone()));
        assert_eq!(quote.prices.len(), 2);
        assert_eq!(quote.prices[0].rates.len(), 6);
        assert!(
            quote
                .ambiguities
                .iter()
                .any(|item| item.kind == "discount_relation_not_stated")
        );
        let evidence = serde_json::to_value(&quote).unwrap();
        let unknown = estimate(
            &evidence,
            "deepseek-example",
            &[Quantity {
                meter: "input_tokens".into(),
                units: "1000000".into(),
                condition: None,
            }],
        )
        .unwrap();
        assert_eq!(unknown["totals"], serde_json::json!([]));
        let selected = estimate(
            &evidence,
            "deepseek-example",
            &[Quantity {
                meter: "input_tokens".into(),
                units: "1000000".into(),
                condition: Some("peak".into()),
            }],
        )
        .unwrap();
        assert_eq!(selected["totals"][0]["amount"], "0.1");
        assert_eq!(selected["status"], "partial");
        for changed in [
            raw.replace("1M OUTPUT TOKENS", "1K OUTPUT TOKENS"),
            raw.replace("$0.1", "€0.1"),
            raw.replace("PEAK", "BUSY"),
            raw.replace("Chinese public holidays", "unknown holidays"),
        ] {
            assert_eq!(
                ADAPTER.pricing(&Value::String(changed)).status,
                "unavailable"
            );
        }
        let malformed = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/provider-pricing/deepseek.malformed.md"
        ));
        assert_eq!(
            ADAPTER.pricing(&Value::String(malformed.to_owned())).status,
            "unavailable"
        );
        let empty = ADAPTER.pricing(&Value::String(String::new()));
        assert_eq!(empty.reason, Some("official_price_schema_changed"));
        assert_eq!(empty.recovery, Some("review_source_contract"));
    }
    #[test]
    fn search_and_fetch_are_explicit_incomplete_coverage() {
        let quote = ADAPTER.pricing(&Value::String(fixture()));
        assert!(quote.prices.iter().all(|price| {
            price
                .unsupported_dimensions
                .contains(&"server_side_search_and_fetch_not_included".to_owned())
        }));
        assert!(
            quote
                .ambiguities
                .iter()
                .any(|item| item.kind == "separate_search_fetch_pricing")
        );
    }

    #[test]
    fn independent_cny_table_preserves_native_cny_without_fx_inference() {
        let cny_doc = r#"# 价格说明（每百万 tokens）
高峰时段为周一至周五 UTC 01:00–04:00、06:00–10:00（中国法定节假日除外），低谷时段为半价。
| 计费项 | 时段 | deepseek-chat | deepseek-reasoner |
| --- | --- | --- | --- |
| 输入（缓存命中） | 低谷 | ¥0.02 | ¥0.02 |
| 输入（缓存命中） | 高峰 | ¥0.04 | ¥0.04 |
| 输入（缓存未命中） | 低谷 | ¥1 | ¥1 |
| 输入（缓存未命中） | 高峰 | ¥2 | ¥2 |
| 输出 | 低谷 | ¥4 | ¥4 |
| 输出 | 高峰 | ¥8 | ¥8 |
"#;
        let quote = ADAPTER.pricing(&Value::String(cny_doc.to_owned()));
        assert_eq!(quote.status, "partial");
        assert_eq!(quote.basis, "official_list");
        assert_eq!(quote.prices.len(), 2);
        let chat = quote
            .prices
            .iter()
            .find(|p| p.model == "deepseek-chat")
            .unwrap();
        assert_eq!(chat.rates.len(), 6);
        assert!(chat.rates.iter().all(|r| r.currency == "CNY"));
        assert!(chat.rates.iter().any(|r| {
            r.meter == "cached_input_tokens"
                && r.condition == Some("off_peak")
                && r.amount == "0.02"
        }));
        assert!(chat.rates.iter().any(|r| {
            r.meter == "output_tokens" && r.condition == Some("peak") && r.amount == "8"
        }));
        assert_eq!(
            chat.source_rules.as_ref().unwrap()["conservative_budget_condition"],
            "peak"
        );
    }
}
