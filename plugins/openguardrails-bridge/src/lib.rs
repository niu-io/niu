//! Thin external bridge plugin connecting Niu's unified `FilterHook` and
//! `ShadowObserver` contracts to an independently hosted OpenGuardrails
//! instance (`POST /api/guardrails/evaluate`).
//!
//! No OpenGuardrails runtime, SQLite store, Ngila client, MCP gateway, Edge CA,
//! or Sandbox dependency is embedded in Niu.
//!
//! Mapping invariants (see `docs/architecture/filter-observer-pipeline-rfc.md` §6):
//! - Default `mode` is `"shadow"` (async drop-on-full, zero TTFT impact).
//! - `apply_to` only covers `input` (`pre_dispatch`) and opt-in `output` (`post_response`).
//! - `detect_only` -> `FilterDecision::Observe`
//! - `redact` (+ optional `restore`) -> `FilterDecision::Redact` with byte-range edits
//!   and stateless `restore_map`
//! - `hard_block` -> `FilterDecision::Deny` (mapped to native protocol error by Niu)
//! - `soft_block` -> honest structured `FilterDecision::Deny` (`policy_soft_block`),
//!   NEVER spoofed as an `[OpenGuardrails] ...` assistant message
//! - `ask` -> unsupported on gateway pass-through (mapped to `Observe` in shadow
//!   mode or `Deny` in strict filter mode; never blocks HTTP threads waiting on humans)

use niu_plugin_api::{
    BoundFilterDecision, ExtensionCapability, ExtensionContext, ExtensionError, ExtensionFuture,
    ExtensionManifest, FailureMode, FilterDecision, FilterHook, FilterInput, FilterStage,
    NiuExtension, PLUGIN_API_VERSION, RedactEdit, ShadowEvent, ShadowObserver, ShadowStage,
    StreamUse,
};
use niu_upstream::cooldown::{Admission, CooldownTable, FailureClass};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

pub const PLUGIN_ID: &str = "openguardrails-bridge";
pub const PROCESSING_REVISION: &str = "niu-ogr-bridge-v1";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BridgeMode {
    #[default]
    Shadow,
    Filter,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeConfig {
    #[serde(default)]
    pub mode: BridgeMode,
    pub endpoint: String,
    #[serde(default)]
    pub unix_socket: Option<String>,
    pub api_key_env: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_max_bytes")]
    pub max_request_bytes: usize,
    #[serde(default = "default_max_bytes")]
    pub max_response_bytes: usize,
    #[serde(default)]
    pub failure_mode: Option<FailureMode>,
}

fn default_timeout_ms() -> u64 {
    250
}
fn default_max_concurrency() -> usize {
    16
}
fn default_max_bytes() -> usize {
    256 * 1024
}

impl BridgeConfig {
    pub fn validate(&self) -> Result<(), String> {
        let parsed = url::Url::parse(&self.endpoint).map_err(|_| "invalid bridge endpoint URL")?;
        let host = parsed.host_str().ok_or("bridge endpoint missing host")?;
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        let ok_scheme = parsed.scheme() == "https"
            || (parsed.scheme() == "http" && (loopback || self.unix_socket.is_some()));
        if !ok_scheme {
            return Err("bridge endpoint must use https, loopback http, or a Unix socket".into());
        }
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err("bridge endpoint must not contain userinfo, query, or fragment".into());
        }
        if !(10..=30_000).contains(&self.timeout_ms)
            || !(1..=128).contains(&self.max_concurrency)
            || !(1024..=4 * 1024 * 1024).contains(&self.max_request_bytes)
            || !(1024..=4 * 1024 * 1024).contains(&self.max_response_bytes)
        {
            return Err("bridge limits out of safe bounds".into());
        }
        Ok(())
    }

    pub fn fingerprint(&self) -> String {
        let bytes = serde_json::to_vec(&(PROCESSING_REVISION, self))
            .unwrap_or_else(|_| PROCESSING_REVISION.as_bytes().to_vec());
        let digest = Sha256::digest(bytes);
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        hex
    }
}

#[derive(Debug, Default)]
pub struct BridgeMetrics {
    pub requests: AtomicU64,
    pub errors: AtomicU64,
    pub circuit_open_skips: AtomicU64,
    pub shadow_dropped: AtomicU64,
}

#[derive(Debug, Deserialize)]
pub struct EvaluateResponse {
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    decision: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    updated_content: Option<String>,
    #[serde(default)]
    restore: BTreeMap<String, String>,
    #[serde(default)]
    categories: Vec<String>,
}

pub struct OpenGuardrailsBridge {
    manifest: ExtensionManifest,
    config: BridgeConfig,
    http: reqwest::Client,
    slots: Arc<Semaphore>,
    circuit: Arc<CooldownTable>,
    metrics: Arc<BridgeMetrics>,
}

impl OpenGuardrailsBridge {
    pub fn new(config: BridgeConfig) -> Result<Self, String> {
        config.validate()?;
        let mut builder = reqwest::Client::builder()
            .timeout(Duration::from_millis(config.timeout_ms))
            // Never follow redirects carrying bearer credentials across origins.
            .redirect(reqwest::redirect::Policy::none());
        #[cfg(unix)]
        if let Some(sock) = config.unix_socket.as_deref() {
            builder = builder.unix_socket(sock);
        }
        let http = builder
            .build()
            .map_err(|_| "failed to construct bridge HTTP client".to_owned())?;
        let failure_mode = config.failure_mode.unwrap_or(FailureMode::FailOpen);
        Ok(Self {
            manifest: ExtensionManifest {
                id: PLUGIN_ID.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                api_version: PLUGIN_API_VERSION.into(),
                capabilities: vec![ExtensionCapability::Policy],
                deadline_ms: config.timeout_ms.min(30_000) as u32,
                failure_mode,
            },
            slots: Arc::new(Semaphore::new(config.max_concurrency)),
            config,
            http,
            circuit: Arc::new(CooldownTable::new(true)),
            metrics: Arc::new(BridgeMetrics::default()),
        })
    }

    pub fn metrics(&self) -> &Arc<BridgeMetrics> {
        &self.metrics
    }

    pub fn fingerprint(&self) -> String {
        self.config.fingerprint()
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn extract_primary_text(content: &Value) -> Option<(String, String)> {
        if let Some(s) = content.as_str() {
            return Some((String::new(), s.to_owned()));
        }
        // Prefer last user message for OpenAI Chat payloads, else top-level input string.
        if let Some(messages) = content.get("messages").and_then(Value::as_array) {
            for (idx, msg) in messages.iter().enumerate().rev() {
                if msg.get("role").and_then(Value::as_str) == Some("user")
                    && let Some(text) = msg.get("content").and_then(Value::as_str)
                {
                    return Some((format!("/messages/{idx}/content"), text.to_owned()));
                }
            }
        }
        if let Some(s) = content.get("input").and_then(Value::as_str) {
            return Some(("/input".into(), s.to_owned()));
        }
        None
    }

    async fn call_evaluate(
        &self,
        apply_to: &str,
        text: &str,
    ) -> Result<EvaluateResponse, &'static str> {
        let now = Self::now_ms();
        let probe_token = match self.circuit.check_or_claim_probe(PLUGIN_ID, None, now) {
            Admission::Allowed => None,
            Admission::Probe { token } => Some(token),
            Admission::Blocked { .. } => {
                self.metrics.circuit_open_skips.fetch_add(1, Relaxed);
                return Err("circuit_open");
            }
        };
        let Ok(_permit) = self.slots.try_acquire() else {
            if let Some(t) = probe_token {
                self.circuit.release_probe(PLUGIN_ID, None, t);
            }
            return Err("capacity_exhausted");
        };
        let payload = json!({
            "apply_to": apply_to,
            "content": text,
        });
        let encoded = match serde_json::to_vec(&payload) {
            Ok(b) if b.len() <= self.config.max_request_bytes => b,
            _ => {
                if let Some(t) = probe_token {
                    self.circuit.release_probe(PLUGIN_ID, None, t);
                }
                return Err("request_limit");
            }
        };
        self.metrics.requests.fetch_add(1, Relaxed);
        let mut req = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "application/json")
            .body(encoded);
        if let Some(env_name) = self.config.api_key_env.as_deref()
            && let Ok(token) = std::env::var(env_name)
            && !token.trim().is_empty()
        {
            req = req.bearer_auth(token);
        }
        let result = req.send().await;
        let mut resp = match result {
            Ok(r) => r,
            Err(_) => {
                self.metrics.errors.fetch_add(1, Relaxed);
                self.circuit.record_failure(
                    PLUGIN_ID,
                    None,
                    FailureClass::Transient,
                    None,
                    probe_token,
                    Self::now_ms(),
                );
                return Err("transport_failure");
            }
        };
        if !resp.status().is_success() {
            self.metrics.errors.fetch_add(1, Relaxed);
            let hint_ms = resp
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .map(|s| s.saturating_mul(1_000));
            let class = if resp.status().as_u16() == 429 {
                FailureClass::RateLimited
            } else {
                FailureClass::Transient
            };
            self.circuit.record_failure(
                PLUGIN_ID,
                None,
                class,
                hint_ms,
                probe_token,
                Self::now_ms(),
            );
            return Err("service_failure");
        }
        let mut buf = Vec::new();
        while let Ok(Some(chunk)) = resp.chunk().await {
            if buf.len().saturating_add(chunk.len()) > self.config.max_response_bytes {
                if let Some(t) = probe_token {
                    self.circuit.release_probe(PLUGIN_ID, None, t);
                }
                return Err("response_limit");
            }
            buf.extend_from_slice(&chunk);
        }
        let parsed: EvaluateResponse = serde_json::from_slice(&buf).map_err(|_| {
            self.metrics.errors.fetch_add(1, Relaxed);
            if let Some(t) = probe_token {
                self.circuit.release_probe(PLUGIN_ID, None, t);
            }
            "invalid_response"
        })?;
        self.circuit.clear(PLUGIN_ID, None);
        Ok(parsed)
    }

    pub fn map_decision(
        mode: BridgeMode,
        resp: EvaluateResponse,
        pointer: &str,
        original_text: &str,
    ) -> FilterDecision {
        let verdict = resp
            .action
            .as_deref()
            .or(resp.decision.as_deref())
            .unwrap_or("allow")
            .to_ascii_lowercase();
        let safe_reason = resp
            .reason
            .unwrap_or_else(|| "Policy rejected request content.".into())
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect::<String>();

        match verdict.as_str() {
            "allow" | "" => FilterDecision::Allow {
                reason_code: "ogr_allow".into(),
            },
            "detect_only" | "observe" => FilterDecision::Observe {
                reason_code: "ogr_detect_only".into(),
                categories: resp.categories,
            },
            "redact" => {
                if mode == BridgeMode::Shadow {
                    return FilterDecision::Observe {
                        reason_code: "ogr_shadow_redact".into(),
                        categories: resp.categories,
                    };
                }
                if let Some(updated) = resp.updated_content
                    && updated != original_text
                {
                    FilterDecision::Redact {
                        reason_code: "ogr_redacted".into(),
                        categories: resp.categories,
                        edits: vec![RedactEdit {
                            json_pointer: pointer.to_owned(),
                            start_byte: 0,
                            end_byte: original_text.len(),
                            replacement: updated,
                        }],
                        restore_map: resp.restore,
                    }
                } else {
                    FilterDecision::Allow {
                        reason_code: "ogr_redact_noop".into(),
                    }
                }
            }
            "hard_block" => {
                if mode == BridgeMode::Shadow {
                    FilterDecision::Observe {
                        reason_code: "ogr_shadow_hard_block".into(),
                        categories: resp.categories,
                    }
                } else {
                    FilterDecision::Deny {
                        reason_code: "ogr_hard_block".into(),
                        message: safe_reason,
                    }
                }
            }
            "soft_block" => {
                // Never forge an `[OpenGuardrails] ...` assistant message in Niu.
                if mode == BridgeMode::Shadow {
                    FilterDecision::Observe {
                        reason_code: "ogr_shadow_soft_block".into(),
                        categories: resp.categories,
                    }
                } else {
                    FilterDecision::Deny {
                        reason_code: "policy_soft_block".into(),
                        message: safe_reason,
                    }
                }
            }
            "ask" => {
                // Gateway pass-through never blocks HTTP threads waiting on human approval tickets.
                if mode == BridgeMode::Shadow {
                    FilterDecision::Observe {
                        reason_code: "ogr_shadow_ask_unsupported".into(),
                        categories: resp.categories,
                    }
                } else {
                    FilterDecision::Deny {
                        reason_code: "ogr_ask_unsupported".into(),
                        message: "Interactive approval ('ask') is not supported on the gateway pass-through path.".into(),
                    }
                }
            }
            _ => FilterDecision::Observe {
                reason_code: "ogr_unknown_verdict".into(),
                categories: resp.categories,
            },
        }
    }
}

impl NiuExtension for OpenGuardrailsBridge {
    fn manifest(&self) -> &ExtensionManifest {
        &self.manifest
    }
}

impl FilterHook for OpenGuardrailsBridge {
    fn stream_use(&self) -> StreamUse {
        StreamUse::None
    }

    fn evaluate_filter<'a>(
        &'a self,
        input: FilterInput,
        _ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, BoundFilterDecision> {
        let apply_to = match input.stage {
            FilterStage::PreDispatch => "input",
            FilterStage::PostResponse => "output",
        };
        Box::pin(async move {
            let Some((pointer, text)) = input.content.as_ref().and_then(Self::extract_primary_text)
            else {
                return Ok(BoundFilterDecision {
                    binding: input.binding,
                    decision: FilterDecision::Allow {
                        reason_code: "ogr_no_text".into(),
                    },
                });
            };
            match self.call_evaluate(apply_to, &text).await {
                Ok(resp) => Ok(BoundFilterDecision {
                    binding: input.binding,
                    decision: Self::map_decision(self.config.mode, resp, &pointer, &text),
                }),
                Err(code) => Err(ExtensionError::Rejected {
                    code: format!("ogr_bridge_{code}"),
                    retryable: matches!(
                        code,
                        "transport_failure"
                            | "service_failure"
                            | "capacity_exhausted"
                            | "circuit_open"
                    ),
                }),
            }
        })
    }
}

impl ShadowObserver for OpenGuardrailsBridge {
    fn observe<'a>(
        &'a self,
        event: ShadowEvent,
        _ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, ()> {
        let apply_to = match event.stage {
            ShadowStage::PreDispatch => "input",
            ShadowStage::PostResponse => "output",
        };
        Box::pin(async move {
            if let Some((_, text)) = event.payload.as_ref().and_then(Self::extract_primary_text) {
                let _ = self.call_evaluate(apply_to, &text).await;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niu_plugin_api::{
        CancellationSource, PolicyBinding, PolicyBindingInput, PolicyStage, PrincipalContext,
        Protocol, TenantContext, validate_filter_decision,
    };
    use uuid::Uuid;

    fn ctx() -> ExtensionContext {
        ExtensionContext::from_core(
            TenantContext::from_core(Uuid::new_v4(), Uuid::new_v4()),
            PrincipalContext::from_core(Uuid::new_v4(), Vec::new()),
            Uuid::new_v4(),
            None,
            std::time::Instant::now() + Duration::from_secs(5),
            CancellationSource::new().token(),
            "idem-bridge".into(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn maps_redact_restore_and_never_forges_soft_block_replies() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fake_aws = format!("{}{}", "AKIA", "Q4XJ7NWL2ZK5TB3M");
        let app = axum::Router::new().route(
            "/api/guardrails/evaluate",
            axum::routing::post({
                let fake_aws = fake_aws.clone();
                move |axum::Json(body): axum::Json<Value>| {
                    let fake_aws = fake_aws.clone();
                    async move {
                        let content = body["content"].as_str().unwrap_or("");
                        if content.contains("AKIA") {
                            axum::Json(json!({
                                "action": "redact",
                                "updated_content": "deploy with [AWS_ACCESS_TOKEN-1]",
                                "restore": { "AWS_ACCESS_TOKEN-1": fake_aws },
                                "categories": ["secrets"]
                            }))
                        } else {
                            axum::Json(json!({
                                "action": "soft_block",
                                "reason": "Refunds over 500 USD are not allowed."
                            }))
                        }
                    }
                }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let endpoint = format!("http://{addr}/api/guardrails/evaluate");

        let bridge = OpenGuardrailsBridge::new(BridgeConfig {
            mode: BridgeMode::Filter,
            endpoint,
            unix_socket: None,
            api_key_env: None,
            timeout_ms: 1_000,
            max_concurrency: 4,
            max_request_bytes: 65_536,
            max_response_bytes: 65_536,
            failure_mode: Some(FailureMode::FailOpen),
        })
        .unwrap();

        let redact_content = json!({ "messages": [{ "role": "user", "content": format!("deploy with {fake_aws}") }] });
        let redact_input = FilterInput {
            protocol: Protocol::OpenAiChatV1,
            model_alias: "demo".into(),
            stage: FilterStage::PreDispatch,
            binding: PolicyBinding::for_input(PolicyBindingInput {
                policy_id: PLUGIN_ID,
                revision: "1",
                stage: PolicyStage::Request,
                required: false,
                protocol: Protocol::OpenAiChatV1,
                model_alias: "demo",
                content: Some(&redact_content),
                issued_at_unix_ms: 10,
                expires_at_unix_ms: 100,
            })
            .unwrap(),
            content: Some(redact_content),
        };
        let bound = bridge
            .evaluate_filter(redact_input.clone(), &ctx())
            .await
            .unwrap();
        assert!(validate_filter_decision(&redact_input, &bound, 50).is_ok());
        assert!(matches!(
            bound.decision,
            FilterDecision::Redact { ref restore_map, .. }
                if restore_map.get("AWS_ACCESS_TOKEN-1").map(String::as_str) == Some(fake_aws.as_str())
        ));

        let soft_content = json!({ "messages": [{ "role": "user", "content": "refund 900 USD" }] });
        let soft_input = FilterInput {
            protocol: Protocol::OpenAiChatV1,
            model_alias: "demo".into(),
            stage: FilterStage::PreDispatch,
            binding: PolicyBinding::for_input(PolicyBindingInput {
                policy_id: PLUGIN_ID,
                revision: "1",
                stage: PolicyStage::Request,
                required: false,
                protocol: Protocol::OpenAiChatV1,
                model_alias: "demo",
                content: Some(&soft_content),
                issued_at_unix_ms: 10,
                expires_at_unix_ms: 100,
            })
            .unwrap(),
            content: Some(soft_content),
        };
        let soft_bound = bridge
            .evaluate_filter(soft_input.clone(), &ctx())
            .await
            .unwrap();
        assert!(matches!(
            soft_bound.decision,
            FilterDecision::Deny { ref reason_code, .. } if reason_code == "policy_soft_block"
        ));

        server.abort();
    }

    #[test]
    fn shadow_mode_never_mutates_or_denies_and_ssrf_checks_apply() {
        let d = OpenGuardrailsBridge::map_decision(
            BridgeMode::Shadow,
            EvaluateResponse {
                action: Some("hard_block".into()),
                decision: None,
                reason: Some("blocked".into()),
                updated_content: None,
                restore: BTreeMap::new(),
                categories: vec!["prompt_injection".into()],
            },
            "/input",
            "hi",
        );
        assert!(matches!(d, FilterDecision::Observe { .. }));

        // Non-loopback plaintext HTTP without Unix socket must be rejected.
        let bad = BridgeConfig {
            mode: BridgeMode::Shadow,
            endpoint: "http://evil.example.com/api/guardrails/evaluate".into(),
            unix_socket: None,
            api_key_env: None,
            timeout_ms: 250,
            max_concurrency: 4,
            max_request_bytes: 65_536,
            max_response_bytes: 65_536,
            failure_mode: None,
        };
        assert!(bad.validate().is_err());
    }
}
