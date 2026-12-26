//! Bounded protocol-specific SSE inspection; customer output excludes supplier commercial metadata.
mod generate_content;
pub(crate) mod messages;
pub(crate) mod output_policy;
use crate::{admission::GatewayWrites, usage::UsageAttempt};
use axum::body::{Body, Bytes};
use futures_util::{Stream, StreamExt};
pub use generate_content::{GenerateContentOutputValidator, tracked_generate_content_body};
pub(crate) use generate_content::{parse_usage_metadata, sanitize_buffered_response};
pub use messages::tracked_messages_body;
use niu_storage::TenantScope;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

#[derive(Default)]
pub struct ChatEvidence {
    responses: bool,
    responses_validator: Option<crate::native_responses::ResponsesOutputValidator>,
    structured: Option<crate::structured_stream::StructuredStream>,
    line: Vec<u8>,
    data: Vec<u8>,
    skip_lf: bool,
    first_line: bool,
    started: bool,
    event_bytes: usize,
    error_event: bool,
    pub done: bool,
    has_output: bool,
    usage: Option<(u64, u64)>,
    ambiguous_usage: bool,
    token_categories: Option<niu_storage::RequestTokenCategories>,
    categories_seen: bool,
    ambiguous_categories: bool,
    provider_model: Option<String>,
    conflicting_provider_model: bool,
    completion_id: Option<String>,
    conflicting_completion_id: bool,
    finish_choices: BTreeMap<u32, Option<niu_storage::RequestFinishReason>>,
    ambiguous_finish: bool,
}

pub(super) fn sanitize_upstream_completion_id(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    (!trimmed.is_empty() && trimmed.len() <= 200 && !trimmed.chars().any(char::is_control))
        .then(|| trimmed.to_owned())
}

pub(super) fn observe_completion_id_slot(
    slot: &mut Option<String>,
    conflicting: &mut bool,
    raw: Option<&str>,
) {
    let Some(id) = sanitize_upstream_completion_id(raw) else {
        return;
    };
    match slot.as_deref() {
        None => *slot = Some(id),
        Some(existing) if existing == id => {}
        Some(_) => *conflicting = true,
    }
}

impl ChatEvidence {
    fn observe_response_event(&mut self, value: &Value) -> Result<(), &'static str> {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or("Responses event has no type")?;
        if matches!(kind, "error" | "response.failed") {
            return Err("upstream returned a Responses error event");
        }
        // Capture real upstream `response.id` as soon as it arrives (e.g.
        // `response.created` / `response.in_progress` / `response.completed`)
        // and refuse to bind conflicting IDs across events in one stream.
        if let Some(response_obj) = value.get("response").and_then(Value::as_object) {
            observe_completion_id_slot(
                &mut self.completion_id,
                &mut self.conflicting_completion_id,
                response_obj.get("id").and_then(Value::as_str),
            );
        }
        if matches!(
            kind,
            "response.output_text.delta"
                | "response.refusal.delta"
                | "response.function_call_arguments.delta"
                | "response.reasoning_summary_text.delta"
                | "response.reasoning_text.delta"
        ) {
            let delta = value
                .get("delta")
                .and_then(Value::as_str)
                .ok_or("invalid Responses output delta")?;
            self.has_output |= !delta.is_empty();
        }
        if kind == "response.output_item.added"
            && value.pointer("/item/type").and_then(Value::as_str) == Some("function_call")
        {
            self.has_output = true;
        }
        if !matches!(kind, "response.completed" | "response.incomplete") {
            return Ok(());
        }
        let response = &value["response"];
        let status = if kind == "response.completed" {
            "completed"
        } else {
            "incomplete"
        };
        if response["object"] != "response"
            || response["status"] != status
            || response["id"]
                .as_str()
                .is_none_or(|id| id.trim().is_empty())
            || response.get("error").is_some_and(|error| !error.is_null())
            || !response.get("output").is_some_and(Value::is_array)
        {
            return Err("invalid Responses terminal envelope");
        }
        let usage = &response["usage"];
        self.usage = usage["input_tokens"]
            .as_u64()
            .zip(usage["output_tokens"].as_u64())
            .filter(|(a, b)| *a <= i64::MAX as u64 && *b <= i64::MAX as u64)
            .filter(|(a, b)| {
                usage
                    .get("total_tokens")
                    .is_none_or(|v| a.checked_add(*b) == v.as_u64())
            });
        self.token_categories = self.usage.and_then(|totals| {
            niu_storage::RequestTokenCategories::from_responses_usage(usage, totals)
        });
        self.provider_model = response["model"]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty() && v.len() <= 200 && !v.chars().any(char::is_control))
            .map(str::to_owned);
        observe_completion_id_slot(
            &mut self.completion_id,
            &mut self.conflicting_completion_id,
            response["id"].as_str(),
        );
        if let Some(choices) = niu_storage::RequestChoiceFinish::from_responses_response(response) {
            for choice in choices {
                self.finish_choices
                    .insert(choice.index, Some(choice.reason));
            }
        }
        // Faithful transport: never mark a valid completed Responses envelope
        // as invalid output or confiscate billed tokens on offline schema checks.
        let _ = &self.responses_validator;
        self.done = true;
        Ok(())
    }

    pub fn finish_reasons(&self) -> Option<Vec<niu_storage::RequestChoiceFinish>> {
        if !self.done || self.ambiguous_finish || self.finish_choices.is_empty() {
            return None;
        }
        self.finish_choices
            .iter()
            .map(|(&index, &reason)| {
                Some(niu_storage::RequestChoiceFinish {
                    index,
                    reason: reason?,
                })
            })
            .collect()
    }

    fn observe_finish_reasons(&mut self, value: &Value) {
        let Some(choices) = value.get("choices") else {
            return;
        };
        let Some(choices) = choices.as_array() else {
            self.ambiguous_finish = true;
            return;
        };
        if choices.len() > 128 {
            self.ambiguous_finish = true;
            return;
        }
        let mut event_indexes = BTreeSet::new();
        for choice in choices {
            let Some(index) = choice
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
            else {
                self.ambiguous_finish = true;
                continue;
            };
            if !event_indexes.insert(index) {
                self.ambiguous_finish = true;
            }
            if !self.finish_choices.contains_key(&index) && self.finish_choices.len() >= 128 {
                self.ambiguous_finish = true;
                continue;
            }
            let previous = self.finish_choices.entry(index).or_insert(None);
            let delta = &choice["delta"];
            let new_output = ["content", "reasoning", "reasoning_content", "refusal"]
                .iter()
                .any(|field| {
                    delta[*field]
                        .as_str()
                        .is_some_and(|value| !value.is_empty())
                })
                || delta["tool_calls"]
                    .as_array()
                    .is_some_and(|calls| !calls.is_empty())
                || delta["function_call"]
                    .as_object()
                    .is_some_and(|call| !call.is_empty());
            if previous.is_some() && new_output {
                self.ambiguous_finish = true;
            }
            if let Some(reason) = choice.get("finish_reason").filter(|v| !v.is_null()) {
                match serde_json::from_value::<niu_storage::RequestFinishReason>(reason.clone()) {
                    Ok(reason) if previous.is_none_or(|prior| prior == reason) => {
                        *previous = Some(reason)
                    }
                    _ => self.ambiguous_finish = true,
                }
            }
        }
    }

    pub fn token_categories(&self) -> Option<niu_storage::RequestTokenCategories> {
        if self.ambiguous_usage || self.ambiguous_categories {
            None
        } else {
            self.token_categories
        }
    }
    pub fn usage(&self) -> Option<(u64, u64)> {
        if self.ambiguous_usage {
            None
        } else {
            self.usage
        }
    }

    pub fn provider_model(&self) -> Option<&str> {
        if self.conflicting_provider_model {
            None
        } else {
            self.provider_model.as_deref()
        }
    }

    pub fn completion_id(&self) -> Option<&str> {
        if self.conflicting_completion_id {
            None
        } else {
            self.completion_id.as_deref()
        }
    }

    pub fn has_conflicting_completion_id(&self) -> bool {
        self.conflicting_completion_id
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        for &byte in bytes {
            if self.done {
                break;
            }
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            if !self.started {
                self.started = true;
                self.first_line = true;
            }
            self.event_bytes += 1;
            if self.event_bytes > crate::customer_response::sse_event_limit(self.responses) {
                return Err("upstream SSE event exceeds inspection limit");
            }
            if byte == b'\r' || byte == b'\n' {
                self.finish_line()?;
                self.skip_lf = byte == b'\r';
            } else {
                self.line.push(byte);
            }
        }
        Ok(())
    }

    fn finish_line(&mut self) -> Result<(), &'static str> {
        let mut owned = std::mem::take(&mut self.line);
        let line = if self.first_line {
            owned.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&owned)
        } else {
            &owned
        };
        self.first_line = false;
        let is_empty = line.is_empty();
        if !is_empty && !line.starts_with(b":") {
            let split = line.iter().position(|&b| b == b':').unwrap_or(line.len());
            let field = &line[..split];
            let value = if split < line.len() {
                &line[split + 1..]
            } else {
                &[]
            };
            let value = value.strip_prefix(b" ").unwrap_or(value);
            if field == b"data" {
                self.data.extend_from_slice(value);
                self.data.push(b'\n');
            }
            if field == b"event" {
                self.error_event = value == b"error";
            }
        }
        owned.clear();
        if owned.capacity() > 65_536 {
            owned.shrink_to(65_536);
        }
        self.line = owned;
        if is_empty {
            self.event_bytes = 0;
            if self.error_event {
                return Err("upstream returned an SSE error event");
            }
            if self.data.is_empty() {
                return Ok(());
            }
            self.data.pop(); // Remove the final newline appended to data fields.
            if self.data == b"[DONE]" {
                if self.responses {
                    return Err("Responses stream ended without a response terminal event");
                }
                self.done = true;
                self.data.clear();
                self.data.shrink_to_fit();
                return Ok(());
            }
            let value: Value =
                serde_json::from_slice(&self.data).map_err(|_| "invalid upstream SSE JSON")?;
            self.data.clear();
            if self.data.capacity() > 65_536 {
                self.data.shrink_to(65_536);
            }
            if self.responses {
                return self.observe_response_event(&value);
            }
            if !value.is_object() || value.get("error").is_some() {
                return Err("invalid upstream chat event");
            }
            observe_completion_id_slot(
                &mut self.completion_id,
                &mut self.conflicting_completion_id,
                value.get("id").and_then(Value::as_str),
            );
            if let Some(reported) = value.get("model") {
                match reported.as_str().map(str::trim).filter(|model| {
                    !model.is_empty()
                        && model.len() <= 200
                        && model.chars().all(|character| !character.is_control())
                }) {
                    Some(model) => match self.provider_model.as_deref() {
                        Some(previous) if previous != model => {
                            self.conflicting_provider_model = true;
                        }
                        None => self.provider_model = Some(model.to_owned()),
                        _ => {}
                    },
                    None => {
                        self.conflicting_provider_model = true;
                    }
                }
            }
            if let Some(usage) = value.get("usage").filter(|v| !v.is_null()) {
                let observed = usage["prompt_tokens"]
                    .as_u64()
                    .zip(usage["completion_tokens"].as_u64())
                    .filter(|(a, b)| *a <= i64::MAX as u64 && *b <= i64::MAX as u64)
                    .filter(|(a, b)| {
                        usage.get("total_tokens").is_none_or(|reported| {
                            a.checked_add(*b)
                                .is_some_and(|total| reported.as_u64() == Some(total))
                        })
                    });
                match observed {
                    Some(current) if self.usage.is_none_or(|prior| prior == current) => {
                        self.usage = Some(current);
                        let categories =
                            niu_storage::RequestTokenCategories::from_openai_usage(usage, current);
                        if self.categories_seen && self.token_categories != categories {
                            self.ambiguous_categories = true;
                        }
                        self.categories_seen = true;
                        self.token_categories = categories;
                    }
                    _ => self.ambiguous_usage = true,
                }
            }
            if let Some(structured) = &mut self.structured {
                structured.observe(&value);
            }
            self.observe_finish_reasons(&value);
            self.has_output |=
                value
                    .get("choices")
                    .and_then(Value::as_array)
                    .is_some_and(|choices| {
                        choices.iter().any(|choice| {
                            let delta = &choice["delta"];
                            ["content", "reasoning", "reasoning_content", "refusal"]
                                .iter()
                                .any(|field| delta[*field].as_str().is_some_and(|v| !v.is_empty()))
                                || delta["tool_calls"]
                                    .as_array()
                                    .is_some_and(|v| !v.is_empty())
                        })
                    });
            self.error_event = false;
        }
        Ok(())
    }
}

pub struct StreamAttempt {
    pub store: niu_storage::Store,
    pub gateway_writes: GatewayWrites,
    pub diagnostic_writes: tokio_util::task::TaskTracker,
    pub scope: TenantScope,
    pub id: Uuid,
    pub priced: bool,
    pub usage: UsageAttempt,
    pub failures: Arc<AtomicU64>,
}

struct StreamCompletion {
    usage: Option<(u64, u64)>,
    provider_model: Option<String>,
    completion_id: Option<String>,
    token_categories: Option<niu_storage::RequestTokenCategories>,
    modality_details: Vec<niu_storage::ModalityTokenDetail>,
    finish_reasons: Option<Vec<niu_storage::RequestChoiceFinish>>,
    invalid_output: bool,
}

impl From<&ChatEvidence> for StreamCompletion {
    fn from(evidence: &ChatEvidence) -> Self {
        Self {
            usage: evidence.usage(),
            provider_model: evidence.provider_model().map(str::to_owned),
            completion_id: evidence.completion_id().map(str::to_owned),
            token_categories: evidence.token_categories(),
            modality_details: Vec::new(),
            finish_reasons: evidence.finish_reasons(),
            invalid_output: false,
        }
    }
}

impl StreamAttempt {
    /// Protocol inspection supplies evidence; this boundary owns durable completion.
    /// Spawning onto `diagnostic_writes` before awaiting ensures that if the
    /// downstream HTTP client disconnects while completion is being persisted
    /// (after `PendingStreamAttempt::take()` has already consumed the drop guard),
    /// the database write runs to completion instead of being cancelled mid-flight.
    async fn complete(self, observation: impl Into<StreamCompletion>) {
        self.complete_observation(observation.into()).await;
    }

    async fn complete_observation(self, observation: StreamCompletion) {
        let writes = self.diagnostic_writes.clone();
        let _ = writes.spawn(self.persist_observation(observation)).await;
    }

    async fn persist_observation(self, observation: StreamCompletion) {
        let StreamCompletion {
            usage,
            provider_model,
            completion_id,
            token_categories,
            modality_details,
            finish_reasons,
            invalid_output,
        } = observation;
        if let Some(cid) = completion_id.as_deref()
            && self
                .store
                .save_attempt_completion_id(self.scope, self.id, cid)
                .await
                .is_err()
        {
            tracing::warn!(attempt_id = %self.id, "stream completion_id could not be saved");
        }
        if !modality_details.is_empty()
            && self
                .store
                .save_request_modality_token_details(self.id, &modality_details)
                .await
                .is_err()
        {
            tracing::warn!(attempt_id = %self.id, "stream modality token details could not be saved before settlement");
        }
        let result = if self.priced {
            self.gateway_writes
                .complete_priced(crate::admission::PricedGatewayCompletion {
                    finish_reasons,
                    scope: self.scope,
                    attempt_id: self.id,
                    usage,
                    provider_model,
                    token_categories,
                })
                .await
        } else {
            self.gateway_writes
                .complete_unpriced(niu_storage::GatewayCompletion {
                    finish_reasons,
                    scope: self.scope,
                    attempt_id: self.id,
                    usage,
                    provider_model,
                    token_categories,
                })
                .await
        };
        if result.is_err() {
            tracing::error!(attempt_id = %self.id, priced = self.priced,
                "stream completion writer is unavailable; durable execution and reservations remain unresolved");
        }
        if invalid_output {
            self.failures.fetch_add(1, Ordering::Relaxed);
            if self
                .store
                .save_request_failure(
                    self.scope,
                    self.id,
                    niu_storage::RequestFailure {
                        kind: niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                        upstream_http_status: None,
                        transport_phase: None,
                    },
                )
                .await
                .is_err()
            {
                tracing::error!(attempt_id = %self.id, "structured stream delivery failure could not be saved");
            }
        }
        if let Some((prompt, completion)) = usage {
            self.usage
                .report(&json!({"prompt_tokens": prompt, "completion_tokens": completion}));
        }
    }
}

/// Once completion or an explicit upstream failure takes the context, dropping
/// the body must not create a competing classification. If partial provider
/// usage was already observed before client disconnect, settle those observed
/// tokens; otherwise record `ResponseStreamCancelled` so the unused reservation
/// releases promptly without permanently freezing customer balance.
struct PendingStreamAttempt {
    _pending: tokio_util::task::task_tracker::TaskTrackerToken,
    next_renewal: std::time::Instant,
    attempt: Option<StreamAttempt>,
    observed: Option<StreamCompletion>,
    observed_completion_id: Option<String>,
    conflicting_completion_id: bool,
}
impl PendingStreamAttempt {
    fn new(attempt: StreamAttempt) -> Self {
        Self {
            _pending: attempt.diagnostic_writes.token(),
            next_renewal: std::time::Instant::now() + std::time::Duration::from_secs(60),
            attempt: Some(attempt),
            observed: None,
            observed_completion_id: None,
            conflicting_completion_id: false,
        }
    }

    fn take(&mut self) -> Option<StreamAttempt> {
        self.observed = None;
        self.observed_completion_id = None;
        self.conflicting_completion_id = false;
        self.attempt.take()
    }

    fn take_for_failure(&mut self) -> Option<(StreamAttempt, Option<String>)> {
        let completion_id = if self.conflicting_completion_id {
            None
        } else {
            self.observed_completion_id.take()
        };
        self.observed = None;
        self.conflicting_completion_id = false;
        self.attempt.take().map(|ctx| (ctx, completion_id))
    }

    // Called as each protocol processes incoming chunks. No timer renews a
    // disconnected, abandoned or stalled stream.
    fn sync_completion_id(&mut self, completion_id: Option<&str>, conflicting: bool) {
        let now = std::time::Instant::now();
        if now >= self.next_renewal
            && let Some(ctx) = &self.attempt
        {
            self.next_renewal = now + std::time::Duration::from_secs(60);
            let (store, scope, id) = (ctx.store.clone(), ctx.scope, ctx.id);
            ctx.diagnostic_writes.spawn(async move {
                if store.record_stream_activity(scope, id).await.is_err() {
                    tracing::warn!(attempt_id = %id, "stream activity renewal failed");
                }
            });
        }
        if conflicting {
            self.conflicting_completion_id = true;
            self.observed_completion_id = None;
            if let Some(obs) = self.observed.as_mut() {
                obs.completion_id = None;
            }
            return;
        }
        if let Some(cid) = completion_id {
            observe_completion_id_slot(
                &mut self.observed_completion_id,
                &mut self.conflicting_completion_id,
                Some(cid),
            );
            if self.conflicting_completion_id {
                self.observed_completion_id = None;
                if let Some(obs) = self.observed.as_mut() {
                    obs.completion_id = None;
                }
            }
        }
    }

    fn record_partial_usage(&mut self, mut observation: StreamCompletion) {
        if let Some(cid) = observation.completion_id.as_deref() {
            self.sync_completion_id(Some(cid), false);
        }
        if self.conflicting_completion_id {
            observation.completion_id = None;
        } else if observation.completion_id.is_none() {
            observation.completion_id = self.observed_completion_id.clone();
        }
        if observation.usage.is_some() {
            self.observed = Some(observation);
        }
    }
}
impl Drop for PendingStreamAttempt {
    fn drop(&mut self) {
        if let Some(context) = self.attempt.take() {
            let writes = context.diagnostic_writes.clone();
            let completion_id = if self.conflicting_completion_id {
                None
            } else {
                self.observed_completion_id.take()
            };
            if let Some(mut observation) = self.observed.take() {
                observation.completion_id = if self.conflicting_completion_id {
                    None
                } else {
                    completion_id.or(observation.completion_id)
                };
                writes.spawn(context.persist_observation(observation));
            } else {
                writes.spawn(persist_stream_failure_inner(
                    context,
                    niu_storage::RequestFailureKind::ResponseStreamCancelled,
                    completion_id,
                ));
            }
        }
    }
}

async fn persist_stream_failure(
    context: StreamAttempt,
    kind: niu_storage::RequestFailureKind,
    completion_id: Option<String>,
) {
    let writes = context.diagnostic_writes.clone();
    let _ = writes
        .spawn(persist_stream_failure_inner(context, kind, completion_id))
        .await;
}

async fn persist_stream_failure_inner(
    context: StreamAttempt,
    kind: niu_storage::RequestFailureKind,
    completion_id: Option<String>,
) {
    // Preserve any verified real upstream completion_id already delivered
    // before mid-stream disconnect/failure without affecting failure billing.
    if let Some(cid) = completion_id.as_deref()
        && context
            .store
            .save_attempt_completion_id(context.scope, context.id, cid)
            .await
            .is_err()
    {
        tracing::warn!(attempt_id = %context.id, "stream failure completion_id could not be saved");
    }
    // This helper runs only after upstream response headers were accepted.
    // A body timeout is therefore a request-phase failure, never a connect one.
    let transport_phase = (kind == niu_storage::RequestFailureKind::UpstreamTimeout)
        .then_some(niu_storage::RequestTransportPhase::Request);
    context.failures.fetch_add(1, Ordering::Relaxed);
    if context
        .store
        .save_request_failure(
            context.scope,
            context.id,
            niu_storage::RequestFailure {
                kind,
                upstream_http_status: None,
                transport_phase,
            },
        )
        .await
        .is_err()
    {
        tracing::error!(attempt_id = %context.id, "stream failure observation could not be saved");
    }
}

/// Cancellation drops the upstream stream and leaves durable uncertainty.
/// Terminal usage evidence is queued after dispatch intent has been committed;
/// a priced request retains its durable budget hold until settlement finishes.
pub fn tracked_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    structured: Option<crate::structured_stream::StructuredStream>,
    output_policy: Option<output_policy::BufferedOutputPolicy>,
    observation: Option<output_policy::StreamOutputObservation>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    if let Some(policy) = output_policy {
        return buffered_protocol_body(
            upstream,
            attempt,
            false,
            Some(public_model),
            None,
            policy,
            observation,
        );
    }
    tracked_protocol_body(
        upstream,
        attempt,
        false,
        Some(public_model),
        structured,
        None,
        observation,
    )
}

pub fn tracked_responses_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    public_model: String,
    responses_validator: Option<crate::native_responses::ResponsesOutputValidator>,
    output_policy: Option<output_policy::BufferedOutputPolicy>,
    observation: Option<output_policy::StreamOutputObservation>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    if let Some(policy) = output_policy {
        return buffered_protocol_body(
            upstream,
            attempt,
            true,
            Some(public_model),
            responses_validator,
            policy,
            observation,
        );
    }
    tracked_protocol_body(
        upstream,
        attempt,
        true,
        Some(public_model),
        None,
        responses_validator,
        observation,
    )
}

/// Polling remains lazy: disconnecting drops PendingStreamAttempt and the
/// shared buffer permit. No upstream output reaches the client before the
/// terminal evidence and the required immutable policy decision are handled.
fn buffered_protocol_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    responses: bool,
    public_model: Option<String>,
    responses_validator: Option<crate::native_responses::ResponsesOutputValidator>,
    policy: output_policy::BufferedOutputPolicy,
    observation: Option<output_policy::StreamOutputObservation>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let mut observation = observation.map(|callback| {
        output_policy::ObservationState::new(
            responses,
            callback,
            attempt.diagnostic_writes.clone(),
            false,
        )
    });
    let mut pending = PendingStreamAttempt::new(attempt);
    let timing = crate::request_timings::current();
    Body::from_stream(futures_util::stream::once(async move {
        let mut upstream = Box::pin(upstream);
        let mut evidence = ChatEvidence {
            responses,
            responses_validator,
            ..Default::default()
        };
        let customer_tariff = match pending.attempt.as_ref() {
            Some(ctx) if ctx.priced => ctx
                .store
                .attempt_customer_tariff(ctx.id)
                .await
                .ok()
                .flatten(),
            _ => None,
        };
        let mut customer =
            crate::customer_response::CustomerSse::with_protocol(responses, public_model)
                .with_customer_tariff(customer_tariff);
        let mut collector = output_policy::Collector::new(responses);
        let complete = loop {
            let bytes = match upstream.next().await {
                Some(Ok(bytes)) => bytes,
                Some(Err(error)) => {
                    let kind = if error.is_timeout() {
                        niu_storage::RequestFailureKind::UpstreamTimeout
                    } else {
                        niu_storage::RequestFailureKind::UpstreamTransportError
                    };
                    if let Some((context, cid)) = pending.take_for_failure() {
                        persist_stream_failure(context, kind, cid).await;
                    }
                    return Err(io::Error::other("upstream stream interrupted"));
                }
                None => {
                    if let Some((context, cid)) = pending.take_for_failure() {
                        persist_stream_failure(
                            context,
                            niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                            cid,
                        )
                        .await;
                    }
                    return Err(io::Error::other(
                        "upstream stream ended without a terminal event",
                    ));
                }
            };
            // Usage/terminal evidence has its existing independently bounded
            // parser. Policy collection reuses CustomerSse's sanitized events.
            if let Err(reason) = evidence.feed(&bytes) {
                pending.sync_completion_id(
                    evidence.completion_id(),
                    evidence.has_conflicting_completion_id(),
                );
                if let Some((context, cid)) = pending.take_for_failure() {
                    persist_stream_failure(
                        context,
                        niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                        cid,
                    )
                    .await;
                }
                return Err(io::Error::other(reason));
            }
            pending.sync_completion_id(
                evidence.completion_id(),
                evidence.has_conflicting_completion_id(),
            );
            if evidence.usage().is_some() {
                pending.record_partial_usage(StreamCompletion::from(&evidence));
            }
            if evidence.has_output
                && let Some(timing) = &timing
            {
                timing.output();
            }
            let collected = collector.account(bytes.len()).and_then(|()| {
                customer
                    .feed_with_observer(&bytes, &mut |value| collector.observe(value))
                    .map(|_| ())
            });
            if let Err(reason) = collected {
                // A terminal generation remains chargeable even when its
                // content cannot be inspected. Earlier interruption is unknown.
                if evidence.done {
                    if let Some(context) = pending.take() {
                        context.complete(&evidence).await;
                    }
                } else if let Some((context, cid)) = pending.take_for_failure() {
                    persist_stream_failure(
                        context,
                        niu_storage::RequestFailureKind::UpstreamInvalidResponse,
                        cid,
                    )
                    .await;
                }
                let error = if reason.contains("limit exceeded") {
                    crate::guardrails::input::InspectionError::ResourceLimit
                } else {
                    crate::guardrails::input::InspectionError::UnsupportedContent
                };
                break Err(error);
            }
            if evidence.done {
                if let Some(context) = pending.take() {
                    context.complete(&evidence).await;
                }
                break customer
                    .finish_terminal_with_observer(&mut |value| collector.observe(value))
                    .and_then(|_| collector.complete())
                    .map_err(|reason| {
                        if reason.contains("limit exceeded") {
                            crate::guardrails::input::InspectionError::ResourceLimit
                        } else {
                            crate::guardrails::input::InspectionError::UnsupportedContent
                        }
                    });
            }
        };
        if let Some(mut observation) = observation.take() {
            observation.finish_required(&complete);
        }
        // Keep the permit until inspection and event construction finish.
        let _permit = &policy.slot;
        let output = match (policy.inspect)(complete).await {
            Ok(value) => output_policy::replay(value, responses)
                .unwrap_or_else(|_| output_policy::withheld()),
            Err(()) => output_policy::withheld(),
        };
        Ok::<Bytes, io::Error>(Bytes::from(output))
    }))
}

fn tracked_protocol_body<S>(
    upstream: S,
    attempt: StreamAttempt,
    responses: bool,
    public_model: Option<String>,
    structured: Option<crate::structured_stream::StructuredStream>,
    responses_validator: Option<crate::native_responses::ResponsesOutputValidator>,
    observation: Option<output_policy::StreamOutputObservation>,
) -> Body
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let observation_tracker = attempt.diagnostic_writes.clone();
    let state = (
        Box::pin(upstream),
        ChatEvidence {
            responses,
            responses_validator,
            structured,
            ..Default::default()
        },
        output_policy::ObservedCustomerOutput::new(
            responses,
            public_model,
            observation,
            observation_tracker,
        ),
        PendingStreamAttempt::new(attempt),
        false,
        false,
    );
    let timing = crate::request_timings::current();
    let stream = futures_util::stream::unfold(
        (state, timing),
        |(
            (
                mut upstream,
                mut evidence,
                mut customer_output,
                mut attempt,
                stopped,
                mut tariff_loaded,
            ),
            timing,
        )| async move {
            if stopped {
                return None;
            }
            if !tariff_loaded {
                tariff_loaded = true;
                if let Some(ctx) = attempt.attempt.as_ref()
                    && ctx.priced
                {
                    let tariff = ctx
                        .store
                        .attempt_customer_tariff(ctx.id)
                        .await
                        .ok()
                        .flatten();
                    customer_output.set_customer_tariff(tariff);
                }
            }
            let item = upstream.next().await;
            let mut stopped = false;
            let mut failure_kind = niu_storage::RequestFailureKind::UpstreamInvalidResponse;
            let output = match item {
                Some(Ok(bytes)) => match evidence.feed(&bytes) {
                    Err(reason) => {
                        attempt.sync_completion_id(
                            evidence.completion_id(),
                            evidence.has_conflicting_completion_id(),
                        );
                        stopped = true;
                        Err(io::Error::other(reason))
                    }
                    Ok(()) => {
                        attempt.sync_completion_id(
                            evidence.completion_id(),
                            evidence.has_conflicting_completion_id(),
                        );
                        if evidence.usage().is_some() {
                            attempt.record_partial_usage(StreamCompletion::from(&evidence));
                        }
                        if evidence.has_output
                            && let Some(timing) = &timing
                        {
                            timing.output();
                        }
                        let bytes = match customer_output.feed(&bytes) {
                            Ok(mut bytes) => {
                                if evidence.done {
                                    match customer_output.finish_terminal() {
                                        Ok(tail) => bytes.extend(tail),
                                        Err(reason) => {
                                            if let Some((context, cid)) = attempt.take_for_failure()
                                            {
                                                persist_stream_failure(context, failure_kind, cid)
                                                    .await;
                                            }
                                            return Some((
                                                Err(io::Error::other(reason)),
                                                (
                                                    (
                                                        upstream,
                                                        evidence,
                                                        customer_output,
                                                        attempt,
                                                        true,
                                                        tariff_loaded,
                                                    ),
                                                    timing,
                                                ),
                                            ));
                                        }
                                    }
                                }
                                Bytes::from(bytes)
                            }
                            Err(reason) => {
                                if let Some((context, cid)) = attempt.take_for_failure() {
                                    persist_stream_failure(context, failure_kind, cid).await;
                                }
                                return Some((
                                    Err(io::Error::other(reason)),
                                    (
                                        (
                                            upstream,
                                            evidence,
                                            customer_output,
                                            attempt,
                                            true,
                                            tariff_loaded,
                                        ),
                                        timing,
                                    ),
                                ));
                            }
                        };
                        if evidence.done {
                            stopped = true;
                            if let Some(context) = attempt.take() {
                                context.complete(&evidence).await;
                            }
                            customer_output.finish_observation();
                            Ok(bytes)
                        } else {
                            Ok(bytes)
                        }
                    }
                },
                Some(Err(error)) => {
                    failure_kind = if error.is_timeout() {
                        niu_storage::RequestFailureKind::UpstreamTimeout
                    } else {
                        niu_storage::RequestFailureKind::UpstreamTransportError
                    };
                    stopped = true;
                    Err(io::Error::other("upstream stream interrupted"))
                }
                None => {
                    stopped = true;
                    Err(io::Error::other(
                        "upstream stream ended without a terminal event",
                    ))
                }
            };
            if output.is_err()
                && let Some((context, cid)) = attempt.take_for_failure()
            {
                persist_stream_failure(context, failure_kind, cid).await;
            }
            Some((
                output,
                (
                    (
                        upstream,
                        evidence,
                        customer_output,
                        attempt,
                        stopped,
                        tariff_loaded,
                    ),
                    timing,
                ),
            ))
        },
    );
    Body::from_stream(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_after_a_choice_finish_invalidates_only_finish_evidence() {
        for delta in [
            json!({"content":"late text"}),
            json!({"reasoning_content":"late reasoning"}),
            json!({"refusal":"late refusal"}),
            json!({"tool_calls":[{"index":0}]}),
            json!({"function_call":{"arguments":"{}"}}),
        ] {
            let source = format!(
                "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
                json!({"choices":[{"index":0,"delta":delta,"finish_reason":null}]}),
                json!({"choices":[],"usage":{"prompt_tokens":2,"completion_tokens":1}})
            );
            for width in 1..=source.len() {
                let mut evidence = ChatEvidence::default();
                for chunk in source.as_bytes().chunks(width) {
                    evidence.feed(chunk).unwrap();
                }
                assert!(evidence.done);
                assert_eq!(evidence.finish_reasons(), None);
                assert_eq!(evidence.usage(), Some((2, 1)));
            }
        }
        let source = b"data: {\"choices\":[{\"index\":0,\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        let mut evidence = ChatEvidence::default();
        evidence.feed(source).unwrap();
        assert_eq!(
            evidence.finish_reasons().unwrap()[0].reason,
            niu_storage::RequestFinishReason::Stop
        );
    }

    #[test]
    fn finish_reasons_require_terminal_complete_consistent_choices() {
        let source = concat!(
            "data: {\"choices\":[{\"index\":1,\"delta\":{\"content\":\"private\"},\"finish_reason\":null},{\"index\":0,\"delta\":{},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[{\"index\":1,\"finish_reason\":\"length\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}\n\n",
            "data: [DONE]\n\n"
        );
        for width in 1..=source.len() {
            let mut evidence = ChatEvidence::default();
            for chunk in source.as_bytes().chunks(width) {
                evidence.feed(chunk).unwrap();
            }
            assert_eq!(
                evidence.finish_reasons(),
                Some(vec![
                    niu_storage::RequestChoiceFinish {
                        index: 0,
                        reason: niu_storage::RequestFinishReason::Stop
                    },
                    niu_storage::RequestChoiceFinish {
                        index: 1,
                        reason: niu_storage::RequestFinishReason::Length
                    },
                ])
            );
            assert!(
                !serde_json::to_string(&evidence.finish_reasons())
                    .unwrap()
                    .contains("private")
            );
        }
        for choices in [
            json!([{"index":0,"finish_reason":null}]),
            json!([{"index":0,"finish_reason":"arbitrary-private-reason"}]),
            json!([{"index":0,"finish_reason":"stop"},{"index":0,"finish_reason":"stop"}]),
            json!([{"index":1,"finish_reason":null}]),
            json!([{"finish_reason":"stop"}]),
        ] {
            let mut evidence = ChatEvidence::default();
            evidence
                .feed(b"data: {\"choices\":[{\"index\":0,\"finish_reason\":null}]}\n\n")
                .unwrap();
            evidence
                .feed(format!("data: {}\n\n", json!({"choices":choices})).as_bytes())
                .unwrap();
            evidence.feed(b"data: [DONE]\n\n").unwrap();
            assert_eq!(evidence.finish_reasons(), None);
        }
        let mut evidence = ChatEvidence::default();
        evidence
            .feed(b"data: {\"choices\":[{\"index\":0,\"finish_reason\":\"stop\"}]}\n\n")
            .unwrap();
        assert_eq!(evidence.finish_reasons(), None);
        evidence.feed(b"data: {\"choices\":[{\"index\":0,\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n").unwrap();
        assert_eq!(evidence.finish_reasons(), None);
    }
    #[test]
    fn customer_terminal_delivery_matches_evidence_across_line_endings() {
        for line in ["\n", "\r", "\r\n"] {
            for blank in ["\n", "\r", "\r\n"] {
                // Adjacent CR + LF is one line ending, not a blank line.
                if line == "\r" && blank == "\n" {
                    continue;
                }
                let source = format!(
                    "data: {{\"usage\":{{\"prompt_tokens\":2,\"completion_tokens\":1,\"cost_details\":{{\"upstream_inference_cost\":1}}}}}}{line}{blank}data: [DONE]{line}{blank}"
                );
                for width in 1..=source.len() {
                    let mut evidence = ChatEvidence::default();
                    let mut customer = crate::customer_response::CustomerSse::default();
                    let mut output = Vec::new();
                    for chunk in source.as_bytes().chunks(width) {
                        evidence.feed(chunk).unwrap();
                        output.extend(customer.feed(chunk).unwrap());
                        if evidence.done {
                            output.extend(customer.finish_terminal().unwrap());
                            break;
                        }
                    }
                    assert!(evidence.done);
                    assert_eq!(evidence.usage(), Some((2, 1)));
                    let output = String::from_utf8(output).unwrap();
                    assert!(
                        output.contains("data: [DONE]"),
                        "{line:?}/{blank:?}, width {width}"
                    );
                    assert!(!output.contains("cost_details"));
                }
            }
        }
    }
    #[test]
    fn first_output_excludes_role_usage_and_keepalive_events() {
        let mut evidence = ChatEvidence::default();
        evidence.feed(b": keepalive\n\ndata: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\ndata: {\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":0}}\n\n").unwrap();
        assert!(!evidence.has_output);
        let output = b"data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n";
        for byte in &output[..output.len() - 1] {
            evidence.feed(&[*byte]).unwrap();
        }
        assert!(!evidence.has_output);
        evidence.feed(&output[output.len() - 1..]).unwrap();
        assert!(evidence.has_output);
    }
    #[test]
    fn fragmented_utf8_crlf_multiline_and_terminal_events() {
        let bytes = "\u{feff}: hello\r\ndata: {\r\ndata: \"choices\": [{\"delta\": {\"content\":\"你好\"}}]}\r\n\r\ndata: {\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}\r\n\r\ndata: [DONE]\r\n\r\n".as_bytes();
        for width in 1..=bytes.len() {
            let mut evidence = ChatEvidence::default();
            for chunk in bytes.chunks(width) {
                evidence.feed(chunk).unwrap();
            }
            assert!(evidence.done);
            assert_eq!(evidence.usage(), Some((2, 1)));
        }
    }
    #[test]
    fn conflicting_or_invalid_usage_is_unknown_not_zero() {
        for second in [
            r#"{"prompt_tokens":3,"completion_tokens":1}"#,
            r#"{"prompt_tokens":-1,"completion_tokens":1}"#,
            r#"{"prompt_tokens":2,"completion_tokens":1,"total_tokens":4}"#,
            r#"{"prompt_tokens":2,"completion_tokens":1,"total_tokens":null}"#,
            r#"{"prompt_tokens":2,"completion_tokens":1,"total_tokens":"3"}"#,
            r#"{"prompt_tokens":2,"completion_tokens":1,"total_tokens":-1}"#,
            r#"{"prompt_tokens":2,"completion_tokens":1,"total_tokens":3.5}"#,
        ] {
            let mut evidence = ChatEvidence::default();
            evidence.feed(format!("data: {{\"usage\":{{\"prompt_tokens\":2,\"completion_tokens\":1}}}}\n\ndata: {{\"usage\":{second}}}\n\ndata: [DONE]\n\n").as_bytes()).unwrap();
            assert!(evidence.done);
            assert_eq!(evidence.usage(), None);
            assert_eq!(evidence.token_categories(), None);
        }
    }
    #[test]
    fn category_evidence_survives_fragmentation_and_conflicts_remain_unknown() {
        let event = r#"{"usage":{"prompt_tokens":2,"completion_tokens":1,"total_tokens":3,"prompt_tokens_details":{"cached_tokens":1},"completion_tokens_details":{"reasoning_tokens":0}}}"#;
        let bytes = format!("data: {event}\n\ndata: [DONE]\n\n");
        for width in 1..=bytes.len() {
            let mut evidence = ChatEvidence::default();
            for chunk in bytes.as_bytes().chunks(width) {
                evidence.feed(chunk).unwrap();
            }
            assert!(evidence.done);
            assert_eq!(
                evidence.token_categories(),
                Some(niu_storage::RequestTokenCategories {
                    cache_write_input_tokens: None,
                    cached_input_tokens: Some(1),
                    reasoning_output_tokens: Some(0)
                })
            );
        }
        for second in [
            r#"{"usage":{"prompt_tokens":2,"completion_tokens":1,"prompt_tokens_details":{"cached_tokens":2}}}"#,
            r#"{"usage":{"prompt_tokens":3,"completion_tokens":1,"prompt_tokens_details":{"cached_tokens":1}}}"#,
            r#"{"usage":{"prompt_tokens":2,"completion_tokens":1}}"#,
            r#"{"usage":{"prompt_tokens":2,"completion_tokens":1,"prompt_tokens_details":{"cached_tokens":-1}}}"#,
        ] {
            let mut evidence = ChatEvidence::default();
            evidence
                .feed(format!("data: {event}\n\ndata: {second}\n\ndata: [DONE]\n\n").as_bytes())
                .unwrap();
            assert!(evidence.done);
            assert_eq!(evidence.token_categories(), None);
        }
    }
    #[test]
    fn provider_model_is_retained_only_when_stream_identity_is_consistent() {
        let mut single = ChatEvidence::default();
        single
            .feed(b"data: {\"model\":\"provider-model-a\",\"choices\":[]}\n\n")
            .unwrap();
        assert_eq!(single.provider_model(), Some("provider-model-a"));

        let mut conflicting = ChatEvidence::default();
        conflicting
            .feed(b"data: {\"model\":\"provider-model-a\",\"choices\":[]}\n\ndata: {\"model\":\"provider-model-b\",\"choices\":[]}\n\n")
            .unwrap();
        assert_eq!(conflicting.provider_model(), None);

        let mut oversized = ChatEvidence::default();
        let value = format!(
            "data: {{\"model\":\"{}\",\"choices\":[]}}\n\n",
            "m".repeat(201)
        );
        oversized.feed(value.as_bytes()).unwrap();
        assert_eq!(oversized.provider_model(), None);
    }
    #[test]
    fn malformed_stream_identity_cannot_be_hidden_by_an_earlier_or_later_valid_name() {
        let valid = json!({"model":"provider-model-a","choices":[]});
        for model in [
            json!(null),
            json!(42),
            json!({"name":"provider-model-a"}),
            json!(""),
            json!("bad\nmodel"),
            json!("m".repeat(201)),
        ] {
            let invalid = json!({"model":model,"choices":[]});
            for events in [[&valid, &invalid], [&invalid, &valid]] {
                let wire = format!(
                    "data: {}\n\ndata: {}\n\ndata: {{\"usage\":{{\"prompt_tokens\":2,\"completion_tokens\":1,\"total_tokens\":3}}}}\n\ndata: [DONE]\n\n",
                    events[0], events[1]
                );
                let mut evidence = ChatEvidence::default();
                for fragment in wire.as_bytes().chunks(3) {
                    evidence.feed(fragment).unwrap();
                }
                assert!(evidence.done);
                assert_eq!(evidence.provider_model(), None);
                assert_eq!(evidence.usage(), Some((2, 1)));
            }
        }
        let mut absent = ChatEvidence::default();
        absent
            .feed(
                format!("data: {valid}\n\ndata: {{\"choices\":[]}}\n\ndata: [DONE]\n\n").as_bytes(),
            )
            .unwrap();
        assert_eq!(absent.provider_model(), Some("provider-model-a"));
    }
    #[test]
    fn rejects_errors_and_bounds_memory_without_accepting_partial_terminal() {
        let mut partial = ChatEvidence::default();
        partial.feed(b"data: [DONE]\n").unwrap();
        assert!(!partial.done);
        assert!(
            ChatEvidence::default()
                .feed(b"event: error\ndata: {}\n\n")
                .is_err()
        );
        assert!(ChatEvidence::default().feed(b"data: {broken}\n\n").is_err());
        assert!(
            ChatEvidence::default()
                .feed(&vec![
                    b'x';
                    crate::customer_response::sse_event_limit(false) + 1
                ])
                .is_err()
        );
    }

    #[test]
    fn chat_and_responses_streams_capture_real_completion_ids_and_reject_conflicts() {
        // Chat SSE: real ID captured, carried into StreamCompletion, never fabricated when absent.
        let mut chat = ChatEvidence::default();
        chat.feed(
            concat!(
                "data: {\"id\":\"chatcmpl-991\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"}}]}\n\n",
                "data: {\"id\":\"chatcmpl-991\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\n",
                "data: [DONE]\n\n"
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(chat.completion_id(), Some("chatcmpl-991"));
        assert_eq!(
            StreamCompletion::from(&chat).completion_id.as_deref(),
            Some("chatcmpl-991")
        );

        let mut chat_missing_id = ChatEvidence::default();
        chat_missing_id
            .feed(b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n")
            .unwrap();
        assert_eq!(chat_missing_id.completion_id(), None);
        assert_eq!(StreamCompletion::from(&chat_missing_id).completion_id, None);

        let mut chat_conflict = ChatEvidence::default();
        chat_conflict
            .feed(
                concat!(
                    "data: {\"id\":\"chatcmpl-a\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\n",
                    "data: {\"id\":\"chatcmpl-b\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                )
                .as_bytes(),
            )
            .unwrap();
        assert!(chat_conflict.has_conflicting_completion_id());
        assert_eq!(chat_conflict.completion_id(), None);
        assert_eq!(StreamCompletion::from(&chat_conflict).completion_id, None);

        // Responses SSE: captured immediately on `response.created` (survives mid-stream disconnect),
        // confirmed on `response.completed`, and cleared on conflicting IDs.
        let mut resp = ChatEvidence {
            responses: true,
            ..Default::default()
        };
        resp.feed(
            b"event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_early_1\",\"object\":\"response\",\"status\":\"in_progress\"}}\n\n",
        )
        .unwrap();
        assert!(!resp.done);
        assert_eq!(resp.completion_id(), Some("resp_early_1"));
        resp.feed(
            b"event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_early_1\",\"object\":\"response\",\"status\":\"completed\",\"output\":[],\"usage\":{\"input_tokens\":5,\"output_tokens\":2,\"total_tokens\":7}}}\n\n",
        )
        .unwrap();
        assert!(resp.done);
        assert_eq!(
            StreamCompletion::from(&resp).completion_id.as_deref(),
            Some("resp_early_1")
        );

        let mut resp_conflict = ChatEvidence {
            responses: true,
            ..Default::default()
        };
        resp_conflict
            .feed(
                concat!(
                    "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_one\",\"object\":\"response\",\"status\":\"in_progress\"}}\n\n",
                    "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_two\",\"object\":\"response\",\"status\":\"completed\",\"output\":[],\"usage\":{\"input_tokens\":5,\"output_tokens\":2,\"total_tokens\":7}}}\n\n"
                )
                .as_bytes(),
            )
            .unwrap();
        assert!(resp_conflict.has_conflicting_completion_id());
        assert_eq!(resp_conflict.completion_id(), None);
        assert_eq!(StreamCompletion::from(&resp_conflict).completion_id, None);
    }
}
