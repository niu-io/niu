//! Public URLs are always read anonymously by a DNS-pinned client.
//! Only the fixed extraction endpoint receives the platform key.
use super::{AppState, Digest, Duration, HashSet, Quote, Rate, SOURCE, Sha256, Value, json};
use crate::providers::adapters;

type Outcome<T> = Result<T, &'static str>;

// Registered documentation landing pages can redirect, require a locale
// or serve a JS shell. Resolve only these exact aliases to official documents.
const DOCS: &[(&str, &str)] = &[
    (
        "openai",
        "https://developers.openai.com/api/docs/pricing.md",
    ),
    (
        "anthropic",
        "https://platform.claude.com/docs/en/about-claude/pricing.md",
    ),
    (
        "qwen",
        "https://help.aliyun.com/zh/model-studio/model-pricing",
    ),
    (
        "qwen-intl",
        "https://www.alibabacloud.com/help/en/model-studio/model-pricing",
    ),
    ("glm", "https://docs.bigmodel.cn/cn/guide/start/pricing.md"),
    (
        "volcengine",
        "https://docs.volcengine.com/docs/ark/model-pricing",
    ),
];
const ARK: &str = "https://docs.volcengine.com/docs/ark/model-pricing";

fn document_url(url: &str) -> &str {
    let original = url;
    let url = url.trim_end_matches('/');
    if matches!(
        url,
        "https://openai.com/api/pricing" | "https://developers.openai.com/api/docs/pricing"
    ) {
        return "https://developers.openai.com/api/docs/pricing.md";
    }
    if url == "https://platform.claude.com/docs/en/about-claude/pricing" {
        return "https://platform.claude.com/docs/en/about-claude/pricing.md";
    }
    if url == "https://docs.bigmodel.cn/cn/guide/start/pricing" {
        return "https://docs.bigmodel.cn/cn/guide/start/pricing.md";
    }
    if url == "https://docs.volcengine.com/docs/82379"
        || url == "https://www.volcengine.com/docs/82379/1544106"
    {
        return ARK;
    }
    DOCS.iter()
        .find(|(id, _)| adapters::find(id).is_some_and(|a| a.descriptor().price_source == url))
        .map_or(original, |(_, direct)| direct)
}

pub(super) fn options(provider: &str) -> (Vec<&'static str>, Value) {
    let mut docs = vec![];
    let mut suggested = Value::Null;
    for adapter in adapters::registry() {
        let d = adapter.descriptor();
        let url = d.price_source;
        let kind = if native("api", url).is_some() {
            "api"
        } else if native("doc", url).is_some() {
            docs.push(url);
            "doc"
        } else if matches!(d.id, "minimax" | "minimax-cn") {
            "doc"
        } else {
            continue;
        };
        if d.id == provider {
            suggested = json!({"kind":kind,"url":url})
        }
    }
    if matches!(provider, "google" | "gemini" | "google-ai-studio") {
        suggested = json!({"kind":"doc","url":SOURCE})
    }
    if let Some((_, url)) = DOCS.iter().find(|(id, _)| *id == provider) {
        suggested = json!({"kind":"doc","url":url});
    }
    (docs, suggested)
}

fn native(kind: &str, url: &str) -> Option<&'static str> {
    let id = adapters::registry()
        .iter()
        .map(|a| a.descriptor())
        .find(|d| d.price_source == url)?
        .id;
    match (kind, id) {
        ("api", "openrouter" | "babelark" | "fastrouter")
        | ("doc", "typesafe" | "deepseek" | "qiniu") => Some(id),
        _ => None,
    }
}

pub(super) fn needs_key(kind: &str, url: &str) -> bool {
    kind == "doc" && native(kind, url).is_none()
}

pub(super) async fn read(url: &str) -> Outcome<String> {
    let client = niu_upstream::client_for_public_endpoint(url, Duration::from_secs(18))
        .await
        .map_err(|_| "destination")?;
    // The price reader only supplies a fixed locale to this verified host.
    let request = if url == ARK {
        client.get(url).query(&[("lang", "zh")])
    } else {
        client.get(url)
    };
    let request = match native("doc", url) {
        Some("typesafe" | "deepseek") => request.header(reqwest::header::ACCEPT, "text/markdown"),
        _ => request,
    };
    super::bounded_read(request, 4_000_000)
        .await
        .ok_or("unreadable")
}

fn safe_label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 240 && !s.chars().any(char::is_control)
}

// Keep the published decimal and billing basis together. Token prices per
// individual token are scaled as strings so they fit the nanounit editor.
fn normalized(amount: &str, unit: &str, count: u64) -> Option<(String, String)> {
    let mut amount = adapters::decimal(&json!(amount))?;
    let basis = match (unit, count) {
        ("token" | "tokens", 1 | 1000 | 1000000) => {
            let shift = if count == 1 {
                6
            } else if count == 1000 {
                3
            } else {
                0
            };
            let (a, b) = amount.split_once('.').unwrap_or((&amount, ""));
            let padded = format!("{b:0<shift$}");
            let whole = format!("{a}{}", &padded[..shift]);
            let whole = whole.trim_start_matches('0');
            let fraction = padded[shift..].trim_end_matches('0');
            amount = if whole.is_empty() {
                "0".to_owned()
            } else {
                whole.to_owned()
            };
            if !fraction.is_empty() {
                amount.push('.');
                amount.push_str(fraction)
            }
            "1M tokens".to_owned()
        }
        (_, 0) => return None,
        (_, 1) => unit.to_owned(),
        _ => format!("{count} {unit}"),
    };
    (safe_label(&basis) && (amount == "0" || super::valid_amount(&amount)))
        .then_some((amount, basis))
}

fn catalog(
    prices: &[Value],
    url: &str,
    engine: &str,
    digest: &str,
    conditions: &Value,
) -> Outcome<Value> {
    if prices.is_empty() || prices.len() > 5000 {
        return Err("no_rates");
    }
    let mut result = json!({});
    for model in prices {
        let id = model["model"]
            .as_str()
            .filter(|s| safe_label(s))
            .ok_or("schema")?;
        if !result[id].is_null() {
            return Err("ambiguous");
        }
        let mut rates = vec![];
        let mut seen = HashSet::new();
        let mut currency = None;
        let mut parts = vec![];
        let mut incomplete = model["unsupported_dimensions"]
            .as_array()
            .is_some_and(|a| !a.is_empty());
        for item in model["rates"].as_array().ok_or("schema")? {
            let c = item["currency"]
                .as_str()
                .filter(|c| matches!(*c, "USD" | "CNY"))
                .ok_or("currency")?;
            if currency.replace(c).is_some_and(|old| old != c) {
                return Err("currency");
            }
            let meter = item["meter"]
                .as_str()
                .filter(|s| safe_label(s))
                .ok_or("schema")?;
            let meter = match meter {
                "input_tokens" => "input",
                "output_tokens" => "text_output",
                "cached_input_tokens" => "cache",
                other => other,
            };
            let tier = item["tier"].as_str().unwrap_or("Standard");
            let condition = item["condition"].as_str().unwrap_or_default();
            if !item["condition"].is_null() && !item["condition"].is_string() {
                return Err("schema");
            }
            let amount = adapters::decimal(&item["amount"]).ok_or("schema")?;
            let unit = item["unit"].as_str().ok_or("schema")?;
            let count = item["per_units"].as_u64().ok_or("schema")?;
            let Some((amount, unit)) = normalized(&amount, unit, count) else {
                incomplete = true;
                continue;
            };
            if !seen.insert((tier, meter, unit.clone(), condition)) {
                return Err("ambiguous");
            }
            rates.push(Rate {
                tier: tier.into(),
                meter: meter.into(),
                unit: unit.clone(),
                condition: condition.into(),
                amount: amount.clone(),
                paragraph: parts.len(),
            });
            if engine == "DOC" {
                parts.push(item["evidence"].as_str().ok_or("schema")?.to_owned());
            } else {
                parts.push(format!(
                    "{id} · {tier} · {meter} · {condition} · {c} {amount} / {unit}"
                ));
            }
        }
        if rates.is_empty() {
            continue;
        }
        if let Some(list) = conditions.as_array() {
            for term in list {
                if rates.iter().any(|r| term["id"] == r.condition)
                    && let Some(detail) = term["description"].as_str()
                {
                    parts.push(detail.into())
                }
            }
        }
        if !model["source_rules"].is_null() {
            incomplete = true;
            parts.push(model["source_rules"].to_string())
        }
        let q = Quote {
            model: id.into(),
            rates,
            images: vec![],
        };
        result[id] = json!({"source":url,"currency":currency,"digest":digest,"extractor":engine,"attempts":[],"paragraphs":parts,"quote":q,"incomplete":incomplete});
    }
    if result.as_object().is_none_or(|m| m.is_empty()) {
        return Err("no_rates");
    }
    Ok(result)
}

fn api(body: &str, url: &str, digest: &str) -> Outcome<Value> {
    let doc: Value = serde_json::from_str(body).map_err(|_| "schema")?;
    if doc.get("error").is_some() || doc["success"] == false {
        return Err("unreadable");
    }
    if doc.get("group_ratio").is_some()
        || doc["data"]
            .as_array()
            .is_some_and(|a| a.iter().any(|m| m.get("model_ratio").is_some()))
    {
        return Err("ratios");
    }
    if let Some(prices) = doc["prices"].as_array() {
        return catalog(prices, url, "API", digest, &doc["conditions"]);
    }
    let mut prices = vec![];
    for row in doc["data"].as_array().ok_or("schema")? {
        let mut rates = vec![];
        let is_lite = row["model_info"].is_object();
        let info = if is_lite {
            &row["model_info"]
        } else {
            &row["pricing"]
        };
        let id = if is_lite {
            &row["model_name"]
        } else {
            &row["id"]
        };
        let currency = info["currency"]
            .as_str()
            .or_else(|| doc["currency"].as_str())
            .ok_or("currency")?;
        let keys = if is_lite {
            [
                "input_cost_per_token",
                "output_cost_per_token",
                "cache_read_input_token_cost",
            ]
        } else {
            if info["unit"] != "token" && doc["unit"] != "token" {
                return Err("schema");
            }
            ["prompt", "completion", "input_cache_read"]
        };
        for (key, meter) in keys.into_iter().zip(["input", "text_output", "cache"]) {
            if !info[key].is_null() {
                rates.push(json!({"amount":info[key],"unit":"token","per_units":1,"currency":currency,"meter":meter}));
            }
        }
        if rates.is_empty() {
            return Err("no_rates");
        }
        prices.push(json!({"model":id,"rates":rates,"unsupported_dimensions":["review_source"]}));
    }
    catalog(&prices, url, "API", digest, &Value::Null)
}

pub(super) async fn refresh(
    state: &AppState,
    key: &str,
    client: &reqwest::Client,
    kind: &str,
    url: &str,
    quotes: &mut Value,
) -> Outcome<Vec<String>> {
    if !super::url_allowed(kind, url) {
        return Err("destination");
    }
    if needs_key(kind, url) && key.is_empty() {
        return Err("key");
    }
    if kind == "doc" && url.split('#').next() == Some(SOURCE) {
        return super::sync(state, key, client, url, quotes)
            .await
            .ok_or("unreadable");
    }
    let url = if kind == "doc" {
        document_url(url)
    } else {
        url
    };
    let body = read(url).await?;
    // Skip changing HTML scripts and whitespace when caching document extraction.
    let rows = if needs_key(kind, url) {
        Some(documents::rows(&body)?)
    } else {
        None
    };
    let content = rows.as_ref().map(|lines| lines.join("\n"));
    let digest = format!(
        "{:x}",
        Sha256::digest(
            format!("v2\n{kind}\n{url}\n{}", content.as_deref().unwrap_or(&body)).as_bytes()
        )
    );
    if quotes
        .as_object()
        .is_some_and(|q| !q.is_empty() && q.values().all(|v| v["digest"] == digest))
    {
        return Ok(vec![]);
    }
    let next = if let Some(id) = native(kind, url) {
        registered(id, kind, url, body, &digest)?
    } else if kind == "api" {
        api(&body, url, &digest)?
    } else {
        documents::extract(client, key, url, rows.ok_or("schema")?, &digest).await?
    };
    if next.to_string().len() > 8_000_000 {
        return Err("size");
    }
    state
        .store
        .upsert_official_pricing_snapshot(
            "provider-reference",
            url,
            &digest,
            1,
            None,
            "partial",
            &next,
        )
        .await
        .map_err(|_| "storage")?;
    *quotes = next;
    Ok(vec![])
}

mod documents;
mod tables;
fn registered(id: &str, kind: &str, url: &str, body: String, digest: &str) -> Outcome<Value> {
    let adapter = adapters::find(id).ok_or("schema")?;
    let doc = if kind == "api" {
        serde_json::from_str(&body).map_err(|_| "schema")?
    } else {
        Value::String(body)
    };
    let pricing = adapter.pricing(&doc);
    if pricing.prices.is_empty() {
        return Err(if !pricing.native_ratios.is_empty() {
            "ratios"
        } else {
            "no_rates"
        });
    }
    let normalized = serde_json::to_value(pricing).map_err(|_| "schema")?;
    catalog(
        normalized["prices"].as_array().ok_or("schema")?,
        url,
        id,
        digest,
        &normalized["conditions"],
    )
}

#[cfg(test)]
mod tests {
    use super::{ARK, document_url};

    #[test]
    fn only_recognized_public_pages_are_mapped_to_official_targets() {
        assert_eq!(document_url("https://www.volcengine.com/docs/82379"), ARK);
        assert_eq!(
            document_url("https://open.bigmodel.cn/pricing/"),
            "https://docs.bigmodel.cn/cn/guide/start/pricing.md"
        );
        let other = "https://www.volcengine.com.example.org/docs/82379";
        assert_eq!(document_url(other), other);
    }
}
