#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

//! Unified `RequestCoordinator` wiring built-in `niu-guardrails-basic`,
//! `PluginHookRegistry` filter/shadow hooks, external sidecar filters,
//! zero-TTFT sliding-window SSE placeholder restoration, and bounded
//! background settlement for non-streaming client disconnects.

use arc_swap::ArcSwap;
use axum::body::Body;
use futures_util::StreamExt;
use niu_guardrails::basic::BasicConfig;
use niu_guardrails::redact::restore as restore_text;
use niu_guardrails::streaming_restore::StreamingRestorer;
use niu_plugin_api::{
    CancellationSource, ExtensionContext, FailureMode, FilterDecision, FilterHook, FilterInput,
    FilterStage, PluginHookRegistry, PolicyBinding, PolicyBindingInput, PolicyStage,
    PrincipalContext, Protocol as PluginProtocol, ShadowEvent, ShadowObserver, ShadowStage,
    TenantContext, apply_redact_edits, validate_filter_decision,
};
use niu_plugin_guardrails_basic::BasicGuardrailsPlugin;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use uuid::Uuid;

const SHADOW_QUEUE_CAPACITY: usize = 1024;
const MAX_RECENT_OBSERVATIONS: usize = 200;

/// Safe, content-free metadata record for spot-checking filter/shadow activity.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservationRecord {
    pub timestamp_unix_ms: i64,
    pub workspace_id: Uuid,
    pub operation_id: Uuid,
    pub plugin_id: String,
    pub stage: String,
    pub decision: String,
    pub reason_code: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    pub dropped_prior_count: u64,
}

/// Workspace-level opt-in binding for an external filter/shadow sidecar.
/// Preserves `niu-imj` consent + versioned SHA-256 fingerprint requirements.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkspaceFilterBinding {
    pub filter_id: String,
    pub configuration_fingerprint: String,
    pub consent_to_external_processing: bool,
    pub mode: ExternalFilterMode,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExternalFilterMode {
    #[default]
    Shadow,
    Filter,
}

/// Runtime trait implemented by operator-configured external sidecars (Phase 1.3).
pub trait ExternalSidecar: Send + Sync {
    fn id(&self) -> &str;
    fn configuration_fingerprint(&self) -> &str;
    #[allow(dead_code)]
    fn mode(&self) -> ExternalFilterMode;
    fn failure_mode(&self) -> FailureMode;
    fn filter_hook(&self) -> Arc<dyn FilterHook>;
    fn shadow_observer(&self) -> Arc<dyn ShadowObserver>;
    fn circuit_status(&self) -> Value;
}

struct ShadowDispatch {
    observer: Arc<dyn ShadowObserver>,
    event: ShadowEvent,
    context: ExtensionContext,
}

pub struct PreDispatchOutcome {
    pub body: Value,
    pub restore_map: BTreeMap<String, String>,
    #[allow(dead_code)]
    pub observed_categories: Vec<String>,
    pub deny: Option<(String, String)>,
}

#[derive(Clone, Default)]
pub(crate) struct FilterSnapshot {
    pub revision: i64,
    pub basic: Arc<BasicGuardrailsPlugin>,
    pub workspace_basic_modes: HashMap<Uuid, BasicConfig>,
    pub sidecars: HashMap<String, Arc<dyn ExternalSidecar>>,
    pub workspace_bindings: HashMap<Uuid, Vec<WorkspaceFilterBinding>>,
}

/// Publish the entire configuration atomically, including removed bindings.
pub struct RequestCoordinator {
    pub(crate) snapshot: ArcSwap<FilterSnapshot>,
    pub(crate) refresh: tokio::sync::Mutex<()>,
    shadow_tx: Mutex<Option<mpsc::Sender<ShadowDispatch>>>,
    shadow_dropped: Arc<AtomicU64>,
    observed_events: AtomicU64,
    filter_denials: AtomicU64,
    filter_redactions: AtomicU64,
    recent: Mutex<VecDeque<ObservationRecord>>,
}

impl Default for RequestCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestCoordinator {
    pub fn new() -> Self {
        Self {
            snapshot: ArcSwap::from_pointee(FilterSnapshot::default()),
            refresh: tokio::sync::Mutex::new(()),
            shadow_tx: Mutex::new(None),
            shadow_dropped: Arc::new(AtomicU64::new(0)),
            observed_events: AtomicU64::new(0),
            filter_denials: AtomicU64::new(0),
            filter_redactions: AtomicU64::new(0),
            recent: Mutex::new(VecDeque::new()),
        }
    }

    #[cfg(test)]
    fn set_sidecars(&self, sidecars: HashMap<String, Arc<dyn ExternalSidecar>>) {
        let mut snapshot = (**self.snapshot.load()).clone();
        snapshot.sidecars = sidecars;
        self.snapshot.store(Arc::new(snapshot));
    }

    #[cfg(test)]
    fn set_workspace_bindings(&self, workspace_id: Uuid, bindings: Vec<WorkspaceFilterBinding>) {
        let mut snapshot = (**self.snapshot.load()).clone();
        snapshot.workspace_bindings.insert(workspace_id, bindings);
        self.snapshot.store(Arc::new(snapshot));
    }

    pub fn sidecar_statuses(&self) -> Vec<Value> {
        let snapshot = self.snapshot.load();
        let map = &snapshot.sidecars;
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        keys.into_iter()
            .filter_map(|k| map.get(k))
            .map(|s| s.circuit_status())
            .collect()
    }

    pub fn metrics_snapshot(&self) -> Value {
        let snapshot = self.snapshot.load();
        serde_json::json!({
            "observed_events": self.observed_events.load(Relaxed),
            "shadow_dropped": self.shadow_dropped.load(Relaxed),
            "filter_denials": self.filter_denials.load(Relaxed),
            "filter_redactions": self.filter_redactions.load(Relaxed),
            "revision":snapshot.revision,
            "active_sidecars": snapshot.sidecars.len(),
            "basic_default_mode": snapshot.basic.config().mode,
        })
    }

    pub fn recent_observations(&self, workspace_id: Option<Uuid>) -> Vec<ObservationRecord> {
        let Ok(guard) = self.recent.lock() else {
            return Vec::new();
        };
        guard
            .iter()
            .rev()
            .filter(|r| workspace_id.is_none_or(|ws| r.workspace_id == ws))
            .take(100)
            .cloned()
            .collect()
    }

    fn record_observation(&self, record: ObservationRecord) {
        self.observed_events.fetch_add(1, Relaxed);
        if let Ok(mut guard) = self.recent.lock() {
            while guard.len() >= MAX_RECENT_OBSERVATIONS {
                guard.pop_front();
            }
            guard.push_back(record);
        }
    }

    fn ensure_shadow_tx(&self) -> Option<mpsc::Sender<ShadowDispatch>> {
        let mut guard = self.shadow_tx.lock().ok()?;
        if let Some(tx) = guard.as_ref()
            && !tx.is_closed()
        {
            return Some(tx.clone());
        }
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let (tx, mut rx) = mpsc::channel::<ShadowDispatch>(SHADOW_QUEUE_CAPACITY);
        handle.spawn(async move {
            while let Some(job) = rx.recv().await {
                let deadline = job.context.deadline();
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    continue;
                }
                let _ =
                    tokio::time::timeout(remaining, job.observer.observe(job.event, &job.context))
                        .await;
            }
        });
        *guard = Some(tx.clone());
        Some(tx)
    }

    /// Enqueue a shadow observation without ever awaiting or applying backpressure.
    pub fn enqueue_shadow(
        &self,
        observer: Arc<dyn ShadowObserver>,
        event: ShadowEvent,
        context: ExtensionContext,
    ) {
        let Some(tx) = self.ensure_shadow_tx() else {
            self.shadow_dropped.fetch_add(1, Relaxed);
            return;
        };
        if tx
            .try_send(ShadowDispatch {
                observer,
                event,
                context,
            })
            .is_err()
        {
            self.shadow_dropped.fetch_add(1, Relaxed);
        }
    }

    /// Run `niu-guardrails-basic`, registered `PluginHookRegistry` filter hooks,
    /// and workspace-consented external sidecars ahead of upstream dispatch.
    #[allow(clippy::too_many_arguments)]
    pub async fn pre_dispatch(
        &self,
        scope: niu_storage::TenantScope,
        principal_id: Uuid,
        operation_id: Uuid,
        protocol: niu_guardrails::input::Protocol,
        model_alias: &str,
        body: Value,
        plugin_hooks: Option<&PluginHookRegistry>,
    ) -> PreDispatchOutcome {
        let Some(plugin_proto) = map_protocol(protocol) else {
            return PreDispatchOutcome {
                body,
                restore_map: BTreeMap::new(),
                observed_categories: Vec::new(),
                deny: None,
            };
        };

        let mut current = body;
        let mut restore_map = BTreeMap::new();
        let mut observed_categories = Vec::new();
        let now_ms = unix_ms();

        let snapshot = self.snapshot.load_full();
        let basic_plugin = snapshot
            .workspace_basic_modes
            .get(&scope.project_id)
            .cloned()
            .map(|c| Arc::new(BasicGuardrailsPlugin::new(c)))
            .unwrap_or_else(|| snapshot.basic.clone());

        let mut inline_hooks: Vec<(Arc<dyn FilterHook>, &'static str, bool)> = vec![(
            basic_plugin.clone(),
            "basic",
            basic_plugin.config().mode != niu_guardrails::basic::BasicMode::Observe,
        )];

        if let Some(registry) = plugin_hooks {
            for hook in registry.filter_hooks() {
                inline_hooks.push((
                    hook.clone(),
                    "plugin",
                    hook.manifest().failure_mode == FailureMode::FailClosed,
                ));
            }
            for obs in registry.shadow_observers() {
                if let (Ok(binding), Ok(ctx)) = (
                    make_binding(
                        &obs.manifest().id,
                        &obs.manifest().version,
                        PolicyStage::Request,
                        false,
                        plugin_proto,
                        model_alias,
                        Some(&current),
                        now_ms,
                        5_000,
                    ),
                    make_ctx(scope, principal_id, operation_id, Duration::from_secs(5)),
                ) {
                    let dropped = self.shadow_dropped.load(Relaxed);
                    self.enqueue_shadow(
                        obs.clone(),
                        ShadowEvent {
                            binding,
                            stage: ShadowStage::PreDispatch,
                            protocol: plugin_proto,
                            model_alias: model_alias.to_owned(),
                            payload: Some(current.clone()),
                            dropped_prior_count: dropped,
                        },
                        ctx,
                    );
                }
            }
        }

        // Consented external sidecars (requires explicit opt-in + exact SHA-256 fingerprint).
        if let Some(bindings) = snapshot.workspace_bindings.get(&scope.project_id).cloned() {
            let sidecars = &snapshot.sidecars;
            for b in bindings {
                if !b.consent_to_external_processing {
                    continue;
                }
                let Some(sidecar) = sidecars.get(&b.filter_id).cloned() else {
                    continue;
                };
                if sidecar.configuration_fingerprint() != b.configuration_fingerprint {
                    // Preserves `niu-imj`: stale fingerprint never dispatches silently.
                    self.record_observation(ObservationRecord {
                        timestamp_unix_ms: now_ms,
                        workspace_id: scope.project_id,
                        operation_id,
                        plugin_id: b.filter_id,
                        stage: "pre_dispatch".into(),
                        decision: "skipped_stale_fingerprint".into(),
                        reason_code: "configuration_fingerprint_mismatch".into(),
                        categories: Vec::new(),
                        dropped_prior_count: self.shadow_dropped.load(Relaxed),
                    });
                    continue;
                }
                match b.mode {
                    ExternalFilterMode::Shadow => {
                        if let (Ok(binding), Ok(ctx)) = (
                            make_binding(
                                sidecar.id(),
                                sidecar.configuration_fingerprint(),
                                PolicyStage::Request,
                                false,
                                plugin_proto,
                                model_alias,
                                Some(&current),
                                now_ms,
                                5_000,
                            ),
                            make_ctx(scope, principal_id, operation_id, Duration::from_secs(5)),
                        ) {
                            let dropped = self.shadow_dropped.load(Relaxed);
                            self.enqueue_shadow(
                                sidecar.shadow_observer(),
                                ShadowEvent {
                                    binding,
                                    stage: ShadowStage::PreDispatch,
                                    protocol: plugin_proto,
                                    model_alias: model_alias.to_owned(),
                                    payload: Some(current.clone()),
                                    dropped_prior_count: dropped,
                                },
                                ctx,
                            );
                        }
                    }
                    ExternalFilterMode::Filter => {
                        let hook = sidecar.filter_hook();
                        let required = sidecar.failure_mode() == FailureMode::FailClosed;
                        inline_hooks.push((hook, "sidecar", required));
                    }
                }
            }
        }

        // Preserve original-text evaluation so redaction cannot hide a block rule.
        let original_for_check = &current;
        let mut pending_edits = Vec::new();
        for (hook, _kind, required) in inline_hooks {
            let manifest = hook.manifest();
            let timeout = Duration::from_millis(u64::from(manifest.deadline_ms.clamp(1, 30_000)));
            let binding = make_binding(
                &manifest.id,
                &manifest.version,
                PolicyStage::Request,
                required,
                plugin_proto,
                model_alias,
                Some(original_for_check),
                now_ms,
                i64::from(manifest.deadline_ms.max(1_000)),
            );
            let (Ok(binding), Ok(ctx)) = (
                binding,
                make_ctx(scope, principal_id, operation_id, timeout),
            ) else {
                if required {
                    self.filter_denials.fetch_add(1, Relaxed);
                    return PreDispatchOutcome {
                        body: current,
                        restore_map,
                        observed_categories,
                        deny: Some((
                            "filter_unavailable".into(),
                            "A required workspace filter could not be prepared.".into(),
                        )),
                    };
                }
                continue;
            };
            let input = FilterInput {
                protocol: plugin_proto,
                model_alias: model_alias.to_owned(),
                stage: FilterStage::PreDispatch,
                binding,
                content: Some(original_for_check.clone()),
            };
            let res =
                tokio::time::timeout(timeout, hook.evaluate_filter(input.clone(), &ctx)).await;
            let bound = match res {
                Ok(Ok(b)) if validate_filter_decision(&input, &b, unix_ms()).is_ok() => b,
                _ => {
                    if required {
                        self.filter_denials.fetch_add(1, Relaxed);
                        return PreDispatchOutcome {
                            body: current,
                            restore_map,
                            observed_categories,
                            deny: Some((
                                "filter_unavailable".into(),
                                "A required workspace filter failed or timed out.".into(),
                            )),
                        };
                    }
                    self.record_observation(ObservationRecord {
                        timestamp_unix_ms: unix_ms(),
                        workspace_id: scope.project_id,
                        operation_id,
                        plugin_id: manifest.id.clone(),
                        stage: "pre_dispatch".into(),
                        decision: "fail_open".into(),
                        reason_code: "filter_error_or_timeout".into(),
                        categories: Vec::new(),
                        dropped_prior_count: self.shadow_dropped.load(Relaxed),
                    });
                    continue;
                }
            };
            match bound.decision {
                FilterDecision::Allow { .. } => {}
                FilterDecision::Observe {
                    reason_code,
                    categories,
                } => {
                    observed_categories.extend(categories.clone());
                    self.record_observation(ObservationRecord {
                        timestamp_unix_ms: unix_ms(),
                        workspace_id: scope.project_id,
                        operation_id,
                        plugin_id: manifest.id.clone(),
                        stage: "pre_dispatch".into(),
                        decision: "observe".into(),
                        reason_code,
                        categories,
                        dropped_prior_count: self.shadow_dropped.load(Relaxed),
                    });
                }
                FilterDecision::Redact {
                    reason_code,
                    categories,
                    edits,
                    restore_map: rm,
                } => {
                    observed_categories.extend(categories.clone());
                    pending_edits.extend(edits);
                    restore_map.extend(rm);
                    self.record_observation(ObservationRecord {
                        timestamp_unix_ms: unix_ms(),
                        workspace_id: scope.project_id,
                        operation_id,
                        plugin_id: manifest.id.clone(),
                        stage: "pre_dispatch".into(),
                        decision: "redact".into(),
                        reason_code,
                        categories,
                        dropped_prior_count: self.shadow_dropped.load(Relaxed),
                    });
                }
                FilterDecision::Deny {
                    reason_code,
                    message,
                } => {
                    self.filter_denials.fetch_add(1, Relaxed);
                    self.record_observation(ObservationRecord {
                        timestamp_unix_ms: unix_ms(),
                        workspace_id: scope.project_id,
                        operation_id,
                        plugin_id: manifest.id.clone(),
                        stage: "pre_dispatch".into(),
                        decision: "deny".into(),
                        reason_code: reason_code.clone(),
                        categories: Vec::new(),
                        dropped_prior_count: self.shadow_dropped.load(Relaxed),
                    });
                    return PreDispatchOutcome {
                        body: current,
                        restore_map,
                        observed_categories,
                        deny: Some((reason_code, message)),
                    };
                }
            }
        }

        if !pending_edits.is_empty() {
            let Ok(rewritten) = apply_redact_edits(&current, &pending_edits) else {
                self.filter_denials.fetch_add(1, Relaxed);
                return PreDispatchOutcome {
                    body: current,
                    restore_map,
                    observed_categories,
                    deny: Some((
                        "redaction_conflict".into(),
                        "Workspace redactions could not be applied safely.".into(),
                    )),
                };
            };
            current = rewritten;
            self.filter_redactions.fetch_add(1, Relaxed);
        }

        observed_categories.sort();
        observed_categories.dedup();
        PreDispatchOutcome {
            body: current,
            restore_map,
            observed_categories,
            deny: None,
        }
    }

    /// Notify consented shadow observers after upstream response completion (non-blocking).
    #[allow(clippy::too_many_arguments)]
    pub fn tap_post_response_shadow(
        &self,
        scope: niu_storage::TenantScope,
        principal_id: Uuid,
        operation_id: Uuid,
        protocol: niu_guardrails::input::Protocol,
        model_alias: &str,
        payload: Option<Value>,
        plugin_hooks: Option<&PluginHookRegistry>,
    ) {
        let Some(plugin_proto) = map_protocol(protocol) else {
            return;
        };
        let snapshot = self.snapshot.load_full();
        let now_ms = unix_ms();
        let dropped = self.shadow_dropped.load(Relaxed);

        if let Some(registry) = plugin_hooks {
            for obs in registry.shadow_observers() {
                if let (Ok(binding), Ok(ctx)) = (
                    make_binding(
                        &obs.manifest().id,
                        &obs.manifest().version,
                        PolicyStage::Response,
                        false,
                        plugin_proto,
                        model_alias,
                        payload.as_ref(),
                        now_ms,
                        5_000,
                    ),
                    make_ctx(scope, principal_id, operation_id, Duration::from_secs(5)),
                ) {
                    self.enqueue_shadow(
                        obs.clone(),
                        ShadowEvent {
                            binding,
                            stage: ShadowStage::PostResponse,
                            protocol: plugin_proto,
                            model_alias: model_alias.to_owned(),
                            payload: payload.clone(),
                            dropped_prior_count: dropped,
                        },
                        ctx,
                    );
                }
            }
        }
        if let Some(bindings) = snapshot.workspace_bindings.get(&scope.project_id).cloned() {
            let sidecars = &snapshot.sidecars;
            for b in bindings {
                if !b.consent_to_external_processing {
                    continue;
                }
                let Some(sidecar) = sidecars.get(&b.filter_id).cloned() else {
                    continue;
                };
                if sidecar.configuration_fingerprint() != b.configuration_fingerprint {
                    continue;
                }
                if let (Ok(binding), Ok(ctx)) = (
                    make_binding(
                        sidecar.id(),
                        sidecar.configuration_fingerprint(),
                        PolicyStage::Response,
                        false,
                        plugin_proto,
                        model_alias,
                        payload.as_ref(),
                        now_ms,
                        5_000,
                    ),
                    make_ctx(scope, principal_id, operation_id, Duration::from_secs(5)),
                ) {
                    self.enqueue_shadow(
                        sidecar.shadow_observer(),
                        ShadowEvent {
                            binding,
                            stage: ShadowStage::PostResponse,
                            protocol: plugin_proto,
                            model_alias: model_alias.to_owned(),
                            payload: payload.clone(),
                            dropped_prior_count: dropped,
                        },
                        ctx,
                    );
                }
            }
        }
    }
}

/// Restore placeholders in a completed JSON response body using the stateless `restore_map`.
pub fn restore_json_value(value: &mut Value, restore_map: &BTreeMap<String, String>) {
    if restore_map.is_empty() {
        return;
    }
    match value {
        Value::String(s) => {
            let restored = restore_text(s, restore_map);
            if restored != *s {
                *s = restored;
            }
        }
        Value::Array(items) => {
            for item in items {
                restore_json_value(item, restore_map);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if matches!(
                    k.as_str(),
                    "id" | "model" | "object" | "finish_reason" | "stop_reason" | "type" | "role"
                ) {
                    continue;
                }
                restore_json_value(v, restore_map);
            }
        }
        _ => {}
    }
}

/// Wrap an SSE response body with a zero-TTFT sliding-window `StreamingRestorer`.
/// Ordinary text flushes immediately; only trailing potential placeholder prefixes
/// are held until resolved or disproved. Handles OpenAI Chat, Responses, Anthropic
/// Messages, and Gemini `generateContent` SSE delta JSON frames.
pub fn wrap_sse_body_with_restorer(body: Body, restore_map: BTreeMap<String, String>) -> Body {
    if restore_map.is_empty() {
        return body;
    }
    let stream = body.into_data_stream();
    let transformed = futures_util::stream::unfold(
        (
            stream,
            StreamingRestorer::new(&restore_map),
            String::new(),
            false,
        ),
        |(mut stream, mut restorer, mut line_buf, done)| async move {
            if done {
                return None;
            }
            loop {
                match stream.next().await {
                    Some(Ok(bytes)) => {
                        line_buf.push_str(&String::from_utf8_lossy(&bytes));
                        let mut out = String::new();
                        while let Some(pos) = line_buf.find('\n') {
                            let line = line_buf[..=pos].to_owned();
                            line_buf.drain(..=pos);
                            out.push_str(&rewrite_sse_line(&line, &mut restorer, false));
                        }
                        if !out.is_empty() {
                            return Some((
                                Ok::<axum::body::Bytes, std::io::Error>(axum::body::Bytes::from(
                                    out,
                                )),
                                (stream, restorer, line_buf, false),
                            ));
                        }
                    }
                    Some(Err(err)) => {
                        return Some((
                            Err(std::io::Error::other(err.to_string())),
                            (stream, restorer, line_buf, true),
                        ));
                    }
                    None => {
                        let mut out = String::new();
                        if !line_buf.is_empty() {
                            out.push_str(&rewrite_sse_line(&line_buf, &mut restorer, true));
                            line_buf.clear();
                        }
                        let tail = restorer.finish();
                        if !tail.is_empty() {
                            // Flush any remaining held literal prefix at EOF.
                            let evt = serde_json::json!({ "choices": [{ "index": 0, "delta": { "content": tail } }] });
                            out.push_str(&format!("data: {evt}\n\n"));
                        }
                        if out.is_empty() {
                            return None;
                        }
                        return Some((
                            Ok(axum::body::Bytes::from(out)),
                            (stream, restorer, line_buf, true),
                        ));
                    }
                }
            }
        },
    );
    Body::from_stream(transformed)
}

fn rewrite_sse_line(line: &str, restorer: &mut StreamingRestorer, eof: bool) -> String {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let ending = &line[trimmed.len()..];
    let Some(raw_data) = trimmed.strip_prefix("data:") else {
        return line.to_owned();
    };
    let data = raw_data.trim_start();
    if data == "[DONE]" {
        let tail = restorer.finish();
        if tail.is_empty() {
            return line.to_owned();
        }
        let evt = serde_json::json!({ "choices": [{ "index": 0, "delta": { "content": tail } }] });
        return format!("data: {evt}\n\n{line}");
    }
    let Ok(mut json) = serde_json::from_str::<Value>(data) else {
        return line.to_owned();
    };
    let mut changed = false;
    // OpenAI Chat: choices[i].delta.content
    if let Some(choices) = json.get_mut("choices").and_then(Value::as_array_mut) {
        for choice in choices {
            if let Some(content) = choice
                .pointer("/delta/content")
                .and_then(Value::as_str)
                .map(str::to_owned)
            {
                let mut next = restorer.push(&content);
                if eof {
                    next.push_str(&restorer.finish());
                }
                if let Some(slot) = choice.pointer_mut("/delta/content") {
                    *slot = Value::String(next);
                    changed = true;
                }
            }
        }
    }
    // Anthropic Messages: delta.text
    if let Some(text) = json
        .pointer("/delta/text")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        let mut next = restorer.push(&text);
        if eof {
            next.push_str(&restorer.finish());
        }
        if let Some(slot) = json.pointer_mut("/delta/text") {
            *slot = Value::String(next);
            changed = true;
        }
    }
    // OpenAI Responses: output_text.delta
    if json.get("type").and_then(Value::as_str) == Some("response.output_text.delta")
        && let Some(delta) = json.get("delta").and_then(Value::as_str).map(str::to_owned)
    {
        let mut next = restorer.push(&delta);
        if eof {
            next.push_str(&restorer.finish());
        }
        json["delta"] = Value::String(next);
        changed = true;
    }
    if !changed {
        return line.to_owned();
    }
    serde_json::to_string(&json)
        .map(|s| format!("data: {s}{ending}"))
        .unwrap_or_else(|_| line.to_owned())
}

tokio::task_local! {
    static DISPATCHED: Arc<std::sync::atomic::AtomicBool>;
}

pub(crate) fn mark_dispatched() {
    let _ = DISPATCHED.try_with(|flag| flag.store(true, Relaxed));
}

/// Complete an already-dispatched **non-streaming** upstream call to settlement
/// even if the client disconnects before reading the response, bounded by `deadline`.
/// Never used for long SSE streams (which continue honoring upstream cancellation).
pub async fn run_to_end_non_stream<T, Fut>(
    tracker: tokio_util::task::TaskTracker,
    deadline: Instant,
    future: Fut,
) -> T
where
    T: Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    struct Guarded<T: Send + 'static> {
        tracker: tokio_util::task::TaskTracker,
        dispatched: Arc<std::sync::atomic::AtomicBool>,
        _pending: tokio_util::task::task_tracker::TaskTrackerToken,
        inner: Option<Pin<Box<dyn Future<Output = T> + Send + 'static>>>,
        deadline: Instant,
    }

    impl<T: Send + 'static> Future for Guarded<T> {
        type Output = T;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
            let Some(fut) = self.inner.as_mut() else {
                return Poll::Pending;
            };
            let out = futures_util::ready!(fut.as_mut().poll(cx));
            self.inner = None;
            Poll::Ready(out)
        }
    }

    impl<T: Send + 'static> Drop for Guarded<T> {
        fn drop(&mut self) {
            if let Some(fut) = self.inner.take()
                && !std::thread::panicking()
                && self.dispatched.load(Relaxed)
                && tokio::runtime::Handle::try_current().is_ok()
            {
                let remaining = self.deadline.saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    self.tracker.spawn(async move {
                        let _ = tokio::time::timeout(remaining, fut).await;
                    });
                }
            }
        }
    }

    let dispatched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    Guarded {
        inner: Some(Box::pin(DISPATCHED.scope(dispatched.clone(), future))),
        _pending: tracker.token(),
        tracker,
        dispatched,
        deadline,
    }
    .await
}

fn map_protocol(p: niu_guardrails::input::Protocol) -> Option<PluginProtocol> {
    match p {
        niu_guardrails::input::Protocol::Chat => Some(PluginProtocol::OpenAiChatV1),
        niu_guardrails::input::Protocol::Responses => Some(PluginProtocol::OpenAiResponsesV1),
        niu_guardrails::input::Protocol::Messages => Some(PluginProtocol::AnthropicMessagesV1),
        niu_guardrails::input::Protocol::Embeddings => Some(PluginProtocol::OpenAiEmbeddingsV1),
        niu_guardrails::input::Protocol::GenerateContent => {
            Some(PluginProtocol::GeminiGenerateContentV1beta)
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_binding(
    policy_id: &str,
    revision: &str,
    stage: PolicyStage,
    required: bool,
    protocol: PluginProtocol,
    model_alias: &str,
    content: Option<&Value>,
    issued_at_unix_ms: i64,
    ttl_ms: i64,
) -> Result<PolicyBinding, niu_plugin_api::ContractError> {
    PolicyBinding::for_input(PolicyBindingInput {
        policy_id,
        revision,
        stage,
        required,
        protocol,
        model_alias,
        content,
        issued_at_unix_ms,
        expires_at_unix_ms: issued_at_unix_ms.saturating_add(ttl_ms),
    })
}

fn make_ctx(
    scope: niu_storage::TenantScope,
    principal_id: Uuid,
    operation_id: Uuid,
    timeout: Duration,
) -> Result<ExtensionContext, niu_plugin_api::ContractError> {
    ExtensionContext::from_core(
        TenantContext::from_core(scope.organization_id, scope.project_id),
        PrincipalContext::from_core(principal_id, Vec::new()),
        operation_id,
        None,
        Instant::now() + timeout,
        CancellationSource::new().token(),
        format!("op-{operation_id}"),
    )
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use niu_plugin_api::{ExtensionManifest, NiuExtension};
    use serde_json::json;

    #[tokio::test]
    async fn sse_restorer_rewrites_split_placeholder_with_zero_stall() {
        let map = BTreeMap::from([("OPENAI_API_KEY-1".into(), "sk-live-secret123".into())]);
        let chunks = vec![
            Ok::<axum::body::Bytes, std::io::Error>(axum::body::Bytes::from(
                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi [OPENAI_\"}}]}\n\n",
            )),
            Ok(axum::body::Bytes::from(
                "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"API_KEY-1]!\"}}]}\n\n",
            )),
            Ok(axum::body::Bytes::from("data: [DONE]\n\n")),
        ];
        let body =
            wrap_sse_body_with_restorer(Body::from_stream(futures_util::stream::iter(chunks)), map);
        let collected = axum::body::to_bytes(body, 65_536).await.unwrap();
        let text = String::from_utf8(collected.to_vec()).unwrap();
        assert!(text.contains("sk-live-secret123!"));
        assert!(!text.contains("[OPENAI_API_KEY-1]"));
    }

    #[tokio::test]
    async fn dropped_non_stream_future_completes_in_background() {
        let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
        let task = tokio::spawn(run_to_end_non_stream(
            tokio_util::task::TaskTracker::new(),
            Instant::now() + Duration::from_secs(2),
            async move {
                mark_dispatched();
                tokio::time::sleep(Duration::from_millis(30)).await;
                let _ = tx.send(true);
            },
        ));
        tokio::time::sleep(Duration::from_millis(5)).await;
        task.abort();
        // Background guarded drop completes settlement work despite caller abort.
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), rx).await,
            Ok(Ok(true))
        );
    }

    #[tokio::test]
    async fn coordinator_default_basic_observes_without_mutating() {
        let coord = RequestCoordinator::new();
        let secret = format!("{}{}", "AKIA", "Q4XJ7NWL2ZK5TB3M");
        let body = json!({
            "model": "gpt-5",
            "messages": [{"role": "user", "content": format!("debug {secret}")}]
        });
        let outcome = coord
            .pre_dispatch(
                niu_storage::TenantScope {
                    organization_id: Uuid::new_v4(),
                    project_id: Uuid::new_v4(),
                },
                Uuid::new_v4(),
                Uuid::new_v4(),
                niu_guardrails::input::Protocol::Chat,
                "gpt-5",
                body.clone(),
                None,
            )
            .await;
        assert!(outcome.deny.is_none());
        assert_eq!(outcome.body, body);
        assert!(
            outcome
                .observed_categories
                .contains(&"secret:aws-access-token".to_owned())
        );
        assert!(!coord.recent_observations(None).is_empty());
    }

    struct StubSidecar {
        id: String,
        fp: String,
        mode: ExternalFilterMode,
        calls: Arc<AtomicU64>,
        delay_ms: u64,
    }

    impl NiuExtension for StubSidecar {
        fn manifest(&self) -> &ExtensionManifest {
            static MANIFEST: std::sync::OnceLock<ExtensionManifest> = std::sync::OnceLock::new();
            MANIFEST.get_or_init(|| ExtensionManifest {
                id: "stub-sidecar".into(),
                version: "1".into(),
                api_version: niu_plugin_api::PLUGIN_API_VERSION.into(),
                capabilities: vec![niu_plugin_api::ExtensionCapability::Policy],
                deadline_ms: 500,
                failure_mode: FailureMode::FailOpen,
            })
        }
    }

    impl FilterHook for StubSidecar {
        fn evaluate_filter<'a>(
            &'a self,
            input: FilterInput,
            _ctx: &'a ExtensionContext,
        ) -> niu_plugin_api::ExtensionFuture<'a, niu_plugin_api::BoundFilterDecision> {
            let calls = self.calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, Relaxed);
                Ok(niu_plugin_api::BoundFilterDecision {
                    binding: input.binding,
                    decision: FilterDecision::Allow {
                        reason_code: "stub_allow".into(),
                    },
                })
            })
        }
    }

    impl ShadowObserver for StubSidecar {
        fn observe<'a>(
            &'a self,
            _event: ShadowEvent,
            _ctx: &'a ExtensionContext,
        ) -> niu_plugin_api::ExtensionFuture<'a, ()> {
            let calls = self.calls.clone();
            let delay = self.delay_ms;
            Box::pin(async move {
                calls.fetch_add(1, Relaxed);
                tokio::time::sleep(Duration::from_millis(delay)).await;
                Ok(())
            })
        }
    }

    impl ExternalSidecar for StubSidecar {
        fn id(&self) -> &str {
            &self.id
        }
        fn configuration_fingerprint(&self) -> &str {
            &self.fp
        }
        fn mode(&self) -> ExternalFilterMode {
            self.mode
        }
        fn failure_mode(&self) -> FailureMode {
            FailureMode::FailOpen
        }
        fn filter_hook(&self) -> Arc<dyn FilterHook> {
            Arc::new(Self {
                id: self.id.clone(),
                fp: self.fp.clone(),
                mode: self.mode,
                calls: self.calls.clone(),
                delay_ms: self.delay_ms,
            })
        }
        fn shadow_observer(&self) -> Arc<dyn ShadowObserver> {
            Arc::new(Self {
                id: self.id.clone(),
                fp: self.fp.clone(),
                mode: self.mode,
                calls: self.calls.clone(),
                delay_ms: self.delay_ms,
            })
        }
        fn circuit_status(&self) -> Value {
            serde_json::json!({ "id": self.id, "state": "closed" })
        }
    }

    #[tokio::test]
    async fn stale_fingerprint_and_missing_consent_block_external_dispatch() {
        let coord = RequestCoordinator::new();
        let ws = Uuid::new_v4();
        let calls = Arc::new(AtomicU64::new(0));
        let sidecar = Arc::new(StubSidecar {
            id: "stub-sidecar".into(),
            fp: "a".repeat(64),
            mode: ExternalFilterMode::Filter,
            calls: calls.clone(),
            delay_ms: 0,
        });
        coord.set_sidecars(HashMap::from([(
            "stub-sidecar".into(),
            sidecar as Arc<dyn ExternalSidecar>,
        )]));
        // Stale fingerprint must never dispatch.
        coord.set_workspace_bindings(
            ws,
            vec![WorkspaceFilterBinding {
                filter_id: "stub-sidecar".into(),
                configuration_fingerprint: "b".repeat(64),
                consent_to_external_processing: true,
                mode: ExternalFilterMode::Filter,
            }],
        );
        let _ = coord
            .pre_dispatch(
                niu_storage::TenantScope {
                    organization_id: Uuid::new_v4(),
                    project_id: ws,
                },
                Uuid::new_v4(),
                Uuid::new_v4(),
                niu_guardrails::input::Protocol::Chat,
                "gpt-5",
                json!({ "messages": [{ "role": "user", "content": "hello" }] }),
                None,
            )
            .await;
        assert_eq!(calls.load(Relaxed), 0);

        // Missing consent must never dispatch even with matching fingerprint.
        coord.set_workspace_bindings(
            ws,
            vec![WorkspaceFilterBinding {
                filter_id: "stub-sidecar".into(),
                configuration_fingerprint: "a".repeat(64),
                consent_to_external_processing: false,
                mode: ExternalFilterMode::Filter,
            }],
        );
        let _ = coord
            .pre_dispatch(
                niu_storage::TenantScope {
                    organization_id: Uuid::new_v4(),
                    project_id: ws,
                },
                Uuid::new_v4(),
                Uuid::new_v4(),
                niu_guardrails::input::Protocol::Chat,
                "gpt-5",
                json!({ "messages": [{ "role": "user", "content": "hello" }] }),
                None,
            )
            .await;
        assert_eq!(calls.load(Relaxed), 0);
    }

    #[tokio::test]
    async fn slow_shadow_sidecar_never_adds_latency_to_pre_dispatch() {
        let coord = RequestCoordinator::new();
        let ws = Uuid::new_v4();
        let calls = Arc::new(AtomicU64::new(0));
        let sidecar = Arc::new(StubSidecar {
            id: "stub-sidecar".into(),
            fp: "c".repeat(64),
            mode: ExternalFilterMode::Shadow,
            calls: calls.clone(),
            delay_ms: 800,
        });
        coord.set_sidecars(HashMap::from([(
            "stub-sidecar".into(),
            sidecar as Arc<dyn ExternalSidecar>,
        )]));
        coord.set_workspace_bindings(
            ws,
            vec![WorkspaceFilterBinding {
                filter_id: "stub-sidecar".into(),
                configuration_fingerprint: "c".repeat(64),
                consent_to_external_processing: true,
                mode: ExternalFilterMode::Shadow,
            }],
        );
        let t0 = Instant::now();
        let outcome = coord
            .pre_dispatch(
                niu_storage::TenantScope {
                    organization_id: Uuid::new_v4(),
                    project_id: ws,
                },
                Uuid::new_v4(),
                Uuid::new_v4(),
                niu_guardrails::input::Protocol::Messages,
                "claude-sonnet-4-5",
                json!({
                    "tools": [{"name": "bash", "input_schema": {"type": "object"}}],
                    "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]
                }),
                None,
            )
            .await;
        assert!(t0.elapsed() < Duration::from_millis(200));
        assert!(outcome.deny.is_none());
    }
}
