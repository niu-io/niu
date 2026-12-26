//! Admin API (`/api/v1/admin/filters`) and workspace opt-in endpoints
//! (`/api/v1/workspaces/{workspace}/filters`) for external filter/shadow
//! sidecars and `niu-guardrails-basic` mode configuration.
//!
//! Enforces SSRF hardening (https or loopback http only, no userinfo/query/
//! fragment, `redirect: none`), single-flight half-open circuit breaker via
//! `niu_upstream::cooldown::CooldownTable`, explicit workspace consent and
//! SHA-256 `configuration_fingerprint` bindings (`niu-imj`), and zero raw
//! secret storage or disclosure.

use super::{
    AdminPermission, ApiError, AppState, HeaderMap, Json, State, TenantScope, Uuid, Value,
    authorize, json,
};
use crate::filter_coordinator::{ExternalFilterMode, ExternalSidecar, WorkspaceFilterBinding};
use crate::web::workspace_path::WorkspacePath;
use axum::extract::Path;
use niu_guardrails::basic::{BasicConfig, BasicMode};
use niu_plugin_api::{
    BoundFilterDecision, ExtensionCapability, ExtensionContext, ExtensionError, ExtensionFuture,
    ExtensionManifest, FailureMode, FilterDecision, FilterHook, FilterInput, FilterStage,
    NiuExtension, PLUGIN_API_VERSION, RedactEdit, ShadowEvent, ShadowObserver, ShadowStage,
    StreamUse,
};
use niu_storage::{ExternalFilterRecord, WorkspaceFilterBindingRecord};
use niu_upstream::cooldown::{Admission, CooldownTable, FailureClass};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

const SIDECAR_PROCESSING_REVISION: &str = "niu-external-filter-v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpsertFilterInput {
    id: String,
    display_name: String,
    provider_kind: String,
    endpoint: String,
    #[serde(default)]
    api_key_env: Option<String>,
    #[serde(default = "default_shadow")]
    default_mode: String,
    #[serde(default = "default_fail_open")]
    failure_mode: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default = "default_timeout_ms")]
    timeout_ms: i32,
    #[serde(default = "default_concurrency")]
    max_concurrency: i32,
    #[serde(default = "default_max_bytes")]
    max_request_bytes: i32,
    #[serde(default = "default_max_bytes")]
    max_response_bytes: i32,
}

fn default_shadow() -> String {
    "shadow".into()
}
fn default_fail_open() -> String {
    "fail_open".into()
}
fn default_timeout_ms() -> i32 {
    250
}
fn default_concurrency() -> i32 {
    16
}
fn default_max_bytes() -> i32 {
    262_144
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BasicModeInput {
    mode: BasicMode,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceBindingInput {
    mode: ExternalFilterMode,
    configuration_fingerprint: String,
    consent_to_external_processing: bool,
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes()[0]
            .is_ascii_lowercase()
            .then_some(())
            .or_else(|| id.as_bytes()[0].is_ascii_digit().then_some(()))
            .is_some()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn validate_endpoint(endpoint: &str) -> Result<(), &'static str> {
    let parsed = url::Url::parse(endpoint).map_err(|_| "Invalid endpoint URL")?;
    let host = parsed
        .host_str()
        .ok_or("Endpoint URL must include a host")?;
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && loopback) {
        return Err("Endpoint must use https, or http on loopback only");
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("Endpoint URL must not contain userinfo, query, or fragment");
    }
    Ok(())
}

fn compute_fingerprint(input: &UpsertFilterInput) -> String {
    let bytes = serde_json::to_vec(&(
        SIDECAR_PROCESSING_REVISION,
        &input.provider_kind,
        &input.endpoint,
        &input.default_mode,
        &input.failure_mode,
        input.timeout_ms,
        input.max_request_bytes,
        input.max_response_bytes,
    ))
    .unwrap_or_else(|_| SIDECAR_PROCESSING_REVISION.as_bytes().to_vec());
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn parse_mode(raw: &str) -> ExternalFilterMode {
    if raw == "filter" {
        ExternalFilterMode::Filter
    } else {
        ExternalFilterMode::Shadow
    }
}

fn parse_failure_mode(raw: &str) -> FailureMode {
    if raw == "fail_closed" {
        FailureMode::FailClosed
    } else {
        FailureMode::FailOpen
    }
}

fn parse_basic_mode(raw: &str) -> BasicMode {
    match raw {
        "redact" => BasicMode::Redact,
        "redact_restore" => BasicMode::RedactRestore,
        "block" => BasicMode::Block,
        _ => BasicMode::Observe,
    }
}

fn basic_mode_str(mode: BasicMode) -> &'static str {
    match mode {
        BasicMode::Observe => "observe",
        BasicMode::Redact => "redact",
        BasicMode::RedactRestore => "redact_restore",
        BasicMode::Block => "block",
    }
}

#[derive(Deserialize)]
struct EvaluateReply {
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

/// Built-in SSRF-hardened HTTP sidecar runner with single-flight circuit breaker.
pub struct HttpEvaluateSidecar {
    store: niu_storage::Store,
    revision: i64,
    record: ExternalFilterRecord,
    manifest: ExtensionManifest,
    http: reqwest::Client,
    slots: Arc<Semaphore>,
    circuit: Arc<CooldownTable>,
    requests: AtomicU64,
    errors: AtomicU64,
    circuit_open_skips: AtomicU64,
}

impl HttpEvaluateSidecar {
    fn new(
        record: ExternalFilterRecord,
        store: niu_storage::Store,
        revision: i64,
    ) -> Result<Self, &'static str> {
        validate_endpoint(&record.endpoint)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_millis(
                record.timeout_ms.clamp(10, 30_000) as u64
            ))
            // Never follow redirects carrying bearer credentials.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Could not construct sidecar HTTP client")?;
        let failure_mode = parse_failure_mode(&record.failure_mode);
        let manifest = ExtensionManifest {
            id: record.id.clone(),
            version: record.configuration_fingerprint[..12].to_owned(),
            api_version: PLUGIN_API_VERSION.into(),
            capabilities: vec![ExtensionCapability::Policy],
            deadline_ms: record.timeout_ms.clamp(10, 30_000) as u32,
            failure_mode,
        };
        Ok(Self {
            store,
            revision,
            slots: Arc::new(Semaphore::new(record.max_concurrency.clamp(1, 128) as usize)),
            record,
            manifest,
            http,
            circuit: Arc::new(CooldownTable::new(true)),
            requests: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            circuit_open_skips: AtomicU64::new(0),
        })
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
        if let Some(messages) = content.get("messages").and_then(Value::as_array) {
            for (idx, msg) in messages.iter().enumerate().rev() {
                if msg.get("role").and_then(Value::as_str) == Some("user")
                    && let Some(text) = msg.get("content").and_then(Value::as_str)
                {
                    return Some((format!("/messages/{idx}/content"), text.to_owned()));
                }
            }
        }
        if let Some(contents) = content.get("contents").and_then(Value::as_array) {
            for (index, item) in contents.iter().enumerate().rev() {
                if item
                    .get("role")
                    .and_then(Value::as_str)
                    .is_some_and(|role| role != "user")
                {
                    continue;
                }
                if let Some(parts) = item.get("parts").and_then(Value::as_array) {
                    for (part, value) in parts.iter().enumerate().rev() {
                        if let Some(text) = value.get("text").and_then(Value::as_str) {
                            return Some((
                                format!("/contents/{index}/parts/{part}/text"),
                                text.to_owned(),
                            ));
                        }
                    }
                }
            }
        }
        if let Some(s) = content.get("input").and_then(Value::as_str) {
            return Some(("/input".into(), s.to_owned()));
        }
        None
    }

    async fn evaluate_remote(
        &self,
        ctx: &ExtensionContext,
        apply_to: &str,
        text: &str,
    ) -> Result<EvaluateReply, &'static str> {
        let tenant = ctx.tenant();
        let scope = TenantScope {
            organization_id: tenant.organization_id(),
            project_id: tenant.project_id(),
        };
        let _permit = self.slots.try_acquire().map_err(|_| "capacity_exhausted")?;
        let consent = self
            .store
            .lock_filter_consent(
                scope,
                &self.record.id,
                &self.record.configuration_fingerprint,
                self.revision,
            )
            .await
            .map_err(|_| "consent_unavailable")?;
        let now = Self::now_ms();
        let probe_token = match self
            .circuit
            .check_or_claim_probe(&self.record.id, None, now)
        {
            Admission::Allowed => None,
            Admission::Probe { token } => Some(token),
            Admission::Blocked { .. } => {
                self.circuit_open_skips.fetch_add(1, Relaxed);
                return Err("circuit_open");
            }
        };
        let payload = serde_json::to_vec(&json!({ "apply_to": apply_to, "content": text }))
            .map_err(|_| "encode_error")?;
        if payload.len() > self.record.max_request_bytes as usize {
            if let Some(t) = probe_token {
                self.circuit.release_probe(&self.record.id, None, t);
            }
            return Err("request_limit");
        }
        self.requests.fetch_add(1, Relaxed);
        let mut req = self
            .http
            .post(&self.record.endpoint)
            .header("content-type", "application/json")
            .body(payload);
        if let Some(env_name) = self.record.api_key_env.as_deref()
            && let Ok(token) = std::env::var(env_name)
            && !token.trim().is_empty()
        {
            req = req.bearer_auth(token);
        }
        let response = req.send().await;
        drop(consent);
        let mut resp = match response {
            Ok(r) => r,
            Err(_) => {
                self.errors.fetch_add(1, Relaxed);
                self.circuit.record_failure(
                    &self.record.id,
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
            self.errors.fetch_add(1, Relaxed);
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
                &self.record.id,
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
            if buf.len().saturating_add(chunk.len()) > self.record.max_response_bytes as usize {
                if let Some(t) = probe_token {
                    self.circuit.release_probe(&self.record.id, None, t);
                }
                return Err("response_limit");
            }
            buf.extend_from_slice(&chunk);
        }
        let parsed: EvaluateReply = serde_json::from_slice(&buf).map_err(|_| {
            self.errors.fetch_add(1, Relaxed);
            if let Some(t) = probe_token {
                self.circuit.release_probe(&self.record.id, None, t);
            }
            "invalid_response"
        })?;
        self.circuit.clear(&self.record.id, None);
        Ok(parsed)
    }
}

impl NiuExtension for HttpEvaluateSidecar {
    fn manifest(&self) -> &ExtensionManifest {
        &self.manifest
    }
}

impl FilterHook for HttpEvaluateSidecar {
    fn stream_use(&self) -> StreamUse {
        StreamUse::None
    }

    fn evaluate_filter<'a>(
        &'a self,
        input: FilterInput,
        ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, BoundFilterDecision> {
        let apply_to = match input.stage {
            FilterStage::PreDispatch => "input",
            FilterStage::PostResponse => "output",
        };
        // Inline invocation is chosen by the workspace binding. Shadow invocations use observe().
        Box::pin(async move {
            let Some((pointer, text)) = input.content.as_ref().and_then(Self::extract_primary_text)
            else {
                return Ok(BoundFilterDecision {
                    binding: input.binding,
                    decision: FilterDecision::Allow {
                        reason_code: "sidecar_no_text".into(),
                    },
                });
            };
            let reply = self
                .evaluate_remote(ctx, apply_to, &text)
                .await
                .map_err(|code| ExtensionError::Rejected {
                    code: format!("sidecar_{code}"),
                    retryable: true,
                })?;
            let verdict = reply
                .action
                .as_deref()
                .or(reply.decision.as_deref())
                .unwrap_or("allow")
                .to_ascii_lowercase();
            let reason = reply
                .reason
                .unwrap_or_else(|| "Request blocked by external policy.".into())
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect::<String>();
            let decision = match verdict.as_str() {
                "allow" | "" => FilterDecision::Allow {
                    reason_code: "sidecar_allow".into(),
                },
                "detect_only" | "observe" => FilterDecision::Observe {
                    reason_code: "sidecar_observe".into(),
                    categories: reply.categories,
                },
                "redact" => {
                    if let Some(updated) = reply.updated_content
                        && updated != text
                    {
                        FilterDecision::Redact {
                            reason_code: "sidecar_redacted".into(),
                            categories: reply.categories,
                            edits: vec![RedactEdit {
                                json_pointer: pointer,
                                start_byte: 0,
                                end_byte: text.len(),
                                replacement: updated,
                            }],
                            restore_map: reply.restore,
                        }
                    } else {
                        FilterDecision::Allow {
                            reason_code: "sidecar_redact_noop".into(),
                        }
                    }
                }
                "hard_block" => FilterDecision::Deny {
                    reason_code: "sidecar_hard_block".into(),
                    message: reason,
                },
                "soft_block" => FilterDecision::Deny {
                    reason_code: "policy_soft_block".into(),
                    message: reason,
                },
                _ => FilterDecision::Observe {
                    reason_code: "sidecar_observe".into(),
                    categories: reply.categories,
                },
            };
            Ok(BoundFilterDecision {
                binding: input.binding,
                decision,
            })
        })
    }
}

impl ShadowObserver for HttpEvaluateSidecar {
    fn observe<'a>(
        &'a self,
        event: ShadowEvent,
        ctx: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, ()> {
        let apply_to = match event.stage {
            ShadowStage::PreDispatch => "input",
            ShadowStage::PostResponse => "output",
        };
        Box::pin(async move {
            if let Some((_, text)) = event.payload.as_ref().and_then(Self::extract_primary_text) {
                let _ = self.evaluate_remote(ctx, apply_to, &text).await;
            }
            Ok(())
        })
    }
}

struct ArcSidecar(Arc<HttpEvaluateSidecar>);

impl ExternalSidecar for ArcSidecar {
    fn id(&self) -> &str {
        &self.0.record.id
    }
    fn configuration_fingerprint(&self) -> &str {
        &self.0.record.configuration_fingerprint
    }
    fn mode(&self) -> ExternalFilterMode {
        parse_mode(&self.0.record.default_mode)
    }
    fn failure_mode(&self) -> FailureMode {
        parse_failure_mode(&self.0.record.failure_mode)
    }
    fn filter_hook(&self) -> Arc<dyn FilterHook> {
        self.0.clone()
    }
    fn shadow_observer(&self) -> Arc<dyn ShadowObserver> {
        self.0.clone()
    }
    fn circuit_status(&self) -> Value {
        let snaps = self.0.circuit.snapshots(HttpEvaluateSidecar::now_ms());
        let state = if snaps.is_empty() {
            "closed"
        } else if snaps.iter().any(|s| s.probing) {
            "half_open"
        } else {
            "open"
        };
        json!({
            "id": self.0.record.id,
            "state": state,
            "requests": self.0.requests.load(Relaxed),
            "errors": self.0.errors.load(Relaxed),
            "circuit_open_skips": self.0.circuit_open_skips.load(Relaxed),
        })
    }
}

/// Read the committed revision before every policy use, including on other
/// replicas. Never publish a partially read snapshot or merge in stale entries.
pub(crate) async fn reload_runtime(state: &AppState) -> Result<(), ApiError> {
    let store = &state.store;
    let coordinator = &state.filter_coordinator;
    let revision = store
        .filter_revision()
        .await
        .map_err(ApiError::from_store)?;
    if coordinator.snapshot.load().revision == revision {
        return Ok(());
    }
    let _guard = coordinator.refresh.lock().await;
    for _ in 0..3 {
        let revision = store
            .filter_revision()
            .await
            .map_err(ApiError::from_store)?;
        if coordinator.snapshot.load().revision == revision {
            return Ok(());
        }
        let (mode, records, bindings, modes) = tokio::try_join!(
            store.platform_basic_guardrail_mode(),
            store.list_external_filters(),
            store.list_all_workspace_filter_bindings(),
            store.list_all_workspace_basic_guardrail_modes()
        )
        .map_err(ApiError::from_store)?;
        let config = |mode: &str| BasicConfig {
            mode: parse_basic_mode(mode),
            ..BasicConfig::default()
        };
        let mut snapshot = crate::filter_coordinator::FilterSnapshot {
            revision,
            basic: Arc::new(niu_plugin_guardrails_basic::BasicGuardrailsPlugin::new(
                config(&mode),
            )),
            ..Default::default()
        };
        for rec in records.into_iter().filter(|r| r.enabled) {
            let id = rec.id.clone();
            let sidecar = HttpEvaluateSidecar::new(rec, store.clone(), revision)
                .map_err(|_| ApiError::unavailable())?;
            snapshot
                .sidecars
                .insert(id, Arc::new(ArcSidecar(Arc::new(sidecar))));
        }
        for b in bindings {
            snapshot
                .workspace_bindings
                .entry(b.project_id)
                .or_default()
                .push(WorkspaceFilterBinding {
                    filter_id: b.filter_id,
                    configuration_fingerprint: b.configuration_fingerprint,
                    consent_to_external_processing: b.consent_to_external_processing,
                    mode: parse_mode(&b.mode),
                });
        }
        for m in modes {
            snapshot
                .workspace_basic_modes
                .insert(m.project_id, config(&m.mode));
        }
        if store
            .filter_revision()
            .await
            .map_err(ApiError::from_store)?
            == revision
        {
            coordinator.snapshot.store(Arc::new(snapshot));
            return Ok(());
        }
    }
    Err(ApiError::unavailable())
}

async fn require_installation_admin(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, ApiError> {
    let auth = authorize(state, headers, AdminPermission::ManageOperators).await?;
    if !matches!(auth, crate::state::AdminAuthorization::Installation) {
        return Err(ApiError::forbidden());
    }
    Ok("installation".into())
}

async fn require_workspace_access(
    state: &AppState,
    headers: &HeaderMap,
    scope: TenantScope,
    perm: AdminPermission,
) -> Result<String, ApiError> {
    let auth = authorize(state, headers, perm).await?;
    if !auth.permits_project(scope) {
        return Err(ApiError::forbidden());
    }
    Ok(match auth {
        crate::state::AdminAuthorization::Installation => "installation".into(),
        crate::state::AdminAuthorization::Operator(op) => format!("operator:{}", op.id),
    })
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/filters",
///   "method": "get",
///   "operation": {
///     "operationId": "listAdminExternalFilters",
///     "summary": "List external guardrail sidecars, built-in mode, and runtime metrics",
///     "description": "Requires installation-level administrator authority. Returns the active default mode for niu-guardrails-basic, bounded in-memory filter/shadow runtime metrics, and configured external sidecars with circuit-breaker snapshots. Never returns raw sidecar bearer tokens (only api_key_env variable names).",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "External sidecars, default basic mode, and runtime metrics",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["basic_default_mode", "metrics", "filters", "stored_revision", "applied_revision"],
///                   "properties": {
///                     "stored_revision": { "type": "integer", "format": "int64", "minimum": 1 },
///                     "applied_revision": { "type": "integer", "format": "int64", "minimum": 1 },
///                     "basic_default_mode": {
///                       "type": "string",
///                       "enum": ["observe", "redact_restore", "redact", "block"]
///                     },
///                     "metrics": {
///                       "type": "object",
///                       "required": [
///                         "observed_events",
///                         "shadow_dropped",
///                         "filter_denials",
///                         "filter_redactions",
///                         "active_sidecars",
///                         "basic_default_mode"
///                       ],
///                       "properties": {
///                         "revision": { "type": "integer", "format": "int64", "minimum": 1 },
///                         "observed_events": { "type": "integer", "format": "int64", "minimum": 0 },
///                         "shadow_dropped": { "type": "integer", "format": "int64", "minimum": 0 },
///                         "filter_denials": { "type": "integer", "format": "int64", "minimum": 0 },
///                         "filter_redactions": { "type": "integer", "format": "int64", "minimum": 0 },
///                         "active_sidecars": { "type": "integer", "format": "int64", "minimum": 0 },
///                         "basic_default_mode": {
///                           "type": "string",
///                           "enum": ["observe", "redact_restore", "redact", "block"]
///                         }
///                       }
///                     },
///                     "filters": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": [
///                           "id",
///                           "display_name",
///                           "provider_kind",
///                           "endpoint",
///                           "api_key_env",
///                           "default_mode",
///                           "failure_mode",
///                           "enabled",
///                           "timeout_ms",
///                           "max_concurrency",
///                           "max_request_bytes",
///                           "max_response_bytes",
///                           "configuration_fingerprint",
///                           "circuit_status"
///                         ],
///                         "properties": {
///                           "id": { "type": "string" },
///                           "display_name": { "type": "string" },
///                           "provider_kind": { "type": "string", "enum": ["openguardrails", "http_evaluate"] },
///                           "endpoint": { "type": "string", "format": "uri" },
///                           "api_key_env": { "type": ["string", "null"] },
///                           "default_mode": { "type": "string", "enum": ["shadow", "filter"] },
///                           "failure_mode": { "type": "string", "enum": ["fail_open", "fail_closed"] },
///                           "enabled": { "type": "boolean" },
///                           "timeout_ms": { "type": "integer", "minimum": 10, "maximum": 30000 },
///                           "max_concurrency": { "type": "integer", "minimum": 1, "maximum": 128 },
///                           "max_request_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304 },
///                           "max_response_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304 },
///                           "configuration_fingerprint": { "type": "string", "pattern": "^[0-9a-f]{64}$" },
///                           "circuit_status": {
///                             "type": ["object", "null"],
///                             "properties": {
///                               "id": { "type": "string" },
///                               "state": { "type": "string", "enum": ["closed", "half_open", "open"] },
///                               "requests": { "type": "integer", "format": "int64", "minimum": 0 },
///                               "errors": { "type": "integer", "format": "int64", "minimum": 0 },
///                               "circuit_open_skips": { "type": "integer", "format": "int64", "minimum": 0 }
///                             }
///                           }
///                         }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Installation administrator authority required" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn list_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let _ = require_installation_admin(&state, &headers).await?;
    reload_runtime(&state).await?;
    let records = state
        .store
        .list_external_filters()
        .await
        .map_err(|_| ApiError::unavailable())?;
    let statuses: HashMap<String, Value> = state
        .filter_coordinator
        .sidecar_statuses()
        .into_iter()
        .filter_map(|v| {
            let id = v.get("id").and_then(Value::as_str)?.to_owned();
            Some((id, v))
        })
        .collect();
    let filters: Vec<Value> = records
        .into_iter()
        .map(|r| {
            let status = statuses.get(&r.id).cloned();
            json!({
                "id": r.id,
                "display_name": r.display_name,
                "provider_kind": r.provider_kind,
                "endpoint": r.endpoint,
                "api_key_env": r.api_key_env,
                "default_mode": r.default_mode,
                "failure_mode": r.failure_mode,
                "enabled": r.enabled,
                "timeout_ms": r.timeout_ms,
                "max_concurrency": r.max_concurrency,
                "max_request_bytes": r.max_request_bytes,
                "max_response_bytes": r.max_response_bytes,
                "configuration_fingerprint": r.configuration_fingerprint,
                "circuit_status": status,
            })
        })
        .collect();
    let metrics = state.filter_coordinator.metrics_snapshot();
    let stored_revision = state
        .store
        .filter_revision()
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({
        "data": {
            "basic_default_mode": metrics["basic_default_mode"],
            "stored_revision":stored_revision,
            "applied_revision":metrics["revision"],
            "metrics": metrics,
            "filters": filters,
        }
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/filters",
///   "method": "post",
///   "operation": {
///     "operationId": "upsertAdminExternalFilter",
///     "summary": "Create or update an operator-configured external sidecar",
///     "description": "Requires installation-level administrator authority. Validates the identifier, provider kind, SSRF-hardened endpoint (https or loopback http without userinfo, query, or fragment), bounds, and optional api_key_env variable name. Computes a deterministic SHA-256 configuration_fingerprint and reloads the runtime coordinator. Body limit is 16 KiB.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["id", "display_name", "provider_kind", "endpoint"],
///             "properties": {
///               "id": { "type": "string", "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$" },
///               "display_name": { "type": "string", "minLength": 1, "maxLength": 120 },
///               "provider_kind": { "type": "string", "enum": ["openguardrails", "http_evaluate"] },
///               "endpoint": { "type": "string", "format": "uri" },
///               "api_key_env": { "type": ["string", "null"], "minLength": 1, "maxLength": 128, "pattern": "^[A-Za-z0-9_]+$" },
///               "default_mode": { "type": "string", "enum": ["shadow", "filter"], "default": "shadow" },
///               "failure_mode": { "type": "string", "enum": ["fail_open", "fail_closed"], "default": "fail_open" },
///               "enabled": { "type": "boolean", "default": false },
///               "timeout_ms": { "type": "integer", "minimum": 10, "maximum": 30000, "default": 250 },
///               "max_concurrency": { "type": "integer", "minimum": 1, "maximum": 128, "default": 16 },
///               "max_request_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304, "default": 262144 },
///               "max_response_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304, "default": 262144 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "External sidecar saved and runtime reloaded",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "id",
///                     "display_name",
///                     "provider_kind",
///                     "endpoint",
///                     "api_key_env",
///                     "default_mode",
///                     "failure_mode",
///                     "enabled",
///                     "timeout_ms",
///                     "max_concurrency",
///                     "max_request_bytes",
///                     "max_response_bytes",
///                     "configuration_fingerprint"
///                   ],
///                   "properties": {
///                     "id": { "type": "string" },
///                     "display_name": { "type": "string" },
///                     "provider_kind": { "type": "string", "enum": ["openguardrails", "http_evaluate"] },
///                     "endpoint": { "type": "string", "format": "uri" },
///                     "api_key_env": { "type": ["string", "null"] },
///                     "default_mode": { "type": "string", "enum": ["shadow", "filter"] },
///                     "failure_mode": { "type": "string", "enum": ["fail_open", "fail_closed"] },
///                     "enabled": { "type": "boolean" },
///                     "timeout_ms": { "type": "integer", "minimum": 10, "maximum": 30000 },
///                     "max_concurrency": { "type": "integer", "minimum": 1, "maximum": 128 },
///                     "max_request_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304 },
///                     "max_response_bytes": { "type": "integer", "minimum": 1024, "maximum": 4194304 },
///                     "configuration_fingerprint": { "type": "string", "pattern": "^[0-9a-f]{64}$" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid filter identifier, endpoint URL, provider kind, mode, limits, or api_key_env" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Installation administrator authority required" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn upsert_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpsertFilterInput>,
) -> Result<Json<Value>, ApiError> {
    let _ = require_installation_admin(&state, &headers).await?;
    if !valid_id(&input.id) {
        return Err(ApiError::invalid_request("Invalid filter identifier"));
    }
    if input.display_name.trim().is_empty() || input.display_name.len() > 120 {
        return Err(ApiError::invalid_request("Invalid display name"));
    }
    if !matches!(
        input.provider_kind.as_str(),
        "openguardrails" | "http_evaluate"
    ) {
        return Err(ApiError::invalid_request("Unsupported provider kind"));
    }
    validate_endpoint(&input.endpoint).map_err(ApiError::invalid_request)?;
    if !matches!(input.default_mode.as_str(), "shadow" | "filter") {
        return Err(ApiError::invalid_request("Invalid default mode"));
    }
    if !matches!(input.failure_mode.as_str(), "fail_open" | "fail_closed") {
        return Err(ApiError::invalid_request("Invalid failure mode"));
    }
    if !(10..=30_000).contains(&input.timeout_ms)
        || !(1..=128).contains(&input.max_concurrency)
        || !(1_024..=4_194_304).contains(&input.max_request_bytes)
        || !(1_024..=4_194_304).contains(&input.max_response_bytes)
    {
        return Err(ApiError::invalid_request("Sidecar limits out of bounds"));
    }
    if let Some(ref env_name) = input.api_key_env
        && (env_name.trim().is_empty()
            || env_name.len() > 128
            || !env_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    {
        return Err(ApiError::invalid_request(
            "Invalid api_key_env variable name",
        ));
    }
    let fingerprint = compute_fingerprint(&input);
    let record = ExternalFilterRecord {
        id: input.id,
        display_name: input.display_name.trim().to_owned(),
        provider_kind: input.provider_kind,
        endpoint: input.endpoint,
        api_key_env: input.api_key_env.map(|s| s.trim().to_owned()),
        default_mode: input.default_mode,
        failure_mode: input.failure_mode,
        enabled: input.enabled,
        timeout_ms: input.timeout_ms,
        max_concurrency: input.max_concurrency,
        max_request_bytes: input.max_request_bytes,
        max_response_bytes: input.max_response_bytes,
        configuration_fingerprint: fingerprint,
    };
    let saved = state
        .store
        .upsert_external_filter(&record)
        .await
        .map_err(|_| ApiError::unavailable())?;
    reload_runtime(&state).await?;
    Ok(Json(json!({ "data": saved })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/filters/{filter}",
///   "method": "delete",
///   "operation": {
///     "operationId": "deleteAdminExternalFilter",
///     "summary": "Delete an external guardrail sidecar",
///     "description": "Requires installation-level administrator authority. Removes the sidecar definition from storage and reloads the runtime coordinator. Returns 404 when the sidecar does not exist.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "filter",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "External sidecar deleted",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["deleted", "id"],
///                   "properties": {
///                     "deleted": { "type": "boolean", "const": true },
///                     "id": { "type": "string" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Installation administrator authority required" },
///       "404": { "description": "External sidecar not found" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn delete_admin(
    State(state): State<AppState>,
    Path(filter_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let _ = require_installation_admin(&state, &headers).await?;
    let removed = state
        .store
        .delete_external_filter(&filter_id)
        .await
        .map_err(|_| ApiError::unavailable())?;
    if !removed {
        return Err(ApiError::not_found());
    }
    reload_runtime(&state).await?;
    Ok(Json(
        json!({ "data": { "deleted": true, "id": filter_id } }),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/filters/basic",
///   "method": "put",
///   "operation": {
///     "operationId": "setAdminBasicGuardrailsMode",
///     "summary": "Set installation default mode for niu-guardrails-basic",
///     "description": "Requires installation-level administrator authority. Updates the installation default mode used by the built-in niu-guardrails-basic plugin when a workspace has not configured an explicit override. Body limit is 4 KiB.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["mode"],
///             "properties": {
///               "mode": {
///                 "type": "string",
///                 "enum": ["observe", "redact_restore", "redact", "block"]
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Installation default basic guardrails mode updated",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["mode"],
///                   "properties": {
///                     "mode": {
///                       "type": "string",
///                       "enum": ["observe", "redact_restore", "redact", "block"]
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid mode payload" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Installation administrator authority required" }
///     }
///   }
/// }
/// ```
pub async fn set_basic_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<BasicModeInput>,
) -> Result<Json<Value>, ApiError> {
    let _ = require_installation_admin(&state, &headers).await?;
    state
        .store
        .set_platform_basic_guardrail_mode(basic_mode_str(input.mode))
        .await
        .map_err(ApiError::from_store)?;
    reload_runtime(&state).await?;
    Ok(Json(
        json!({ "data": { "mode": basic_mode_str(input.mode) } }),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/filters/observations",
///   "method": "get",
///   "operation": {
///     "operationId": "listAdminFilterObservations",
///     "summary": "Read recent content-free filter and shadow observation metadata",
///     "description": "Requires installation-level administrator authority. Returns up to the 100 most recent content-free observation metadata records from the in-memory ring buffer. Never includes raw prompts, completions, secrets, or restore maps.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Recent content-free observation metadata",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": [
///                       "timestamp_unix_ms",
///                       "workspace_id",
///                       "operation_id",
///                       "plugin_id",
///                       "stage",
///                       "decision",
///                       "reason_code",
///                       "dropped_prior_count"
///                     ],
///                     "properties": {
///                       "timestamp_unix_ms": { "type": "integer", "format": "int64" },
///                       "workspace_id": { "type": "string", "format": "uuid" },
///                       "operation_id": { "type": "string", "format": "uuid" },
///                       "plugin_id": { "type": "string" },
///                       "stage": { "type": "string" },
///                       "decision": { "type": "string" },
///                       "reason_code": { "type": "string" },
///                       "categories": {
///                         "type": "array",
///                         "items": { "type": "string" }
///                       },
///                       "dropped_prior_count": { "type": "integer", "format": "int64", "minimum": 0 }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Installation administrator authority required" }
///     }
///   }
/// }
/// ```
pub async fn observations_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let _ = require_installation_admin(&state, &headers).await?;
    Ok(Json(json!({
        "data": state.filter_coordinator.recent_observations(None)
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/filters",
///   "method": "get",
///   "operation": {
///     "operationId": "listWorkspaceFilters",
///     "summary": "List built-in mode and consented external sidecars for a workspace",
///     "description": "Requires workspace read access. Returns the workspace's effective niu-guardrails-basic mode and enabled external sidecars with consent status and whether the stored configuration_fingerprint matches the current sidecar revision.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string" },
///         "description": "Workspace UUID or readable slug."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Workspace basic mode and external sidecar bindings",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["basic_mode", "filters"],
///                   "properties": {
///                     "basic_mode": {
///                       "type": "string",
///                       "enum": ["observe", "redact_restore", "redact", "block"]
///                     },
///                     "filters": {
///                       "type": "array",
///                       "items": {
///                         "type": "object",
///                         "required": [
///                           "id",
///                           "display_name",
///                           "provider_kind",
///                           "default_mode",
///                           "configuration_fingerprint",
///                           "enabled",
///                           "mode",
///                           "consent_to_external_processing",
///                           "stale_fingerprint"
///                         ],
///                         "properties": {
///                           "id": { "type": "string" },
///                           "display_name": { "type": "string" },
///                           "provider_kind": { "type": "string", "enum": ["openguardrails", "http_evaluate"] },
///                           "default_mode": { "type": "string", "enum": ["shadow", "filter"] },
///                           "configuration_fingerprint": { "type": "string", "pattern": "^[0-9a-f]{64}$" },
///                           "enabled": { "type": "boolean" },
///                           "mode": { "type": "string", "enum": ["shadow", "filter"] },
///                           "consent_to_external_processing": { "type": "boolean" },
///                           "stale_fingerprint": { "type": "boolean" }
///                         }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Workspace read access required" },
///       "404": { "description": "Workspace not found" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn list_workspace(
    State(state): State<AppState>,
    WorkspacePath((organization_id, project_id)): WorkspacePath<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let scope = TenantScope {
        organization_id,
        project_id,
    };
    let _ = require_workspace_access(&state, &headers, scope, AdminPermission::Read).await?;
    let available = state
        .store
        .list_external_filters()
        .await
        .map_err(|_| ApiError::unavailable())?;
    let bindings = state
        .store
        .list_workspace_filter_bindings(scope)
        .await
        .map_err(|_| ApiError::unavailable())?;
    let binding_map: HashMap<String, WorkspaceFilterBindingRecord> = bindings
        .into_iter()
        .map(|b| (b.filter_id.clone(), b))
        .collect();
    let basic_mode = state
        .store
        .get_workspace_basic_guardrail_mode(scope)
        .await
        .map_err(|_| ApiError::unavailable())?
        .unwrap_or(
            state
                .store
                .platform_basic_guardrail_mode()
                .await
                .map_err(ApiError::from_store)?,
        );
    let items: Vec<Value> = available
        .into_iter()
        .filter(|f| f.enabled)
        .map(|f| {
            let b = binding_map.get(&f.id);
            let stale = b.is_some_and(|bind| bind.configuration_fingerprint != f.configuration_fingerprint);
            json!({
                "id": f.id,
                "display_name": f.display_name,
                "provider_kind": f.provider_kind,
                "default_mode": f.default_mode,
                "configuration_fingerprint": f.configuration_fingerprint,
                "enabled": b.is_some_and(|bind| bind.consent_to_external_processing && !stale),
                "mode": b.map(|bind| bind.mode.as_str()).unwrap_or(f.default_mode.as_str()),
                "consent_to_external_processing": b.is_some_and(|bind| bind.consent_to_external_processing),
                "stale_fingerprint": stale,
            })
        })
        .collect();
    Ok(Json(json!({
        "data": {
            "basic_mode": basic_mode,
            "filters": items,
        }
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/filters/basic",
///   "method": "put",
///   "operation": {
///     "operationId": "setWorkspaceBasicGuardrailsMode",
///     "summary": "Override niu-guardrails-basic mode for a workspace",
///     "description": "Requires workspace write access. Persists the workspace's niu-guardrails-basic mode override and updates the lock-free runtime coordinator immediately. Body limit is 4 KiB.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string" },
///         "description": "Workspace UUID or readable slug."
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["mode"],
///             "properties": {
///               "mode": {
///                 "type": "string",
///                 "enum": ["observe", "redact_restore", "redact", "block"]
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Workspace basic guardrails mode updated",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["basic_mode"],
///                   "properties": {
///                     "basic_mode": {
///                       "type": "string",
///                       "enum": ["observe", "redact_restore", "redact", "block"]
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid mode payload" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Workspace write access required" },
///       "404": { "description": "Workspace not found" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn set_basic_workspace(
    State(state): State<AppState>,
    WorkspacePath((organization_id, project_id)): WorkspacePath<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<BasicModeInput>,
) -> Result<Json<Value>, ApiError> {
    let scope = TenantScope {
        organization_id,
        project_id,
    };
    let _ = require_workspace_access(&state, &headers, scope, AdminPermission::Write).await?;
    state
        .store
        .set_workspace_basic_guardrail_mode(scope, basic_mode_str(input.mode))
        .await
        .map_err(|_| ApiError::unavailable())?;
    reload_runtime(&state).await?;
    Ok(Json(
        json!({ "data": { "basic_mode": basic_mode_str(input.mode) } }),
    ))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/filters/{filter}",
///   "method": "put",
///   "operation": {
///     "operationId": "bindWorkspaceExternalFilter",
///     "summary": "Opt a workspace into an external sidecar with explicit consent and SHA-256 fingerprint",
///     "description": "Requires workspace write access. Enforces explicit external processing consent (consent_to_external_processing must be true) and rejects disabled sidecars or stale/mismatched configuration_fingerprint values. Persists the binding and reloads the runtime coordinator. Body limit is 4 KiB.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string" },
///         "description": "Workspace UUID or readable slug."
///       },
///       {
///         "name": "filter",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "mode",
///               "configuration_fingerprint",
///               "consent_to_external_processing"
///             ],
///             "properties": {
///               "mode": { "type": "string", "enum": ["shadow", "filter"] },
///               "configuration_fingerprint": { "type": "string", "pattern": "^[0-9a-f]{64}$" },
///               "consent_to_external_processing": { "type": "boolean" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Workspace external sidecar binding saved",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "organization_id",
///                     "project_id",
///                     "filter_id",
///                     "mode",
///                     "configuration_fingerprint",
///                     "consent_to_external_processing",
///                     "consented_by"
///                   ],
///                   "properties": {
///                     "organization_id": { "type": "string", "format": "uuid" },
///                     "project_id": { "type": "string", "format": "uuid" },
///                     "filter_id": { "type": "string" },
///                     "mode": { "type": "string", "enum": ["shadow", "filter"] },
///                     "configuration_fingerprint": { "type": "string", "pattern": "^[0-9a-f]{64}$" },
///                     "consent_to_external_processing": { "type": "boolean" },
///                     "consented_by": { "type": "string" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Missing explicit consent, disabled sidecar, or mismatched configuration fingerprint" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Workspace write access required" },
///       "404": { "description": "Workspace or external sidecar not found" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn bind_workspace(
    State(state): State<AppState>,
    WorkspacePath((organization_id, project_id, filter_id)): WorkspacePath<(Uuid, Uuid, String)>,
    headers: HeaderMap,
    Json(input): Json<WorkspaceBindingInput>,
) -> Result<Json<Value>, ApiError> {
    let scope = TenantScope {
        organization_id,
        project_id,
    };
    let actor = require_workspace_access(&state, &headers, scope, AdminPermission::Write).await?;
    if !input.consent_to_external_processing {
        return Err(ApiError::invalid_request(
            "Explicit external processing consent is required",
        ));
    }
    let Some(filter) = state
        .store
        .get_external_filter(&filter_id)
        .await
        .map_err(|_| ApiError::unavailable())?
    else {
        return Err(ApiError::not_found());
    };
    if !filter.enabled {
        return Err(ApiError::invalid_request("External filter is disabled"));
    }
    // Preserves `niu-imj`: reject stale or mismatched configuration fingerprints.
    if input.configuration_fingerprint != filter.configuration_fingerprint {
        return Err(ApiError::invalid_request(
            "Configuration fingerprint does not match the current sidecar revision",
        ));
    }
    let mode_str = match input.mode {
        ExternalFilterMode::Shadow => "shadow",
        ExternalFilterMode::Filter => "filter",
    };
    let record = WorkspaceFilterBindingRecord {
        organization_id,
        project_id,
        filter_id: filter_id.clone(),
        mode: mode_str.into(),
        configuration_fingerprint: input.configuration_fingerprint,
        consent_to_external_processing: true,
        consented_by: actor,
    };
    state
        .store
        .upsert_workspace_filter_binding(&record)
        .await
        .map_err(|_| ApiError::unavailable())?;
    reload_runtime(&state).await?;
    Ok(Json(json!({ "data": record })))
}

/// ```openapi
/// {
///   "path": "/api/v1/workspaces/{workspace}/filters/{filter}",
///   "method": "delete",
///   "operation": {
///     "operationId": "unbindWorkspaceExternalFilter",
///     "summary": "Remove a workspace's opt-in binding to an external sidecar",
///     "description": "Requires workspace write access. Deletes the workspace's opt-in binding for the given external sidecar (idempotent) and updates the lock-free runtime coordinator immediately.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "name": "workspace",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string" },
///         "description": "Workspace UUID or readable slug."
///       },
///       {
///         "name": "filter",
///         "in": "path",
///         "required": true,
///         "schema": { "type": "string", "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Workspace external sidecar binding removed",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": ["deleted", "id"],
///                   "properties": {
///                     "deleted": { "type": "boolean", "const": true },
///                     "id": { "type": "string" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Workspace write access required" },
///       "404": { "description": "Workspace not found" },
///       "503": { "description": "Storage temporarily unavailable" }
///     }
///   }
/// }
/// ```
pub async fn unbind_workspace(
    State(state): State<AppState>,
    WorkspacePath((organization_id, project_id, filter_id)): WorkspacePath<(Uuid, Uuid, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let scope = TenantScope {
        organization_id,
        project_id,
    };
    let _ = require_workspace_access(&state, &headers, scope, AdminPermission::Write).await?;
    let _ = state
        .store
        .delete_workspace_filter_binding(scope, &filter_id)
        .await
        .map_err(|_| ApiError::unavailable())?;
    reload_runtime(&state).await?;
    Ok(Json(
        json!({ "data": { "deleted": true, "id": filter_id } }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ssrf_and_fingerprints_deterministically() {
        assert!(validate_endpoint("https://guard.example.com/api/guardrails/evaluate").is_ok());
        assert!(validate_endpoint("http://127.0.0.1:8080/api/guardrails/evaluate").is_ok());
        assert!(validate_endpoint("http://evil.example.com/api/guardrails/evaluate").is_err());
        assert!(validate_endpoint("https://user:pass@guard.example.com/eval").is_err());
        assert!(validate_endpoint("https://guard.example.com/eval?redirect=http://x").is_err());

        let base = UpsertFilterInput {
            id: "openguardrails".into(),
            display_name: "OpenGuardrails".into(),
            provider_kind: "openguardrails".into(),
            endpoint: "http://127.0.0.1:8080/api/guardrails/evaluate".into(),
            api_key_env: None,
            default_mode: "shadow".into(),
            failure_mode: "fail_open".into(),
            enabled: true,
            timeout_ms: 250,
            max_concurrency: 16,
            max_request_bytes: 262_144,
            max_response_bytes: 262_144,
        };
        let fp1 = compute_fingerprint(&base);
        assert_eq!(fp1.len(), 64);
        assert_eq!(fp1, compute_fingerprint(&base));
        let mut changed = UpsertFilterInput {
            endpoint: "http://127.0.0.1:9090/eval".into(),
            ..base
        };
        assert_ne!(fp1, compute_fingerprint(&changed));
        changed.endpoint = "http://127.0.0.1:8080/api/guardrails/evaluate".into();
        assert_eq!(fp1, compute_fingerprint(&changed));
    }
}
