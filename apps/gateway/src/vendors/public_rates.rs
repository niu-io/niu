//! Model prices are matched by service and exact ID. A wire protocol does not identify a seller.
use super::{VerifiedProbeRates, decimal_amount_to_nanos_per_1m};
use serde_json::{Value, json};

pub(super) fn host(base: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(super) fn direct(host: &str) -> bool {
    matches!(
        host,
        "api.openai.com"
            | "api.qnaigc.com"
            | "api.anthropic.com"
            | "generativelanguage.googleapis.com"
            | "api.deepseek.com"
            | "api.z.ai"
            | "api.minimax.io"
            | "api.minimax.chat"
            | "api.minimaxi.com"
            | "api.minimax.cn"
            | "open.bigmodel.cn"
            | "ark.cn-beijing.volces.com"
            | "maas.qianwenaiapi.com"
            | "maas.qwencloudapi.com"
            | "dashscope.aliyuncs.com"
            | "dashscope-intl.aliyuncs.com"
            | "dashscope-us.aliyuncs.com"
            | "api.typesafe.ai"
    ) || host.ends_with(".maas.qianwenaiapi.com")
        || host.ends_with(".maas.qwencloudapi.com")
        || host.ends_with(".maas.aliyuncs.com")
}

// Qiniu lists CNY per thousand tokens. The published brackets are (low, high],
// with -1 as an open end. Preserve the entire schedule or decline the quote.
fn qiniu_price(model: &Value, now: i64) -> Option<Value> {
    let id = model["id"].as_str()?;
    if model["private"] != false || id.is_empty() || id.len() > 200 {
        return None;
    }
    if let Some(date) = model["retirement_at"].as_str().filter(|s| !s.is_empty())
        && super::parse_iso_utc_date_to_epoch(date)? <= now
    {
        return None;
    }
    let rules = model["pricing_rules_v2"].as_array()?;
    if rules.is_empty() || rules.len() > 33 {
        return None;
    }
    let mut rates = Vec::new();
    let mut tiers = Vec::new();
    let mut low = 0;
    for (index, rule) in rules.iter().enumerate() {
        let input = rule["input_range"].as_array()?;
        if input.len() != 2
            || input[0].as_i64()? != low
            || rule["output_range"] != json!([0, -1])
            || rule["input_item_type"] != ""
            || rule["output_item_type"] != ""
            || !rule["details"].as_object()?.is_empty()
            || rule.as_object()?.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "input_range"
                        | "output_range"
                        | "input_item_type"
                        | "output_item_type"
                        | "details"
                        | "details_v2"
                        | "item_order"
                )
            })
        {
            return None;
        }
        let high = input[1].as_i64()?;
        if (index + 1 == rules.len() && high != -1) || (index + 1 < rules.len() && high <= low) {
            return None;
        }
        let mut band = json!({"min_prompt_tokens":low.checked_add(1)?});
        for (key, quote) in rule["details_v2"].as_object()? {
            let (field, meter) = match key.as_str() {
                "input" | "ncache" => ("prompt", "input_tokens"),
                "output" => ("completion", "output_tokens"),
                "cache" => ("input_cache_read", "cached_input_tokens"),
                "c_cache" => ("input_cache_write", "cache_write_input_tokens"),
                _ => return None,
            };
            if !band[field].is_null() || quote["unit_name"] != "token" || quote["unit_size"] != 1000
            {
                return None;
            }
            let amount = crate::providers::adapters::decimal(&quote["unit_price"])?;
            if decimal_amount_to_nanos_per_1m(&amount, 1000)? <= 0 {
                return None;
            }
            band[field] = json!(amount);
            if index == 0 {
                rates.push(json!({"meter":meter,"amount":amount,"currency":"CNY","per_units":1000,"unit":"token"}));
            }
        }
        if band["prompt"].is_null() || band["completion"].is_null() {
            return None;
        }
        if index > 0 {
            for key in ["input_cache_read", "input_cache_write"] {
                let meter = if key == "input_cache_read" {
                    "cached_input_tokens"
                } else {
                    "cache_write_input_tokens"
                };
                if band[key].is_null() == rates.iter().any(|r| r["meter"] == meter) {
                    return None;
                }
            }
            tiers.push(band);
        }
        low = high;
    }
    Some(
        json!({"model":id,"rates":rates,"source_rules":{"source":QINIU_SOURCE,"model":id,"tiers":tiers}}),
    )
}

pub(super) const QINIU_SOURCE: &str = "https://www.qiniu.com/ai/models";
pub(super) fn qiniu_document(html: &str) -> Option<Value> {
    let models = crate::providers::adapters::qiniu_models(html)?;
    let observed = crate::providers::adapters::now_ms()?;
    let now = i64::try_from(observed / 1000).ok()?;
    let mut counts = std::collections::BTreeMap::new();
    let names = |m: &Value| {
        std::iter::once(&m["id"])
            .chain(m["model_alias"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .map(str::to_ascii_lowercase)
            .collect::<std::collections::BTreeSet<_>>()
    };
    for m in &models {
        for k in names(m) {
            *counts.entry(k).or_insert(0usize) += 1;
        }
    }
    let mut prices = Vec::new();
    for m in &models {
        let Some(mut price) = qiniu_price(m, now) else {
            continue;
        };
        if counts.get(&m["id"].as_str()?.to_ascii_lowercase()) != Some(&1) {
            continue;
        }
        let ids = names(m)
            .into_iter()
            .filter(|k| counts[k] == 1)
            .collect::<Vec<_>>();
        price["source_rules"]["explicit_model_ids"] = json!(ids);
        price["source_rules"]["observed_at_ms"] = json!(observed);
        prices.push(price);
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, html.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Some(
        json!({"source":QINIU_SOURCE,"basis":"official_list","source_digest":digest,"observed_at_ms":observed,"prices":prices}),
    )
}

// Reviewed standard synchronous regional prices per million tokens, 2026-12-16.
// Region-specific rates never cross hosts. Keep duration-dependent writes distinct.
pub(super) fn reviewed(host: &str, id: &str) -> Option<Value> {
    let (source, input, output, read, write, long) = match (host, id) {
        ("generativelanguage.googleapis.com", "gemini-3.6-flash" | "gemini-3.8-flash") => (
            "https://aistudio.google.com/docs/pricing.md",
            "0.75",
            "3.75",
            Some("0.075"),
            None,
            None,
        ),
        (
            "generativelanguage.googleapis.com",
            "gemini-3.1-pro-preview" | "gemini-3.1-pro-preview-customtools",
        ) => (
            "https://aistudio.google.com/docs/pricing.md",
            "2",
            "12",
            Some("0.20"),
            None,
            Some((200001, "4", "18", Some("0.40"))),
        ),
        ("api.openai.com", "gpt-5.4") => (
            "https://developers.openai.com/api/docs/models/gpt-5.4",
            "2.5",
            "15",
            Some("0.25"),
            None,
            Some((272001, "5", "22.5", Some("0.5"))),
        ),
        ("api.openai.com", "gpt-5.4-mini") => (
            "https://developers.openai.com/api/docs/models/gpt-5.4-mini",
            "0.75",
            "4.5",
            Some("0.075"),
            None,
            None,
        ),
        ("api.openai.com", "gpt-4.1") => (
            "https://developers.openai.com/api/docs/models/gpt-4.1",
            "2",
            "8",
            Some("0.5"),
            None,
            None,
        ),
        ("api.openai.com", "gpt-4o-mini") => (
            "https://developers.openai.com/api/docs/models/gpt-4o-mini",
            "0.15",
            "0.6",
            Some("0.075"),
            None,
            None,
        ),
        ("api.anthropic.com", model) => {
            let (i, o, r, w) = match model {
                "claude-sonnet-4-6" => ("3", "15", "0.30", "6"),
                "claude-opus-4-6" => ("5", "25", "0.50", "10"),
                "claude-haiku-4-5" | "claude-haiku-4-5-20251001" => ("1", "5", "0.10", "2"),
                _ => return None,
            };
            (
                "https://platform.claude.com/docs/en/about-claude/pricing",
                i,
                o,
                Some(r),
                Some(w),
                None,
            )
        }
        (
            "dashscope-intl.aliyuncs.com"
            | "ap-southeast-1.maas.qwencloudapi.com"
            | "maas.qwencloudapi.com",
            "qwen3.6-plus" | "qwen3.6-plus-2026-04-02",
        ) => (
            "https://www.alibabacloud.com/help/en/model-studio/qwen3-6-plus",
            "0.5",
            "3",
            Some("0.05"),
            Some("0.625"),
            Some((256001, "2", "6", Some("0.2"))),
        ),
        (
            "dashscope.aliyuncs.com" | "cn-beijing.maas.qianwenaiapi.com" | "maas.qianwenaiapi.com",
            "qwen3.6-plus" | "qwen3.6-plus-2026-04-02",
        ) => (
            "https://help.aliyun.com/zh/model-studio/qwen3-6-plus",
            "2",
            "12",
            Some("0.2"),
            Some("2.5"),
            Some((256001, "8", "48", Some("0.8"))),
        ),
        ("open.bigmodel.cn", "glm-5") => (
            "https://docs.bigmodel.cn/cn/guide/start/pricing",
            "4",
            "18",
            Some("1"),
            Some("0"),
            Some((32000, "6", "22", Some("1.5"))),
        ),
        ("open.bigmodel.cn", "glm-5.1") => (
            "https://docs.bigmodel.cn/cn/guide/start/pricing",
            "6",
            "24",
            Some("1.3"),
            Some("0"),
            Some((32000, "8", "28", Some("2"))),
        ),
        ("api.z.ai", "glm-5") => (
            "https://docs.z.ai/guides/overview/pricing",
            "1",
            "3.2",
            Some("0.2"),
            None,
            None,
        ),
        ("api.minimax.io", "MiniMax-M4") => (
            "https://platform.minimax.io/docs/guides/pricing-paygo",
            "0.8",
            "3.1",
            Some("0.05"),
            None,
            None,
        ),
        _ => return None,
    };
    let currency = match host {
        "open.bigmodel.cn"
        | "dashscope.aliyuncs.com"
        | "cn-beijing.maas.qianwenaiapi.com"
        | "maas.qianwenaiapi.com" => "CNY",
        _ => "USD",
    };
    let mut rates = vec![];
    for (meter, amount) in [
        ("input_tokens", Some(input)),
        ("output_tokens", Some(output)),
        ("cached_input_tokens", read),
        ("cache_write_input_tokens", write),
    ] {
        if let Some(a) = amount {
            rates.push(json!({"meter":meter,"amount":a,"currency":currency,"per_units":1000000}));
        }
    }
    let tier_write = if id.starts_with("qwen3.6-plus") {
        Some(if currency == "CNY" { "10" } else { "2.5" })
    } else {
        None
    };
    let tiers=long.map(|(start,i,o,c)|json!({"min_prompt_tokens":start,"prompt":i,"completion":o,"input_cache_read":c,"input_cache_write":tier_write})).into_iter().collect::<Vec<_>>();
    let mut rules = json!({"source":source,"snapshot_date":"2026-12-16","model":id,"write_ceiling":write.is_some() && host=="api.anthropic.com","tiers":tiers});
    if host == "generativelanguage.googleapis.com" && id.ends_with("-flash") {
        // The introductory Standard rate ends after December 31, 2026.
        // Later reads must resolve the current document again.
        let until = "2027-01-01T00:00:00Z";
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        if now >= super::parse_iso_utc_date_to_epoch(until)? as u64 {
            return None;
        }
        rules["next_rate_change_at"] = json!(until);
    }
    Some(json!({"rates":rates,"source_rules":rules}))
}

// Only normalize the working copy. The source snapshot retains the exact
// decimal. One nano per million tokens is 10^-15 currency units per token.
fn ceil_router_token(value: &mut Value) -> Option<bool> {
    let raw = value.as_str()?;
    let Some((whole, fraction)) = raw.split_once('.') else {
        return Some(false);
    };
    if fraction.len() <= 15 {
        return Some(false);
    }
    if raw.len() > 64 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let extra = fraction.as_bytes()[15..].iter().any(|&b| b != b'0');
    let n = decimal_amount_to_nanos_per_1m(&format!("{whole}.{}", &fraction[..15]), 1)?
        .checked_add(i64::from(extra))?;
    *value = json!(format!(
        "{}.{:015}",
        n / 1_000_000_000_000_000,
        n % 1_000_000_000_000_000
    ));
    Some(extra)
}

pub(super) fn reference(doc: &Value, id: &str) -> Option<Value> {
    let id = id.strip_prefix("models/").unwrap_or(id);
    let canonical = match id {
        "claude-sonnet-4-6" => "anthropic/claude-sonnet-4.6",
        "claude-opus-4-6" => "anthropic/claude-opus-4.6",
        "claude-haiku-4-5" | "claude-haiku-4-5-20251001" => "anthropic/claude-haiku-4.5",
        _ => id,
    };
    let mut matches = doc["prices"].as_array()?.iter().filter(|m| {
        m["model"].as_str().is_some_and(|name| {
            name.eq_ignore_ascii_case(canonical)
                || (!canonical.contains('/')
                    && name
                        .split_once('/')
                        .is_some_and(|(_, s)| s.eq_ignore_ascii_case(canonical)))
        })
    });
    let mut price = matches.next()?.clone();
    if matches.next().is_some() || canonical.ends_with(":batch") || canonical.ends_with(":free") {
        return None;
    }
    let mut tiers = price["source_rules"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if tiers.iter().any(|tier| {
        tier.get("request").is_some_and(|amount| {
            amount
                .as_str()
                .and_then(|s| decimal_amount_to_nanos_per_1m(s, 1))
                != Some(0)
        })
    }) || price["unsupported_dimensions"]
        .as_array()
        .is_some_and(|dims| {
            dims.iter()
                .any(|d| d == "invalid_pricing_override" || d == "request")
        })
    {
        return None;
    }
    let mut rounded = false;
    for tier in &mut tiers {
        for key in [
            "prompt",
            "completion",
            "input_cache_read",
            "input_cache_write",
            "input_cache_write_1h",
        ] {
            if let Some(amount) = tier.get_mut(key).filter(|v| !v.is_null()) {
                rounded |= ceil_router_token(amount)?;
            }
        }
    }
    let mut hourly = None;
    for r in price["rates"].as_array_mut()? {
        if r["unit"] == "token" && r["per_units"] == 1 {
            rounded |= ceil_router_token(&mut r["amount"])?;
        }
        if r["meter"] == "requests"
            && decimal_amount_to_nanos_per_1m(r["amount"].as_str()?, 1)? != 0
        {
            return None;
        }
        if r["meter"] == "cache_write_tokens" {
            if r["condition"] == "1h" {
                hourly = Some(r["amount"].clone());
            }
            r["meter"] = json!("cache_write_input_tokens");
        }
    }
    if let Some(amount) = &hourly {
        price["rates"].as_array_mut()?.push(json!({"meter":"cache_write_input_tokens","currency":"USD","amount":amount,"per_units":1}));
    }
    price["source_rules"] = json!({"source":doc["source"],"model":price["model"],"tiers":tiers,"nano_ceiling":rounded,"write_ceiling":hourly.is_some(),"observed_at_ms":doc["observed_at_ms"]});
    Some(price)
}

pub(super) fn parse(price: &Value, units: u64) -> Option<VerifiedProbeRates> {
    let mut rates = VerifiedProbeRates::from_official_price_entry(price)?;
    for item in price["source_rules"]["tiers"].as_array()? {
        let start = item["min_prompt_tokens"].as_u64().filter(|n| *n > 0)?;
        if item.get("utc_start").is_some()
            || item.get("utc_days").is_some()
            || item.get("utc_end").is_some()
        {
            return None;
        }
        let value = |key: &str| {
            decimal_amount_to_nanos_per_1m(item[key].as_str()?, units).map(|v| v.to_string())
        };
        let optional = |key: &str, base: &str| {
            if item[key].is_null() {
                Some(rates.rate_snapshot[base].as_i64().map(|n| n.to_string()))
            } else {
                value(key).map(Some)
            }
        };
        rates.context_tiers.push(niu_storage::ContextPriceTier {
            minimum_input_tokens: start.to_string(),
            prompt_rate: value("prompt")?,
            completion_rate: value("completion")?,
            cached_prompt_rate: optional("input_cache_read", "cached_prompt_rate_per_1m_nanos")?,
            cache_write_prompt_rate: optional(
                if item.get("input_cache_write_1h").is_some() {
                    "input_cache_write_1h"
                } else {
                    "input_cache_write"
                },
                "cache_write_prompt_rate_per_1m_nanos",
            )?,
            reasoning_completion_rate: None,
        });
    }
    rates.rate_snapshot["context_tiers"] = json!(rates.context_tiers);
    Some(rates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qiniu_requires_complete_unconditional_bands() {
        let quote = json!({"unit_name":"token","unit_size":1000,"unit_price":"0.002"});
        let rule = |lo: i64, hi: i64| json!({"input_range":[lo,hi],"output_range":[0,-1],"input_item_type":"","output_item_type":"","details":{},"details_v2":{"input":quote,"output":quote}});
        let mut model = json!({"id":"example","private":false,"pricing_rules_v2":[rule(0,32000),rule(32000,-1)]});
        let price = qiniu_price(&model, 0).unwrap();
        assert_eq!(
            price["source_rules"]["tiers"][0]["min_prompt_tokens"],
            32001
        );
        assert_eq!(price["rates"][0]["currency"], "CNY");
        model["pricing_rules_v2"][1] = rule(32001, -1);
        assert!(qiniu_price(&model, 0).is_none());
        model["pricing_rules_v2"][1] = rule(32000, -1);
        model["pricing_rules_v2"][1]["details_v2"]["input_peak"] = quote;
        assert!(qiniu_price(&model, 0).is_none());
    }

    #[test]
    fn direct_quote_stays_in_its_region_and_band() {
        let model = "qwen3.6-plus";
        assert!(direct("maas.qianwenaiapi.com"));
        assert!(direct("cn-beijing.maas.qianwenaiapi.com"));
        assert!(direct("maas.qwencloudapi.com"));
        assert!(direct("ap-southeast-1.maas.qwencloudapi.com"));
        assert!(direct("ws-123.cn-beijing.maas.aliyuncs.com"));
        assert!(!direct("openrouter.ai"));
        let cn = parse(
            &reviewed("maas.qianwenaiapi.com", model).unwrap(),
            1_000_000,
        )
        .unwrap();
        assert_eq!(cn.currency, "CNY");
        assert_eq!(
            cn.context_tiers[0].cache_write_prompt_rate.as_deref(),
            Some("10000000000")
        );
        assert!(reviewed("dashscope-us.aliyuncs.com", model).is_none());
        let quote = reviewed("dashscope-intl.aliyuncs.com", model).unwrap();
        let price = parse(&quote, 1_000_000).unwrap();
        assert_eq!(price.prompt_rate_per_1m_nanos, 500_000_000);
        assert_eq!(price.context_tiers[0].minimum_input_tokens, "256001");
        assert_eq!(price.context_tiers[0].completion_rate, "6000000000");
    }

    #[test]
    fn per_token_ceiling_is_less_than_one_nano_per_million() {
        for (raw, result, changed) in [
            ("0.0000000833333333333333", "0.000000083333334", true),
            ("0.9999999999999999", "1.000000000000000", true),
            ("0.012345678901234000", "0.012345678901234", false),
        ] {
            let mut amount = json!(raw);
            assert_eq!(ceil_router_token(&mut amount), Some(changed));
            assert_eq!(amount, result);
        }
        assert_eq!(ceil_router_token(&mut json!("0.000000000000000x")), None);
    }

    #[test]
    fn exact_per_token_prices_and_ambiguous_names() {
        assert_eq!(
            decimal_amount_to_nanos_per_1m("0.00000050038", 1),
            Some(500_380_000)
        );
        let doc = json!({"prices":[{"model":"a/shared"},{"model":"b/shared"}]});
        assert!(reference(&doc, "shared").is_none());
        assert!(reference(&doc, "shared-preview").is_none());
    }
}
