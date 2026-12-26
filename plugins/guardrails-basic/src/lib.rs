//! Built-in open-source `niu-guardrails-basic` plugin implementing the unified
//! `FilterHook` and `ShadowObserver` contracts.
//!
//! Defaults to **non-mutating `observe` mode** (high-confidence secret-leak
//! metadata alerts only—zero prompt rewriting, zero blocking, zero external
//! calls, zero TTFT penalty). Workspaces can switch to `redact`, `redact_restore`,
//! or `block`, or swap/layer a professional implementation such as
//! `plugins/openguardrails-bridge` in the exact same hook slot.

use niu_guardrails::basic::{BasicConfig, BasicMode, evaluate_text};
use niu_guardrails::redact::{Placeholders, RedactionMode, RedactionStrategy, SpanFinding};
use niu_guardrails::secrets;
use niu_plugin_api::{
    BoundFilterDecision, ExtensionCapability, ExtensionContext, ExtensionFuture, ExtensionManifest,
    FailureMode, FilterDecision, FilterHook, FilterInput, NiuExtension, PLUGIN_API_VERSION,
    RedactEdit, ShadowEvent, ShadowObserver, StreamUse,
};
use serde_json::Value;
use std::collections::BTreeMap;

pub const PLUGIN_ID: &str = niu_guardrails::basic::BASIC_PROVIDER_ID;

#[derive(Clone, Debug)]
pub struct BasicGuardrailsPlugin {
    manifest: ExtensionManifest,
    config: BasicConfig,
}

impl Default for BasicGuardrailsPlugin {
    fn default() -> Self {
        Self::new(BasicConfig::default())
    }
}

impl BasicGuardrailsPlugin {
    pub fn new(config: BasicConfig) -> Self {
        let failure_mode = match config.mode {
            BasicMode::Block => FailureMode::FailClosed,
            BasicMode::Observe | BasicMode::Redact | BasicMode::RedactRestore => {
                FailureMode::FailOpen
            }
        };
        Self {
            manifest: ExtensionManifest {
                id: PLUGIN_ID.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                api_version: PLUGIN_API_VERSION.into(),
                capabilities: vec![ExtensionCapability::Policy],
                deadline_ms: 250,
                failure_mode,
            },
            config,
        }
    }

    pub fn config(&self) -> &BasicConfig {
        &self.config
    }

    /// Collect textual leaves from supported message/instruction fields without
    /// rejecting tools, extended thinking signatures, or multimodal media parts.
    fn collect_text_leaves<'a>(
        value: &'a Value,
        pointer: String,
        out: &mut Vec<(String, &'a str)>,
    ) {
        match value {
            Value::String(s) => {
                if !s.is_empty() {
                    out.push((pointer, s.as_str()));
                }
            }
            Value::Array(items) => {
                for (idx, item) in items.iter().enumerate() {
                    Self::collect_text_leaves(item, format!("{pointer}/{idx}"), out);
                }
            }
            Value::Object(map) => {
                for (key, val) in map {
                    // Never rewrite protocol identifiers, signatures, or binary/data URLs.
                    if matches!(
                        key.as_str(),
                        "model"
                            | "id"
                            | "role"
                            | "type"
                            | "signature"
                            | "url"
                            | "image_url"
                            | "data"
                            | "finish_reason"
                            | "stop_reason"
                            | "tool_call_id"
                            | "name"
                    ) {
                        continue;
                    }
                    let escaped = key.replace('~', "~0").replace('/', "~1");
                    Self::collect_text_leaves(val, format!("{pointer}/{escaped}"), out);
                }
            }
            _ => {}
        }
    }
}

impl NiuExtension for BasicGuardrailsPlugin {
    fn manifest(&self) -> &ExtensionManifest {
        &self.manifest
    }
}

impl FilterHook for BasicGuardrailsPlugin {
    fn stream_use(&self) -> StreamUse {
        // Pure input/non-streaming secret scanning adds zero SSE parsing overhead.
        StreamUse::None
    }

    fn evaluate_filter<'a>(
        &'a self,
        input: FilterInput,
        _ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, BoundFilterDecision> {
        let cfg = self.config.clone();
        Box::pin(async move {
            let Some(content) = input.content.as_ref() else {
                return Ok(BoundFilterDecision {
                    binding: input.binding,
                    decision: FilterDecision::Allow {
                        reason_code: "basic_no_content".into(),
                    },
                });
            };
            let mut leaves = Vec::new();
            Self::collect_text_leaves(content, String::new(), &mut leaves);

            let mut categories = Vec::new();
            let mut edits = Vec::new();
            let mut restore_map = BTreeMap::new();
            let mut placeholders = Placeholders::default();
            let mut blocked = false;

            for (pointer, text) in leaves {
                let matches = secrets::scan(text);
                if matches.is_empty() {
                    continue;
                }
                for m in &matches {
                    categories.push(format!("secret:{}", m.rule_id));
                }
                match cfg.mode {
                    BasicMode::Observe => {}
                    BasicMode::Block => {
                        blocked = true;
                        break;
                    }
                    BasicMode::Redact => {
                        let resolved = niu_guardrails::redact::resolve_overlaps(
                            matches
                                .into_iter()
                                .map(|m| SpanFinding {
                                    start: m.start,
                                    end: m.end,
                                    entity_type: m.entity_type.to_owned(),
                                    strategy: cfg.strategy,
                                    mode: RedactionMode::Runtime,
                                    substitute: None,
                                })
                                .collect(),
                        );
                        for f in resolved {
                            if let Some(raw) = text.get(f.start..f.end) {
                                let rep = niu_guardrails::redact::format_replacement(
                                    &f.entity_type,
                                    raw,
                                    f.strategy,
                                );
                                edits.push(RedactEdit {
                                    json_pointer: pointer.clone(),
                                    start_byte: f.start,
                                    end_byte: f.end,
                                    replacement: rep,
                                });
                            }
                        }
                    }
                    BasicMode::RedactRestore => {
                        let resolved = niu_guardrails::redact::resolve_overlaps(
                            matches
                                .into_iter()
                                .map(|m| SpanFinding {
                                    start: m.start,
                                    end: m.end,
                                    entity_type: m.entity_type.to_owned(),
                                    strategy: RedactionStrategy::Replace,
                                    mode: RedactionMode::RuntimeRestore,
                                    substitute: None,
                                })
                                .collect(),
                        );
                        for f in resolved {
                            if let Some(raw) = text.get(f.start..f.end) {
                                let label = placeholders.assign(&f.entity_type, raw);
                                restore_map.insert(label.clone(), raw.to_owned());
                                edits.push(RedactEdit {
                                    json_pointer: pointer.clone(),
                                    start_byte: f.start,
                                    end_byte: f.end,
                                    replacement: format!("[{label}]"),
                                });
                            }
                        }
                    }
                }
            }

            categories.sort();
            categories.dedup();

            let decision = if categories.is_empty() {
                FilterDecision::Allow {
                    reason_code: "basic_clear".into(),
                }
            } else if blocked {
                FilterDecision::Deny {
                    reason_code: "basic_secret_blocked".into(),
                    message: "Request blocked by workspace secret-leak protection.".into(),
                }
            } else if !edits.is_empty() {
                FilterDecision::Redact {
                    reason_code: "basic_secret_redacted".into(),
                    categories,
                    edits,
                    restore_map,
                }
            } else {
                FilterDecision::Observe {
                    reason_code: "basic_secret_observed".into(),
                    categories,
                }
            };
            Ok(BoundFilterDecision {
                binding: input.binding,
                decision,
            })
        })
    }
}

impl ShadowObserver for BasicGuardrailsPlugin {
    fn observe<'a>(
        &'a self,
        event: ShadowEvent,
        _ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, ()> {
        let cfg = BasicConfig {
            mode: BasicMode::Observe,
            strategy: self.config.strategy,
        };
        Box::pin(async move {
            if let Some(payload) = event.payload.as_ref() {
                let mut leaves = Vec::new();
                Self::collect_text_leaves(payload, String::new(), &mut leaves);
                let mut ph = Placeholders::default();
                for (_, text) in leaves {
                    let _ = evaluate_text(text, &cfg, &mut ph);
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niu_plugin_api::{
        CancellationSource, FilterStage, PolicyBinding, PolicyBindingInput, PolicyStage,
        PrincipalContext, Protocol, TenantContext, validate_filter_decision,
    };
    use serde_json::json;
    use std::time::{Duration, Instant};
    use uuid::Uuid;

    fn test_ctx() -> ExtensionContext {
        let cancel = CancellationSource::new().token();
        ExtensionContext::from_core(
            TenantContext::from_core(Uuid::new_v4(), Uuid::new_v4()),
            PrincipalContext::from_core(Uuid::new_v4(), Vec::new()),
            Uuid::new_v4(),
            None,
            Instant::now() + Duration::from_secs(5),
            cancel,
            "idem-test".into(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn default_observe_preserves_tools_thinking_and_media_without_mutation() {
        let secret = format!("{}{}", "AKIA", "Q4XJ7NWL2ZK5TB3M");
        let content = json!({
            "model": "claude-sonnet-4-5",
            "tools": [{"name": "get_weather", "input_schema": {"type": "object"}}],
            "messages": [
                {"role": "assistant", "content": [{"type": "thinking", "thinking": "hmm", "signature": "sig_abc"}]},
                {"role": "user", "content": [
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
                    {"type": "text", "text": format!("check key {secret}")}
                ]}
            ]
        });
        let binding = PolicyBinding::for_input(PolicyBindingInput {
            policy_id: PLUGIN_ID,
            revision: "1",
            stage: PolicyStage::Request,
            required: false,
            protocol: Protocol::OpenAiChatV1,
            model_alias: "claude-sonnet-4-5",
            content: Some(&content),
            issued_at_unix_ms: 10,
            expires_at_unix_ms: 100,
        })
        .unwrap();
        let input = FilterInput {
            protocol: Protocol::OpenAiChatV1,
            model_alias: "claude-sonnet-4-5".into(),
            stage: FilterStage::PreDispatch,
            binding,
            content: Some(content),
        };
        let plugin = BasicGuardrailsPlugin::default();
        let bound = plugin
            .evaluate_filter(input.clone(), &test_ctx())
            .await
            .unwrap();
        assert!(validate_filter_decision(&input, &bound, 50).is_ok());
        assert!(matches!(
            bound.decision,
            FilterDecision::Observe { ref categories, .. } if categories == &vec!["secret:aws-access-token".to_owned()]
        ));
    }
}
