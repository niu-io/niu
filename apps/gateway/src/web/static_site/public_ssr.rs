//! Server-rendered crawler/agent-readable metadata and live 60-second cached
//! public catalog summaries for `/pricing` and `/models`.
//!
//! Browsers run the full interactive React Router SPA (cleaning `[data-niu-ssr]`
//! nodes cleanly before `hydrateRoot`), while `curl`, search engines, and AI
//! agents immediately receive accurate `<title>`, `<meta>`, JSON-LD, and live
//! pay-as-you-go rates without executing JavaScript.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use crate::state::AppState;

const CATALOG_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PublicSsrPage {
    Pricing,
    Models,
}

#[derive(Clone)]
struct CachedSnapshot {
    fetched_at: Instant,
    billing_mode: String,
    models: Vec<Value>,
}

#[derive(Clone)]
pub(super) struct PublicSsrService {
    dashboard_index: Arc<PathBuf>,
    cache: Arc<RwLock<Option<CachedSnapshot>>>,
}

impl PublicSsrService {
    pub(super) fn new(dashboard_index: impl Into<PathBuf>) -> Self {
        Self {
            dashboard_index: Arc::new(dashboard_index.into()),
            cache: Arc::new(RwLock::new(None)),
        }
    }

    async fn load_snapshot(&self, state: &AppState) -> (String, Vec<Value>) {
        let now = Instant::now();
        {
            let guard = self.cache.read().await;
            if let Some(cached) = guard.as_ref()
                && now.duration_since(cached.fetched_at) < CATALOG_CACHE_TTL
            {
                return (cached.billing_mode.clone(), cached.models.clone());
            }
        }
        match crate::web::routes::public_catalog_models_snapshot(state).await {
            Ok((billing_mode, models)) => {
                let mut guard = self.cache.write().await;
                *guard = Some(CachedSnapshot {
                    fetched_at: Instant::now(),
                    billing_mode: billing_mode.clone(),
                    models: models.clone(),
                });
                (billing_mode, models)
            }
            Err(error) => {
                tracing::debug!(
                    ?error,
                    "public SSR catalog snapshot unavailable; falling back"
                );
                let guard = self.cache.read().await;
                if let Some(cached) = guard.as_ref() {
                    (cached.billing_mode.clone(), cached.models.clone())
                } else {
                    ("currency".to_owned(), Vec::new())
                }
            }
        }
    }

    pub(super) async fn render(
        &self,
        state: &AppState,
        headers: &HeaderMap,
        page: PublicSsrPage,
    ) -> Response {
        let template = match tokio::fs::read_to_string(self.dashboard_index.as_ref()).await {
            Ok(html) => html,
            Err(_) => {
                return (StatusCode::NOT_FOUND, Html(include_str!("not-found.html")))
                    .into_response();
            }
        };
        let (billing_mode, models) = self.load_snapshot(state).await;
        let base_url = resolve_public_base_url(state, headers);
        let html =
            inject_public_page_ssr(&template, page, base_url.as_deref(), &billing_mode, &models);
        Html(html).into_response()
    }
}

pub(super) async fn serve_pricing(
    State(state): State<AppState>,
    headers: HeaderMap,
    ssr: PublicSsrService,
) -> Response {
    ssr.render(&state, &headers, PublicSsrPage::Pricing).await
}

pub(super) async fn serve_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    ssr: PublicSsrService,
) -> Response {
    ssr.render(&state, &headers, PublicSsrPage::Models).await
}

fn resolve_public_base_url(_state: &AppState, headers: &HeaderMap) -> Option<String> {
    if let Ok(configured) = std::env::var("NIU_AUTH_PUBLIC_ORIGIN") {
        let trimmed = configured.trim().trim_end_matches('/');
        if !trimmed.is_empty()
            && (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        {
            return Some(trimmed.to_owned());
        }
    }
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|v| matches!(*v, "http" | "https"));
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|h| {
            !h.is_empty()
                && h.len() <= 253
                && h.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')
                })
        })?;
    let scheme = proto.unwrap_or_else(|| {
        if host.starts_with("localhost") || host.starts_with("127.0.0.1") {
            "http"
        } else {
            "https"
        }
    });
    Some(format!("{scheme}://{host}"))
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn safe_json_ld(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "{}".to_owned())
        .replace("</", "<\\/")
        .replace("<!--", "<\\!--")
}

fn currency_symbol(currency: &str) -> &'static str {
    match currency {
        "CNY" => "¥",
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        _ => "",
    }
}

fn format_compact_tokens(tokens: Option<u64>) -> String {
    match tokens {
        Some(n) if n >= 1_000_000 => {
            let m = n as f64 / 1_000_000.0;
            if (m.fract()).abs() < 0.05 {
                format!("{:.0}M", m)
            } else {
                format!("{:.1}M", m)
            }
        }
        Some(n) if n >= 1_000 => {
            let k = n as f64 / 1_000.0;
            if (k.fract()).abs() < 0.05 {
                format!("{:.0}K", k)
            } else {
                format!("{:.1}K", k)
            }
        }
        Some(n) => n.to_string(),
        None => "—".to_owned(),
    }
}

fn format_rate_per_million(price: Option<&Value>, decimal_key: &str) -> String {
    let Some(price) = price else {
        return "—".to_owned();
    };
    let currency = price
        .get("currency")
        .and_then(Value::as_str)
        .unwrap_or("USD");
    let Some(decimal) = price.get(decimal_key).and_then(Value::as_str) else {
        return "—".to_owned();
    };
    let trimmed = if decimal.contains('.') {
        decimal.trim_end_matches('0').trim_end_matches('.')
    } else {
        decimal
    };
    let sym = currency_symbol(currency);
    if sym.is_empty() {
        format!("{trimmed} {currency}")
    } else {
        format!("{sym}{trimmed}")
    }
}

fn summarize_capabilities(model: &Value) -> String {
    let caps = &model["capabilities"];
    let mut tags = Vec::new();
    if caps["chat_completions"].as_bool() == Some(true) {
        tags.push("Chat");
    }
    if caps["responses"].as_bool() == Some(true) {
        tags.push("Responses");
    }
    if caps["messages"].as_bool() == Some(true) {
        tags.push("Messages");
    }
    if caps["generate_content"].as_bool() == Some(true) {
        tags.push("GenerateContent");
    }
    if caps["image_generation"].as_bool() == Some(true) {
        tags.push("Images");
    }
    if caps["embeddings"].as_bool() == Some(true) {
        tags.push("Embeddings");
    }
    if caps["video"].as_bool() == Some(true) {
        tags.push("Video");
    }
    if caps["reasoning"].as_bool() == Some(true) {
        tags.push("Reasoning");
    }
    if caps["tool_calls"].as_bool() == Some(true) || caps["messages_tools"].as_bool() == Some(true)
    {
        tags.push("Tools");
    }
    if caps["structured_output"].as_bool() == Some(true) {
        tags.push("Structured Output");
    }
    if caps["input_modalities"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("image")))
    {
        tags.push("Vision");
    }
    if tags.is_empty() {
        "—".to_owned()
    } else {
        tags.join(", ")
    }
}

fn primary_currency(models: &[Value]) -> Option<&str> {
    models.iter().find_map(|m| {
        m.pointer("/customer_pricing/currency")
            .or_else(|| m.pointer("/pricing/currency"))
            .and_then(Value::as_str)
    })
}

pub(super) fn inject_public_page_ssr(
    template: &str,
    page: PublicSsrPage,
    base_url: Option<&str>,
    billing_mode: &str,
    models: &[Value],
) -> String {
    let currency = primary_currency(models);
    let currency_label = match currency {
        Some(code) => {
            let sym = currency_symbol(code);
            if sym.is_empty() {
                code.to_owned()
            } else {
                format!("{code} ({sym})")
            }
        }
        None if billing_mode == "credits" => "Credits".to_owned(),
        None => "Pay-as-you-go".to_owned(),
    };
    let (title, description, path, heading, intro) = match page {
        PublicSsrPage::Pricing => (
            "Pricing — Niu | Transparent Pay-As-You-Go AI Model Rates",
            format!(
                "Live pay-as-you-go API pricing for {} callable AI models on Niu ({currency_label}). Zero platform subscription fee. One API key for Chat Completions, Responses, Messages, SDKs, and hosted MCP (/mcp).",
                models.len()
            ),
            "/pricing",
            "Niu API Pricing",
            format!(
                "Transparent pay-as-you-go rates from the live Niu catalog ({} callable models, billing currency: {currency_label}). Zero monthly platform fee. One workspace key works across /v1/chat/completions, /v1/responses, /v1/messages, SDKs (@niu-io/sdk), and zero-install hosted MCP (/mcp). Rates are per 1M tokens.",
                models.len()
            ),
        ),
        PublicSsrPage::Models => (
            "Models — Niu | Unified Multi-Protocol AI Model Catalog",
            format!(
                "Explore {} callable AI models on Niu across OpenAI Chat Completions, Responses, Anthropic Messages, Vision, Reasoning, and Video APIs with live {currency_label} pricing.",
                models.len()
            ),
            "/models",
            "Niu Model Catalog",
            format!(
                "Live directory of {} callable AI models on Niu ({currency_label}). Machine-readable catalog: GET /catalog/v1/models and GET /v1/models.",
                models.len()
            ),
        ),
    };

    let canonical = base_url.map(|base| format!("{base}{path}"));
    let offers: Vec<Value> = models
        .iter()
        .take(100)
        .map(|model| {
            let id = model["id"].as_str().unwrap_or_default();
            let name = model["name"].as_str().unwrap_or(id);
            let mut item = json!({
                "@type": "Offer",
                "name": name,
                "sku": id,
            });
            if let Some(cp) = model.get("customer_pricing").filter(|v| v.is_object()) {
                if let Some(curr) = cp.get("currency").and_then(Value::as_str) {
                    item["priceCurrency"] = json!(curr);
                }
                if let Some(prompt) = cp.get("prompt_per_million").and_then(Value::as_str) {
                    item["price"] = json!(prompt);
                }
            }
            item
        })
        .collect();
    let json_ld = json!({
        "@context": "https://schema.org",
        "@type": "WebPage",
        "name": title,
        "description": description,
        "url": canonical,
        "mainEntity": {
            "@type": "OfferCatalog",
            "name": heading,
            "numberOfItems": models.len(),
            "itemListElement": offers,
        }
    });

    let mut head_injection = String::new();
    let _ = write!(
        head_injection,
        "<meta name=\"description\" content=\"{}\" data-niu-ssr=\"1\"/>\
         <meta property=\"og:title\" content=\"{}\" data-niu-ssr=\"1\"/>\
         <meta property=\"og:description\" content=\"{}\" data-niu-ssr=\"1\"/>\
         <meta property=\"og:type\" content=\"website\" data-niu-ssr=\"1\"/>",
        escape_html(&description),
        escape_html(title),
        escape_html(&description),
    );
    if let Some(url) = &canonical {
        let _ = write!(
            head_injection,
            "<link rel=\"canonical\" href=\"{}\" data-niu-ssr=\"1\"/>",
            escape_html(url)
        );
    }
    let _ = write!(
        head_injection,
        "<script type=\"application/ld+json\" data-niu-ssr=\"1\">{}</script>",
        safe_json_ld(&json_ld)
    );

    let mut summary = String::new();
    let _ = write!(
        summary,
        "<section data-niu-ssr=\"summary\" aria-label=\"{}\"><h1>{}</h1><p>{}</p>",
        escape_html(heading),
        escape_html(heading),
        escape_html(&intro),
    );
    if !models.is_empty() {
        summary.push_str(
            "<table><thead><tr>\
             <th>Model</th><th>Model ID</th><th>Capabilities</th>\
             <th>Context</th><th>Max Output</th>\
             <th>Input / 1M</th><th>Cache Read / 1M</th><th>Output / 1M</th>\
             </tr></thead><tbody>",
        );
        for model in models {
            let id = model["id"].as_str().unwrap_or_default();
            let name = model["name"].as_str().unwrap_or(id);
            let caps = summarize_capabilities(model);
            let ctx = format_compact_tokens(model["context_length"].as_u64());
            let max_out = format_compact_tokens(model["max_output_tokens"].as_u64());
            let cp = model.get("customer_pricing").filter(|v| v.is_object());
            let input_rate = format_rate_per_million(cp, "prompt_per_million");
            let cache_rate = format_rate_per_million(cp, "cached_prompt_per_million");
            let output_rate = format_rate_per_million(cp, "completion_per_million");
            let _ = write!(
                summary,
                "<tr><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(name),
                escape_html(id),
                escape_html(&caps),
                escape_html(&ctx),
                escape_html(&max_out),
                escape_html(&input_rate),
                escape_html(&cache_rate),
                escape_html(&output_rate),
            );
        }
        summary.push_str("</tbody></table>");
    }
    summary.push_str(
        "</section><script data-niu-ssr=\"1\">document.querySelectorAll('[data-niu-ssr=\"summary\"]').forEach(function(n){n.remove();});</script>",
    );

    let mut html = if template.contains("<title>Niu</title>") {
        template.replacen(
            "<title>Niu</title>",
            &format!("<title>{}</title>", escape_html(title)),
            1,
        )
    } else {
        template.to_owned()
    };

    if let Some(pos) = html.find("</head>") {
        html.insert_str(pos, &head_injection);
    }
    if let Some(pos) = html.find("<script>window.__reactRouterContext") {
        html.insert_str(pos, &summary);
    } else if let Some(pos) = html.rfind("</body>") {
        html.insert_str(pos, &summary);
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injects_title_meta_json_ld_and_escaped_pricing_table_for_crawlers() {
        let template = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"UTF-8\"/><title>Niu</title></head><body><main class=\"route-loading\"></main><script>window.__reactRouterContext = {};</script></body></html>";
        let models = vec![json!({
            "id": "qwen/qwen3.8-flash",
            "name": "Qwen3.8 Flash <script>alert(1)</script>",
            "context_length": 1_000_000,
            "max_output_tokens": 131_072,
            "capabilities": {
                "chat_completions": true,
                "responses": true,
                "messages": true,
                "reasoning": true,
                "tool_calls": true,
                "input_modalities": ["text", "image"]
            },
            "customer_pricing": {
                "currency": "CNY",
                "prompt_per_million": "1.155000000",
                "cached_prompt_per_million": "0.123200000",
                "completion_per_million": "3.619000000"
            }
        })];

        let rendered = inject_public_page_ssr(
            template,
            PublicSsrPage::Pricing,
            Some("https://niu.io"),
            "currency",
            &models,
        );
        assert!(
            rendered.contains(
                "<title>Pricing — Niu | Transparent Pay-As-You-Go AI Model Rates</title>"
            )
        );
        assert!(rendered.contains(
            "<link rel=\"canonical\" href=\"https://niu.io/pricing\" data-niu-ssr=\"1\"/>"
        ));
        assert!(rendered.contains("application/ld+json"));
        assert!(rendered.contains("qwen/qwen3.8-flash"));
        assert!(rendered.contains("¥1.155"));
        assert!(rendered.contains("¥0.1232"));
        assert!(rendered.contains("¥3.619"));
        assert!(rendered.contains("1M"));
        assert!(rendered.contains("131.1K"));
        assert!(rendered.contains("Reasoning"));
        assert!(rendered.contains("Vision"));
        assert!(!rendered.contains("<script>alert(1)</script>"));
        assert!(rendered.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

        let models_page = inject_public_page_ssr(
            template,
            PublicSsrPage::Models,
            Some("https://niu.io"),
            "currency",
            &models,
        );
        assert!(
            models_page
                .contains("<title>Models — Niu | Unified Multi-Protocol AI Model Catalog</title>")
        );
        assert!(models_page.contains("<h1>Niu Model Catalog</h1>"));
    }

    #[test]
    fn renders_native_gemini_capabilities_and_max_output_without_claiming_chat() {
        let template = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"UTF-8\"/><title>Niu</title></head><body><main class=\"route-loading\"></main><script>window.__reactRouterContext = {};</script></body></html>";
        let gemini = json!({
            "id": "google/gemini-4-neon",
            "name": "google/gemini-4-neon",
            "context_length": 1_048_576,
            "max_output_tokens": 65_536,
            "generation_capabilities": {
                "chat": false,
                "image": false,
                "video": false
            },
            "capabilities": {
                "chat_completions": false,
                "streaming": false,
                "generate_content": true,
                "generate_content_streaming": true,
                "tool_calls": true,
                "streaming_tool_calls": true,
                "structured_output": true,
                "input_modalities": ["text"]
            },
            "customer_pricing": {
                "currency": "USD",
                "prompt_per_million": "3",
                "cached_prompt_per_million": "0.15",
                "completion_per_million": "15"
            }
        });
        assert_eq!(
            summarize_capabilities(&gemini),
            "GenerateContent, Tools, Structured Output"
        );

        let rendered = inject_public_page_ssr(
            template,
            PublicSsrPage::Models,
            Some("https://staging.niu.io"),
            "currency",
            &[gemini],
        );
        assert!(rendered.contains("<td>GenerateContent, Tools, Structured Output</td>"));
        assert!(rendered.contains("<td>65.5K</td>"));
        assert!(!rendered.contains("<td>Chat"));

        let opted_out = json!({
            "capabilities": {
                "chat_completions": false,
                "generate_content": true,
                "tool_calls": false,
                "structured_output": false,
                "input_modalities": ["text"]
            }
        });
        assert_eq!(summarize_capabilities(&opted_out), "GenerateContent");
    }
}
