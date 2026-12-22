//! Additive filter, shadow-observer, and stream-use negotiation contracts
//! extending `niu.plugin.v1` without breaking existing `PolicyHook` implementations.

use crate::{
    ContractError, ExtensionContext, ExtensionFuture, NiuExtension, PolicyBinding, Protocol,
    policy_input_digest, valid_identifier, valid_json_pointer,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Stage at which an inline `FilterHook` executes.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterStage {
    PreDispatch,
    PostResponse,
}

/// Stage at which an asynchronous `ShadowObserver` receives a read-only tap.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowStage {
    PreDispatch,
    PostResponse,
}

/// Minimum SSE parsing depth required by a plugin or client.
/// Combining active consumers via `.max()` keeps pure pass-through zero-copy.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamUse {
    #[default]
    None,
    TextOnly,
    Full,
}

/// Byte-range edit against a JSON string leaf addressed by RFC 6901 JSON Pointer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RedactEdit {
    pub json_pointer: String,
    pub start_byte: usize,
    pub end_byte: usize,
    pub replacement: String,
}

/// Outcome returned by a `FilterHook`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FilterDecision {
    Allow {
        reason_code: String,
    },
    Observe {
        reason_code: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        categories: Vec<String>,
    },
    Redact {
        reason_code: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        categories: Vec<String>,
        edits: Vec<RedactEdit>,
        /// Stateless placeholder/substitute -> original text map kept strictly
        /// in-memory for the lifetime of this single exchange (never persisted).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        restore_map: BTreeMap<String, String>,
    },
    Deny {
        reason_code: String,
        /// Safe caller-facing explanation; never echoes matched secret text.
        message: String,
    },
}

/// Request envelope delivered to a `FilterHook`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FilterInput {
    pub protocol: Protocol,
    pub model_alias: String,
    pub stage: FilterStage,
    pub binding: PolicyBinding,
    /// Content is absent unless explicitly authorized for the hook.
    pub content: Option<Value>,
}

/// Cryptographically bound response from a `FilterHook`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoundFilterDecision {
    pub binding: PolicyBinding,
    pub decision: FilterDecision,
}

/// Read-only event sent asynchronously over a bounded drop-on-full queue.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowEvent {
    pub binding: PolicyBinding,
    pub stage: ShadowStage,
    pub protocol: Protocol,
    pub model_alias: String,
    pub payload: Option<Value>,
    pub dropped_prior_count: u64,
}

/// Inline filter trait executed at `pre_dispatch` or opt-in `post_response`.
pub trait FilterHook: NiuExtension {
    fn stream_use(&self) -> StreamUse {
        StreamUse::None
    }

    fn evaluate_filter<'a>(
        &'a self,
        input: FilterInput,
        context: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, BoundFilterDecision>;
}

/// Asynchronous non-blocking observer trait for shadow/audit sidecars.
pub trait ShadowObserver: NiuExtension {
    fn observe<'a>(
        &'a self,
        event: ShadowEvent,
        context: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, ()>;
}

/// Validate that a `BoundFilterDecision` echoes the core-owned binding, is
/// unexpired, carries valid reason codes, and resolves edits cleanly.
pub fn validate_filter_decision(
    input: &FilterInput,
    bound: &BoundFilterDecision,
    evaluated_at_unix_ms: i64,
) -> Result<(), ContractError> {
    if bound.binding != input.binding {
        return Err(ContractError::PolicyDecision);
    }
    if evaluated_at_unix_ms < input.binding.issued_at_unix_ms
        || evaluated_at_unix_ms > input.binding.expires_at_unix_ms
    {
        return Err(ContractError::PolicyDecision);
    }
    let expected = policy_input_digest(input.protocol, &input.model_alias, input.content.as_ref())?;
    if !bound.binding.input_sha256.eq_ignore_ascii_case(&expected) {
        return Err(ContractError::PolicyDecision);
    }
    match &bound.decision {
        FilterDecision::Allow { reason_code } => {
            if !valid_identifier(reason_code) {
                return Err(ContractError::PolicyDecision);
            }
        }
        FilterDecision::Observe {
            reason_code,
            categories,
        } => {
            if !valid_identifier(reason_code) || categories.len() > 64 {
                return Err(ContractError::PolicyDecision);
            }
        }
        FilterDecision::Deny {
            reason_code,
            message,
        } => {
            if !valid_identifier(reason_code)
                || message.is_empty()
                || message.len() > 512
                || message.chars().any(char::is_control)
            {
                return Err(ContractError::PolicyDecision);
            }
        }
        FilterDecision::Redact {
            reason_code,
            categories,
            edits,
            restore_map,
        } => {
            if !valid_identifier(reason_code)
                || categories.len() > 64
                || edits.len() > 4_096
                || restore_map.len() > 512
            {
                return Err(ContractError::PolicyDecision);
            }
            if let Some(content) = &input.content {
                let _ = apply_redact_edits(content, edits)?;
            } else if !edits.is_empty() {
                return Err(ContractError::PolicyDecision);
            }
        }
    }
    Ok(())
}

/// Apply non-overlapping byte-range edits atomically to a cloned JSON document.
/// Rejects invalid JSON pointers, non-string targets, out-of-bounds spans,
/// non-UTF-8 boundaries, and overlapping edits.
pub fn apply_redact_edits(content: &Value, edits: &[RedactEdit]) -> Result<Value, ContractError> {
    if edits.is_empty() {
        return Ok(content.clone());
    }
    let mut grouped: BTreeMap<&str, Vec<&RedactEdit>> = BTreeMap::new();
    for edit in edits {
        if !valid_json_pointer(&edit.json_pointer) || edit.start_byte >= edit.end_byte {
            return Err(ContractError::PolicyDecision);
        }
        grouped.entry(&edit.json_pointer).or_default().push(edit);
    }

    let mut cloned = content.clone();
    for (pointer, mut ptr_edits) in grouped {
        ptr_edits.sort_by_key(|e| (e.start_byte, std::cmp::Reverse(e.end_byte)));
        let Some(target) = cloned.pointer(pointer).and_then(Value::as_str) else {
            return Err(ContractError::PolicyDecision);
        };
        let mut cursor = 0usize;
        for edit in &ptr_edits {
            if edit.start_byte < cursor
                || edit.end_byte > target.len()
                || !target.is_char_boundary(edit.start_byte)
                || !target.is_char_boundary(edit.end_byte)
            {
                return Err(ContractError::PolicyDecision);
            }
            cursor = edit.end_byte;
        }
        let mut updated = target.to_owned();
        for edit in ptr_edits.into_iter().rev() {
            updated.replace_range(edit.start_byte..edit.end_byte, &edit.replacement);
        }
        if let Some(slot) = cloned.pointer_mut(pointer) {
            *slot = Value::String(updated);
        }
    }
    Ok(cloned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PolicyBindingInput, PolicyStage};
    use serde_json::json;

    #[test]
    fn validates_and_applies_atomic_byte_range_edits() {
        let content = json!({ "messages": [{ "role": "user", "content": "key=secret1 and mail=a@b.co" }] });
        let binding = PolicyBinding::for_input(PolicyBindingInput {
            policy_id: "basic".into(),
            revision: "1".into(),
            stage: PolicyStage::Request,
            required: false,
            protocol: Protocol::OpenAiChatV1,
            model_alias: "demo",
            content: Some(&content),
            issued_at_unix_ms: 100,
            expires_at_unix_ms: 200,
        })
        .unwrap();
        let input = FilterInput {
            protocol: Protocol::OpenAiChatV1,
            model_alias: "demo".into(),
            stage: FilterStage::PreDispatch,
            binding: binding.clone(),
            content: Some(content.clone()),
        };
        let bound = BoundFilterDecision {
            binding,
            decision: FilterDecision::Redact {
                reason_code: "secret_redacted".into(),
                categories: vec!["secret:demo".into()],
                edits: vec![
                    RedactEdit {
                        json_pointer: "/messages/0/content".into(),
                        start_byte: 4,
                        end_byte: 11,
                        replacement: "[SECRET-1]".into(),
                    },
                    RedactEdit {
                        json_pointer: "/messages/0/content".into(),
                        start_byte: 21,
                        end_byte: 27,
                        replacement: "[EMAIL-1]".into(),
                    },
                ],
                restore_map: BTreeMap::from([("SECRET-1".into(), "secret1".into())]),
            },
        };
        assert!(validate_filter_decision(&input, &bound, 150).is_ok());
        // Expired binding must fail validation.
        assert!(validate_filter_decision(&input, &bound, 250).is_err());

        let FilterDecision::Redact { edits, .. } = bound.decision else {
            unreachable!()
        };
        let applied = apply_redact_edits(&content, &edits).unwrap();
        assert_eq!(
            applied["messages"][0]["content"],
            "key=[SECRET-1] and mail=[EMAIL-1]"
        );

        // Overlapping edits are rejected atomically.
        let overlap = vec![
            RedactEdit {
                json_pointer: "/messages/0/content".into(),
                start_byte: 4,
                end_byte: 10,
                replacement: "X".into(),
            },
            RedactEdit {
                json_pointer: "/messages/0/content".into(),
                start_byte: 8,
                end_byte: 12,
                replacement: "Y".into(),
            },
        ];
        assert!(apply_redact_edits(&content, &overlap).is_err());
    }

    #[test]
    fn stream_use_ordering_picks_most_demanding() {
        assert_eq!(
            [StreamUse::None, StreamUse::TextOnly, StreamUse::Full]
                .into_iter()
                .max(),
            Some(StreamUse::Full)
        );
    }
}
