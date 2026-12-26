//! `niu launch <agent> --print`: emit exact environment variables and command
//! without mutating host configuration or printing raw credential material.

use crate::config::ResolvedConfig;
use serde_json::{Value, json};

pub fn plan(agent: &str, cfg: &ResolvedConfig, model: Option<&str>) -> Result<Value, String> {
    let origin = cfg.origin.trim_end_matches('/');
    let base = cfg.base_path.trim_end_matches('/');
    let root = format!("{origin}{base}");
    let key_ref = "$NIU_API_KEY";

    let (cmd, env) = match agent.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude-code" => (
            vec!["claude".to_owned()],
            json!({
                "ANTHROPIC_BASE_URL": root,
                "ANTHROPIC_AUTH_TOKEN": key_ref,
            }),
        ),
        "codex" => {
            let mut c = vec!["codex".to_owned()];
            if let Some(m) = model {
                c.push("-m".to_owned());
                c.push(m.to_owned());
            }
            (
                c,
                json!({
                    "OPENAI_BASE_URL": format!("{root}/v1"),
                    "OPENAI_API_KEY": key_ref,
                }),
            )
        }
        "opencode" => {
            let mut c = vec!["opencode".to_owned()];
            if let Some(m) = model {
                c.push("-m".to_owned());
                c.push(m.to_owned());
            }
            (
                c,
                json!({
                    "OPENAI_BASE_URL": format!("{root}/v1"),
                    "OPENAI_API_KEY": key_ref,
                }),
            )
        }
        "aider" => {
            let mut c = vec!["aider".to_owned()];
            if let Some(m) = model {
                c.push("--model".to_owned());
                c.push(format!("openai/{m}"));
            }
            (
                c,
                json!({
                    "OPENAI_API_BASE": format!("{root}/v1"),
                    "OPENAI_API_KEY": key_ref,
                }),
            )
        }
        other => {
            return Err(format!(
                "unsupported agent '{other}' (expected claude, codex, opencode, or aider)"
            ));
        }
    };

    Ok(json!({
        "agent": agent,
        "origin": origin,
        "profile": cfg.profile,
        "env": env,
        "command": cmd,
        "note": "Export NIU_API_KEY from your private Niu profile before running; raw tokens are never printed by --print."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_safe_env_without_leaking_token() {
        let cfg = ResolvedConfig {
            origin: "https://niu.io".into(),
            base_path: String::new(),
            token: Some(format!("niu_{}", "a".repeat(64))),
            profile: Some("production".into()),
            source: "profile",
        };
        let p = plan("claude", &cfg, None).unwrap();
        let serialized = p.to_string();
        assert!(!serialized.contains("niu_aaa"));
        assert_eq!(p["env"]["ANTHROPIC_BASE_URL"], "https://niu.io");
    }
}
