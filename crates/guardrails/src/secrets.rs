//! High-confidence secret scanning with lowercase keyword pre-filtering,
//! Shannon entropy thresholds, and capture-group scoping.
//!
//! Selected rules are adapted from Gitleaks v8.x (MIT License) and
//! OpenGuardrails `guardrails/src/providers/secrets_rules.rs` (Apache-2.0),
//! plus Niu's own `niu-api-key` format. See `NOTICE` and `THIRD-PARTY-NOTICES.md`.

use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Definition for one compiled secret rule.
pub struct RuleDef {
    pub id: &'static str,
    pub entity_type: &'static str,
    pub regex: &'static str,
    /// Capture group holding the secret span (`0` = full match).
    pub group: usize,
    /// Minimum Shannon entropy (bits per byte) required for the matched span.
    pub min_entropy: f64,
    /// Lowercase ASCII keywords used as a cheap substring pre-filter (any match triggers regex).
    pub keywords: &'static [&'static str],
}

/// Byte span of a detected secret inside a scanned string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretMatch {
    pub rule_id: &'static str,
    pub entity_type: &'static str,
    pub start: usize,
    pub end: usize,
}

macro_rules! rule {
    ($id:expr, $entity:expr, $re:expr, $group:expr, $entropy:expr, [$($kw:expr),*]) => {
        RuleDef {
            id: $id,
            entity_type: $entity,
            regex: $re,
            group: $group,
            min_entropy: $entropy,
            keywords: &[$($kw),*],
        }
    };
}

pub static RULES: &[RuleDef] = &[
    // ---- Niu
    rule!(
        "niu-api-key",
        "NIU_API_KEY",
        r"\b(niu_[a-f0-9]{64})\b",
        1,
        3.0,
        ["niu_"]
    ),
    // ---- Cloud providers
    rule!(
        "aws-access-token",
        "AWS_ACCESS_TOKEN",
        r"\b((?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z2-7]{16})\b",
        1,
        3.0,
        ["a3t", "akia", "asia", "abia", "acca"]
    ),
    rule!(
        "aws-secret-access-key",
        "AWS_SECRET_KEY",
        r#"(?i)aws.{0,20}?(?:secret|sk|private).{0,20}?['"=:\s]{1,5}([A-Za-z0-9/+=]{40})(?:[^A-Za-z0-9/+=]|$)"#,
        1,
        4.0,
        ["aws"]
    ),
    rule!(
        "aws-bedrock-api-key",
        "AWS_BEDROCK_API_KEY",
        r"\b(ABSK[A-Za-z0-9+/]{109,269}={0,2})",
        1,
        3.0,
        ["absk"]
    ),
    rule!(
        "gcp-api-key",
        "GCP_API_KEY",
        r#"\b(AIza[A-Za-z0-9_-]{35})(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        3.0,
        ["aiza"]
    ),
    rule!(
        "alibaba-access-key-id",
        "ALIBABA_ACCESS_KEY",
        r"\b(LTAI(?i:[a-z0-9]{20}))\b",
        1,
        3.0,
        ["ltai"]
    ),
    rule!(
        "digitalocean-pat",
        "DIGITALOCEAN_TOKEN",
        r"\b(dop_v1_[a-f0-9]{64})\b",
        1,
        3.0,
        ["dop_v1_"]
    ),
    rule!(
        "digitalocean-access-token",
        "DIGITALOCEAN_TOKEN",
        r"\b(doo_v1_[a-f0-9]{64})\b",
        1,
        3.0,
        ["doo_v1_"]
    ),
    // ---- Source control & DevOps
    rule!(
        "github-pat",
        "GITHUB_TOKEN",
        r"\b(ghp_[0-9a-zA-Z]{36})\b",
        1,
        3.0,
        ["ghp_"]
    ),
    rule!(
        "github-oauth",
        "GITHUB_TOKEN",
        r"\b(gho_[0-9a-zA-Z]{36})\b",
        1,
        3.0,
        ["gho_"]
    ),
    rule!(
        "github-app-token",
        "GITHUB_TOKEN",
        r"\b((?:ghu|ghs)_[0-9a-zA-Z]{36})\b",
        1,
        3.0,
        ["ghu_", "ghs_"]
    ),
    rule!(
        "github-refresh-token",
        "GITHUB_TOKEN",
        r"\b(ghr_[0-9a-zA-Z]{36})\b",
        1,
        3.0,
        ["ghr_"]
    ),
    rule!(
        "github-fine-grained-pat",
        "GITHUB_TOKEN",
        r"\b(github_pat_[A-Za-z0-9_]{82})\b",
        1,
        3.0,
        ["github_pat_"]
    ),
    rule!(
        "gitlab-pat",
        "GITLAB_TOKEN",
        r"\b(glpat-[A-Za-z0-9_-]{20})\b",
        1,
        3.0,
        ["glpat-"]
    ),
    rule!(
        "gitlab-pat-routable",
        "GITLAB_TOKEN",
        r"\b(glpat-[0-9a-zA-Z_-]{27,300}\.[0-9a-z]{2}[0-9a-z]{7})\b",
        1,
        4.0,
        ["glpat-"]
    ),
    rule!(
        "npm-access-token",
        "NPM_TOKEN",
        r#"(?i)\b(npm_[a-z0-9]{36})(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        2.0,
        ["npm_"]
    ),
    rule!(
        "pypi-upload-token",
        "PYPI_TOKEN",
        r"\b(pypi-AgEIcHlwaS5vcmc[A-Za-z0-9_-]{50,})\b",
        1,
        3.0,
        ["pypi-ageichlwas5vcmc"]
    ),
    rule!(
        "vault-service-token",
        "VAULT_TOKEN",
        r"\b(hvs\.[A-Za-z0-9_-]{90,120})\b",
        1,
        3.5,
        ["hvs."]
    ),
    rule!(
        "doppler-api-token",
        "DOPPLER_TOKEN",
        r"\b(dp\.pt\.(?i:[a-z0-9]{43}))\b",
        1,
        2.0,
        ["dp.pt."]
    ),
    rule!(
        "grafana-service-account-token",
        "GRAFANA_TOKEN",
        r"\b(glsa_[A-Za-z0-9]{32}_[A-Fa-f0-9]{8})\b",
        1,
        3.0,
        ["glsa_"]
    ),
    rule!(
        "sentry-user-token",
        "SENTRY_TOKEN",
        r"\b(sntryu_[a-f0-9]{64})\b",
        1,
        3.5,
        ["sntryu_"]
    ),
    rule!(
        "linear-api-key",
        "LINEAR_API_KEY",
        r"\b(lin_api_(?i:[a-z0-9]{40}))\b",
        1,
        2.0,
        ["lin_api_"]
    ),
    rule!(
        "age-secret-key",
        "PRIVATE_KEY",
        r"\b(AGE-SECRET-KEY-1[QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L]{58})\b",
        1,
        0.0,
        ["age-secret-key-1"]
    ),
    // ---- Messaging & payments
    rule!(
        "slack-bot-token",
        "SLACK_TOKEN",
        r"(xoxb-[0-9]{10,13}-[0-9]{10,13}[a-zA-Z0-9-]*)",
        1,
        3.0,
        ["xoxb"]
    ),
    rule!(
        "slack-user-token",
        "SLACK_TOKEN",
        r"(xox[pe](?:-[0-9]{10,13}){3}-[a-zA-Z0-9-]{28,34})",
        1,
        2.0,
        ["xoxp-", "xoxe-"]
    ),
    rule!(
        "slack-webhook-url",
        "SLACK_WEBHOOK",
        r"(?:https?://)?hooks\.slack\.com/(?:services|workflows|triggers)/[A-Za-z0-9+/]{43,56}",
        0,
        0.0,
        ["hooks.slack.com"]
    ),
    rule!(
        "stripe-access-token",
        "STRIPE_API_KEY",
        r#"\b((?:sk|rk)_(?:test|live|prod)_[a-zA-Z0-9]{10,99})(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        2.0,
        [
            "sk_test", "sk_live", "sk_prod", "rk_test", "rk_live", "rk_prod"
        ]
    ),
    rule!(
        "sendgrid-api-token",
        "SENDGRID_API_KEY",
        r"\b(SG\.(?i:[a-z0-9=_\-.]{66}))",
        1,
        2.0,
        ["sg."]
    ),
    rule!(
        "notion-api-token",
        "NOTION_API_KEY",
        r"\b(ntn_[0-9]{11}[A-Za-z0-9]{32}[A-Za-z0-9]{3})\b",
        1,
        4.0,
        ["ntn_"]
    ),
    // ---- AI Providers
    rule!(
        "openai-api-key",
        "OPENAI_API_KEY",
        r#"\b(sk-(?:proj|svcacct|admin)-(?:[A-Za-z0-9_-]{74}|[A-Za-z0-9_-]{58})T3BlbkFJ(?:[A-Za-z0-9_-]{74}|[A-Za-z0-9_-]{58})\b|sk-[a-zA-Z0-9]{20}T3BlbkFJ[a-zA-Z0-9]{20})(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        3.0,
        ["t3blbkfj"]
    ),
    rule!(
        "openai-project-api-key",
        "OPENAI_API_KEY",
        r"\b(sk-(?:proj|svcacct|admin)-[A-Za-z0-9_-]{40,250})\b",
        1,
        3.5,
        ["sk-proj-", "sk-svcacct-", "sk-admin-"]
    ),
    rule!(
        "anthropic-api-key",
        "ANTHROPIC_API_KEY",
        r"\b(sk-ant-(?:api|oat|admin)\d{2}-[A-Za-z0-9_-]{32,200})\b",
        1,
        3.5,
        ["sk-ant-"]
    ),
    rule!(
        "openrouter-api-key",
        "OPENROUTER_API_KEY",
        r"\b(sk-or-v1-[a-f0-9]{64})\b",
        1,
        3.0,
        ["sk-or-v1-"]
    ),
    rule!(
        "huggingface-access-token",
        "HUGGINGFACE_TOKEN",
        r#"\b(hf_(?i:[a-z]{34}))(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        2.0,
        ["hf_"]
    ),
    rule!(
        "perplexity-api-key",
        "PERPLEXITY_API_KEY",
        r"\b(pplx-[a-zA-Z0-9]{48})\b",
        1,
        4.0,
        ["pplx-"]
    ),
    rule!(
        "groq-api-key",
        "GROQ_API_KEY",
        r"\b(gsk_[a-zA-Z0-9]{52})\b",
        1,
        3.5,
        ["gsk_"]
    ),
    rule!(
        "xai-api-key",
        "XAI_API_KEY",
        r"\b(xai-[a-zA-Z0-9]{80})\b",
        1,
        3.5,
        ["xai-"]
    ),
    // ---- Key material & auth headers
    rule!(
        "private-key",
        "PRIVATE_KEY",
        r"(?i)-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----[\s\S-]{64,}?KEY(?: BLOCK)?-----",
        0,
        0.0,
        ["-----begin"]
    ),
    rule!(
        "jwt",
        "JWT_TOKEN",
        r#"\b(ey[a-zA-Z0-9]{17,}\.ey[a-zA-Z0-9/\\_-]{17,}\.(?:[a-zA-Z0-9/\\_-]{10,}={0,2})?)(?:[\x60'"\s;]|\\[nr]|$)"#,
        1,
        3.0,
        ["ey"]
    ),
    rule!(
        "password-url",
        "URL_PASSWORD",
        r"[a-zA-Z][a-zA-Z0-9+.-]{1,16}://[A-Za-z0-9._%+-]{1,64}:([A-Za-z0-9._~%+!$&'()*+,;=/-]{6,128})@[A-Za-z0-9.-]{2,}",
        1,
        3.0,
        ["://"]
    ),
];

struct CompiledRule {
    def: &'static RuleDef,
    regex: Regex,
}

static COMPILED: LazyLock<Vec<CompiledRule>> = LazyLock::new(|| {
    RULES
        .iter()
        .filter_map(|def| {
            RegexBuilder::new(def.regex)
                .size_limit(256 * 1024)
                .dfa_size_limit(256 * 1024)
                .nest_limit(64)
                .build()
                .ok()
                .map(|regex| CompiledRule { def, regex })
        })
        .collect()
});

/// Compute Shannon entropy in bits per byte.
pub fn shannon_entropy(bytes: &[u8]) -> f64 {
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    let mut entropy = 0.0;
    for &c in &counts {
        if c > 0 {
            let p = c as f64 / len;
            entropy -= p * p.log2();
        }
    }
    entropy
}

/// Scan `text` for high-confidence secrets using lowercase keyword pre-filtering
/// followed by regex matching and Shannon entropy validation.
pub fn scan(text: &str) -> Vec<SecretMatch> {
    if text.is_empty() {
        return Vec::new();
    }
    // Lowercase ASCII only preserves byte offsets cleanly for substring pre-filtering.
    let lower = text.to_ascii_lowercase();
    let mut matches = Vec::new();
    for compiled in COMPILED.iter() {
        let def = compiled.def;
        if !def.keywords.is_empty() && !def.keywords.iter().any(|kw| lower.contains(kw)) {
            continue;
        }
        for caps in compiled.regex.captures_iter(text) {
            let Some(m) = caps.get(def.group).or_else(|| caps.get(0)) else {
                continue;
            };
            if def.min_entropy > 0.0 && shannon_entropy(m.as_str().as_bytes()) < def.min_entropy {
                continue;
            }
            matches.push(SecretMatch {
                rule_id: def.id,
                entity_type: def.entity_type,
                start: m.start(),
                end: m.end(),
            });
        }
    }
    matches.sort_by(|a, b| {
        (a.start, std::cmp::Reverse(a.end)).cmp(&(b.start, std::cmp::Reverse(b.end)))
    });
    matches
}

/// Summary counts by rule id (no matched secret material retained).
pub fn count_by_rule(matches: &[SecretMatch]) -> HashMap<&'static str, usize> {
    let mut counts = HashMap::new();
    for m in matches {
        *counts.entry(m.rule_id).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rules_compile_cleanly() {
        for def in RULES {
            RegexBuilder::new(def.regex)
                .size_limit(256 * 1024)
                .dfa_size_limit(256 * 1024)
                .nest_limit(64)
                .build()
                .unwrap_or_else(|e| panic!("rule {} failed to compile: {e}", def.id));
        }
        assert_eq!(COMPILED.len(), RULES.len());
    }

    #[test]
    fn detects_high_entropy_secrets_and_ignores_low_entropy_placeholders() {
        let niu_key = format!("niu_{}", "a1b2c3d4e5f60718".repeat(4));
        let aws_key = format!("{}{}", "AKIA", "Q4XJ7NWL2ZK5TB3M");
        let fake_aws = format!("{}{}", "AKIA", "AAAAAAAAAAAAAAAA");
        let gh_key = format!("{}{}", "ghp_", "aB1cD2eF3gH4iJ5kL6mN7oP8qR9sT0uV1wX2");
        let text = format!("niu={niu_key} aws={aws_key} fake={fake_aws} gh={gh_key}");
        let found = scan(&text);
        let ids: Vec<&str> = found.iter().map(|m| m.rule_id).collect();
        assert!(ids.contains(&"niu-api-key"));
        assert!(ids.contains(&"aws-access-token"));
        assert!(ids.contains(&"github-pat"));
        // Low-entropy repeated 'A' placeholder is filtered out by Shannon entropy.
        assert_eq!(
            found
                .iter()
                .filter(|m| m.rule_id == "aws-access-token")
                .count(),
            1
        );
        let aws_hit = found
            .iter()
            .find(|m| m.rule_id == "aws-access-token")
            .unwrap();
        assert_eq!(&text[aws_hit.start..aws_hit.end], aws_key);
    }

    #[test]
    fn ordinary_prose_and_empty_text_return_zero_hits() {
        assert!(scan("").is_empty());
        assert!(
            scan("Please refactor the HTTP router and explain how PostgreSQL advisory locks work.")
                .is_empty()
        );
    }
}
