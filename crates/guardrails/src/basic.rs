//! Built-in open-source `niu-guardrails-basic` engine.
//!
//! Ships wired through Niu's unified filter slot in **non-mutating `observe` mode**
//! by default (high-confidence credential/secret-leak metadata alerts only—zero
//! prompt mutation, zero blocking, zero external calls, zero TTFT penalty).
//! Workspaces may explicitly switch to `redact` (with stateless `restore_map`)
//! or `block`, or replace/layer with a professional implementation such as
//! `plugins/openguardrails-bridge`.

use crate::redact::{Placeholders, RedactionMode, RedactionStrategy, SpanFinding, apply_text};
use crate::secrets;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BASIC_PROVIDER_ID: &str = "niu-guardrails-basic";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BasicMode {
    /// Non-mutating default: detects high-confidence secret leaks and emits
    /// safe metadata categories without changing or blocking any request.
    #[default]
    Observe,
    /// Replaces detected secrets with stateless numbered placeholders (`[OPENAI_API_KEY-1]`)
    /// and returns a `restore_map` for zero-TTFT sliding-window restoration.
    RedactRestore,
    /// Replaces detected secrets irreversibly using `strategy`.
    Redact,
    /// Denies the request before upstream dispatch when a high-confidence secret matches.
    Block,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BasicConfig {
    #[serde(default)]
    pub mode: BasicMode,
    #[serde(default)]
    pub strategy: RedactionStrategy,
}

impl Default for BasicConfig {
    fn default() -> Self {
        Self {
            mode: BasicMode::Observe,
            strategy: RedactionStrategy::Replace,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BasicOutcome {
    Allow,
    Observe {
        categories: Vec<String>,
    },
    Redact {
        transformed: String,
        categories: Vec<String>,
        restore_map: BTreeMap<String, String>,
    },
    Block {
        categories: Vec<String>,
    },
}

/// Evaluate plain text through `niu-guardrails-basic`.
pub fn evaluate_text(
    text: &str,
    config: &BasicConfig,
    placeholders: &mut Placeholders,
) -> BasicOutcome {
    let matches = secrets::scan(text);
    if matches.is_empty() {
        return BasicOutcome::Allow;
    }
    let mut categories: Vec<String> = matches
        .iter()
        .map(|m| format!("secret:{}", m.rule_id))
        .collect();
    categories.sort();
    categories.dedup();

    match config.mode {
        BasicMode::Observe => BasicOutcome::Observe { categories },
        BasicMode::Block => BasicOutcome::Block { categories },
        BasicMode::Redact => {
            let findings = matches
                .into_iter()
                .map(|m| SpanFinding {
                    start: m.start,
                    end: m.end,
                    entity_type: m.entity_type.to_owned(),
                    strategy: config.strategy,
                    mode: RedactionMode::Runtime,
                    substitute: None,
                })
                .collect();
            let (transformed, _report) = apply_text(text, findings, placeholders);
            BasicOutcome::Redact {
                transformed,
                categories,
                restore_map: BTreeMap::new(),
            }
        }
        BasicMode::RedactRestore => {
            let findings = matches
                .into_iter()
                .map(|m| SpanFinding {
                    start: m.start,
                    end: m.end,
                    entity_type: m.entity_type.to_owned(),
                    strategy: config.strategy,
                    mode: RedactionMode::RuntimeRestore,
                    substitute: None,
                })
                .collect();
            let (transformed, report) = apply_text(text, findings, placeholders);
            BasicOutcome::Redact {
                transformed,
                categories,
                restore_map: report.restore_map,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mode_observes_without_mutating_or_blocking() {
        let mut ph = Placeholders::default();
        let secret = format!("{}{}", "AKIA", "Q4XJ7NWL2ZK5TB3M");
        let text = format!("debug key {secret}");
        let out = evaluate_text(&text, &BasicConfig::default(), &mut ph);
        assert_eq!(
            out,
            BasicOutcome::Observe {
                categories: vec!["secret:aws-access-token".into()],
            }
        );
    }

    #[test]
    fn redact_restore_round_trips_secret_with_streaming_restorer() {
        let mut ph = Placeholders::default();
        let secret = format!("{}{}", "ghp_", "aB1cD2eF3gH4iJ5kL6mN7oP8qR9sT0uV1wX2");
        let input = format!("use {secret} please");
        let cfg = BasicConfig {
            mode: BasicMode::RedactRestore,
            strategy: RedactionStrategy::Replace,
        };
        let BasicOutcome::Redact {
            transformed,
            categories,
            restore_map,
        } = evaluate_text(&input, &cfg, &mut ph)
        else {
            panic!("expected redact outcome");
        };
        assert_eq!(categories, vec!["secret:github-pat"]);
        assert!(!transformed.contains(&secret));
        let mut restorer = crate::streaming_restore::StreamingRestorer::new(&restore_map);
        let mut rebuilt = restorer.push(&transformed[..10]);
        rebuilt.push_str(&restorer.push(&transformed[10..]));
        rebuilt.push_str(&restorer.finish());
        assert_eq!(rebuilt, input);
    }
}
