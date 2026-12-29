use std::{collections::HashMap, time::Duration};

use niu_storage::{
    GatewayAdmission, GatewayAdmissionStatus, GatewayCompletion, Principal, Store, StoreError,
    TenantScope,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
};
use uuid::Uuid;

const QUEUE_CAPACITY: usize = 4096;
const MAX_BATCH_SIZE: usize = 64;
const MAX_ADMISSION_BATCH_DELAY: Duration = Duration::from_micros(200);
const MAX_COMPLETION_BATCH_DELAY: Duration = Duration::from_millis(2);
const MAX_IN_FLIGHT_BATCHES: usize = 4;

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct GatewayWrites {
    pub(crate) journal: Option<Arc<crate::completion_journal::Journal>>,
    admissions: mpsc::Sender<AdmissionCommand>,
    completions: mpsc::Sender<CompletionCommand>,
    priced_completions: mpsc::Sender<PricedCompletionCommand>,
    inference_in_flight: Arc<AtomicUsize>,
}

#[allow(dead_code)]
enum AdmissionCommand {
    Admit(Box<PendingAdmission>),
    Shutdown(oneshot::Sender<()>),
}

enum CompletionCommand {
    Complete(GatewayCompletion, oneshot::Sender<bool>),
    Shutdown(oneshot::Sender<()>),
}

enum PricedCompletionCommand {
    Complete(GatewayCompletion, oneshot::Sender<bool>),
    Shutdown(oneshot::Sender<()>),
}

pub(crate) enum Observation {
    Buffered,
    TerminalStream,
    PartialStream,
}

#[allow(dead_code)]
struct PendingAdmission {
    record: GatewayAdmission,
    batch_candidate: bool,
    reply: oneshot::Sender<Result<GatewayAdmissionStatus, AdmissionError>>,
}

#[allow(dead_code)]
pub(crate) struct UnpricedAdmissionRequest<'a> {
    pub evaluation: Option<niu_storage::EvaluationBinding>,
    pub route_generation: Option<i64>,
    pub managed_route: Option<niu_storage::ManagedRouteSnapshot>,
    pub token_bound: Option<i64>,
    pub token_bound_estimator: niu_storage::TokenBoundEstimator,
    pub inspected_guardrails: niu_storage::GuardrailSnapshot,
    pub(crate) scope: TenantScope,
    pub(crate) model: &'a str,
    pub(crate) upstream_model: &'a str,
    pub(crate) provider: &'a str,
    pub(crate) api_base: Option<&'a str>,
    pub(crate) task_id: Option<&'a str>,
    pub(crate) revision: &'a str,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum AdmissionError {
    EvaluationBindingMismatch,
    EvaluationGrantRequired,
    ManagedRouteChanged,
    GuardrailAdmissionConflict,
    RequestRateExceeded,
    RequestRateDisabled,
    VendorRequestRateDisabled,
    VendorRequestRateExceeded,
    ConcurrencyExceeded,
    TokenRateExceeded,
    TokenBoundRequired,
    Unauthorized,
    Conflict,
    AccountUnavailable,
    StorageUnavailable,
}

impl GatewayWrites {
    pub(crate) fn new(store: Store, inference_in_flight: Arc<AtomicUsize>) -> Self {
        let (admission_sender, admission_receiver) = mpsc::channel(QUEUE_CAPACITY);
        let (completion_sender, completion_receiver) = mpsc::channel(QUEUE_CAPACITY);
        let (priced_completion_sender, priced_completion_receiver) = mpsc::channel(QUEUE_CAPACITY);
        tokio::spawn(run_admission_writer(store.clone(), admission_receiver));
        tokio::spawn(run_completion_writer(
            store.clone(),
            completion_receiver,
            inference_in_flight.clone(),
        ));
        tokio::spawn(run_priced_completion_writer(
            store,
            priced_completion_receiver,
            inference_in_flight.clone(),
        ));
        Self {
            journal: None,
            admissions: admission_sender,
            completions: completion_sender,
            priced_completions: priced_completion_sender,
            inference_in_flight,
        }
    }

    #[allow(dead_code)]
    pub(crate) async fn admit_unpriced(
        &self,
        principal: &Principal,
        request: UnpricedAdmissionRequest<'_>,
    ) -> Result<(Uuid, Uuid), AdmissionError> {
        let operation_id = Uuid::new_v4();
        let attempt_id = Uuid::new_v4();
        let record = GatewayAdmission {
            evaluation: request.evaluation,
            route_generation: request.route_generation,
            managed_route: request.managed_route,
            token_bound: request.token_bound,
            token_bound_estimator: request.token_bound_estimator,
            inspected_guardrails: Some(request.inspected_guardrails),
            operation_id,
            attempt_id,
            scope: request.scope,
            key_id: principal.key_id(),
            model: request.model.to_owned(),
            upstream_model: request.upstream_model.to_owned(),
            dispatch_provider: request.provider.to_owned(),
            api_base: request.api_base.map(str::to_owned),
            task_id: request.task_id.map(str::to_owned),
            revision: request.revision.to_owned(),
        };
        let batch_candidate =
            record.evaluation.is_none() && self.inference_in_flight.load(Ordering::Relaxed) > 1;
        let (reply, result) = oneshot::channel();
        self.admissions
            .send(AdmissionCommand::Admit(Box::new(PendingAdmission {
                record,
                batch_candidate,
                reply,
            })))
            .await
            .map_err(|_| AdmissionError::StorageUnavailable)?;
        match result
            .await
            .map_err(|_| AdmissionError::StorageUnavailable)??
        {
            GatewayAdmissionStatus::Admitted => Ok((operation_id, attempt_id)),
            GatewayAdmissionStatus::Unauthorized => Err(AdmissionError::Unauthorized),
            GatewayAdmissionStatus::Conflict => Err(AdmissionError::Conflict),
            GatewayAdmissionStatus::AccountUnavailable => Err(AdmissionError::AccountUnavailable),
        }
    }

    /// Buffered and streaming adapters share the terminal receipt boundary.
    /// Partial observations keep their existing best-effort handling.
    pub(crate) async fn persist_observation(
        &self,
        store: &Store,
        completion: GatewayCompletion,
        completion_id: Option<String>,
        modalities: Vec<niu_storage::ModalityTokenDetail>,
        priced: bool,
        source: Observation,
    ) {
        let attempt_id = completion.attempt_id;
        if !matches!(source, Observation::PartialStream)
            && let (Some(journal), Some(id)) = (&self.journal, completion_id.as_deref())
            && journal.record(store, &completion, id, &modalities).await
        {
            return;
        }
        let scope = completion.scope;
        let save_id = async || {
            if let Some(id) = completion_id.as_deref()
                && persist_completion_id(store, scope, attempt_id, id)
                    .await
                    .is_err()
            {
                tracing::warn!(%attempt_id, "completion ID could not be saved");
            }
        };
        let buffered = matches!(source, Observation::Buffered);
        if !buffered {
            save_id().await;
        }
        if !modalities.is_empty()
            && store
                .save_request_modality_token_details(attempt_id, &modalities)
                .await
                .is_err()
        {
            tracing::warn!(%attempt_id, "modality token details could not be saved before settlement");
        }
        let result = if priced {
            self.complete_priced(completion).await
        } else {
            self.complete_unpriced(completion).await
        };
        if result.is_err() {
            tracing::error!(%attempt_id, priced, "gateway completion writer is unavailable, durable execution and reservations remain unresolved");
        }
        if buffered {
            save_id().await;
        }
    }

    /// Queue nonfinancial completion evidence after the durable dispatch intent
    /// has already been recorded. A full bounded buffer applies backpressure
    /// instead of dropping the outcome; a process stop still leaves the attempt
    /// explicitly unresolved rather than appearing unused.
    pub(crate) async fn complete_unpriced(&self, completion: GatewayCompletion) -> Result<(), ()> {
        let (reply, result) = oneshot::channel();
        self.completions
            .send(CompletionCommand::Complete(completion, reply))
            .await
            .map_err(|_| ())?;
        if result.await.map_err(|_| ())? {
            Ok(())
        } else {
            Err(())
        }
    }

    /// Queue provider-reported usage and settlement after the durable budget
    /// hold and dispatch intent. A full queue applies backpressure; it never
    /// discards priced completion evidence.
    pub(crate) async fn complete_priced(&self, completion: GatewayCompletion) -> Result<(), ()> {
        let (reply, result) = oneshot::channel();
        self.priced_completions
            .send(PricedCompletionCommand::Complete(completion, reply))
            .await
            .map_err(|_| ())?;
        if result.await.map_err(|_| ())? {
            Ok(())
        } else {
            Err(())
        }
    }

    /// Drain both bounded buffers before stopping the writer tasks.
    pub(crate) async fn shutdown(&self) {
        let (admissions_stopped, admissions_result) = oneshot::channel();
        let (completions_stopped, completions_result) = oneshot::channel();
        let (priced_completions_stopped, priced_completions_result) = oneshot::channel();
        let admission_sent = self
            .admissions
            .send(AdmissionCommand::Shutdown(admissions_stopped))
            .await
            .is_ok();
        let completion_sent = self
            .completions
            .send(CompletionCommand::Shutdown(completions_stopped))
            .await
            .is_ok();
        let priced_completion_sent = self
            .priced_completions
            .send(PricedCompletionCommand::Shutdown(
                priced_completions_stopped,
            ))
            .await
            .is_ok();
        if admission_sent {
            let _ = admissions_result.await;
        }
        if completion_sent {
            let _ = completions_result.await;
        }
        if priced_completion_sent {
            let _ = priced_completions_result.await;
        }
    }
}

async fn run_admission_writer(store: Store, mut receiver: mpsc::Receiver<AdmissionCommand>) {
    let mut deferred = None;
    let mut in_flight = JoinSet::new();
    loop {
        while let Some(result) = in_flight.try_join_next() {
            if let Err(error) = result {
                tracing::error!(error = %error, task_name = "gateway admission", "gateway write task failed");
            }
        }
        if in_flight.len() >= MAX_IN_FLIGHT_BATCHES {
            join_one(&mut in_flight, "gateway admission").await;
        }
        let command = match deferred.take() {
            Some(command) => Some(command),
            None => receiver.recv().await,
        };
        match command {
            Some(AdmissionCommand::Admit(first)) => {
                let mut batch = Vec::with_capacity(MAX_BATCH_SIZE);
                batch.push(*first);
                if !batch[0].batch_candidate {
                    while batch.len() < MAX_BATCH_SIZE {
                        match receiver.try_recv() {
                            Ok(AdmissionCommand::Admit(admission)) => batch.push(*admission),
                            Ok(other) => {
                                deferred = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                } else {
                    let deadline = tokio::time::sleep(MAX_ADMISSION_BATCH_DELAY);
                    tokio::pin!(deadline);
                    while batch.len() < MAX_BATCH_SIZE {
                        tokio::select! {
                            _ = &mut deadline => break,
                            next = receiver.recv() => match next {
                                Some(AdmissionCommand::Admit(admission)) => batch.push(*admission),
                                Some(other) => {
                                    deferred = Some(other);
                                    break;
                                }
                                None => break,
                            }
                        }
                    }
                }
                let store = store.clone();
                in_flight.spawn(async move { persist_admission_batch(&store, batch).await });
            }
            Some(AdmissionCommand::Shutdown(reply)) => {
                drain(&mut in_flight, "gateway admission").await;
                let _ = reply.send(());
                return;
            }
            None => {
                drain(&mut in_flight, "gateway admission").await;
                return;
            }
        }
    }
}

/// The tracked task owns the observation even when its caller disconnects.
/// On a slow database, let the answer through while persistence continues.
/// Retain backpressure when the tracker already has a full queue of work.
pub(crate) async fn wait_for_completion(
    tracker: &tokio_util::task::TaskTracker,
    task: tokio::task::JoinHandle<()>,
) {
    if tracker.len() > QUEUE_CAPACITY {
        let _ = task.await;
    } else if tokio::time::timeout(Duration::from_secs(4), task)
        .await
        .is_err()
    {
        tracing::warn!("completion recording continues after the response wait expired");
    }
}

async fn run_completion_writer(
    store: Store,
    mut receiver: mpsc::Receiver<CompletionCommand>,
    inference_in_flight: Arc<AtomicUsize>,
) {
    let mut deferred = None;
    let mut in_flight = JoinSet::new();
    loop {
        while let Some(result) = in_flight.try_join_next() {
            if let Err(error) = result {
                tracing::error!(error = %error, task_name = "gateway completion", "gateway write task failed");
            }
        }
        if in_flight.len() >= MAX_IN_FLIGHT_BATCHES {
            join_one(&mut in_flight, "gateway completion").await;
        }
        let command = match deferred.take() {
            Some(command) => Some(command),
            None => receiver.recv().await,
        };
        match command {
            Some(CompletionCommand::Complete(first, first_reply)) => {
                let mut batch = Vec::with_capacity(MAX_BATCH_SIZE);
                batch.push((first, first_reply));
                if inference_in_flight.load(Ordering::Relaxed) <= 1 {
                    while batch.len() < MAX_BATCH_SIZE {
                        match receiver.try_recv() {
                            Ok(CompletionCommand::Complete(completion, reply)) => {
                                batch.push((completion, reply))
                            }
                            Ok(other) => {
                                deferred = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                } else {
                    let deadline = tokio::time::sleep(MAX_COMPLETION_BATCH_DELAY);
                    tokio::pin!(deadline);
                    while batch.len() < MAX_BATCH_SIZE {
                        tokio::select! {
                            _ = &mut deadline => break,
                            next = receiver.recv() => match next {
                                Some(CompletionCommand::Complete(completion, reply)) => batch.push((completion, reply)),
                                Some(other) => {
                                    deferred = Some(other);
                                    break;
                                }
                                None => break,
                            }
                        }
                    }
                }
                let store = store.for_completion_batch();
                in_flight.spawn(async move {
                    persist_completion_batch(&store, None, batch).await;
                });
            }
            Some(CompletionCommand::Shutdown(reply)) => {
                drain(&mut in_flight, "gateway completion").await;
                let _ = reply.send(());
                return;
            }
            None => {
                drain(&mut in_flight, "gateway completion").await;
                return;
            }
        }
    }
}

async fn run_priced_completion_writer(
    store: Store,
    mut receiver: mpsc::Receiver<PricedCompletionCommand>,
    inference_in_flight: Arc<AtomicUsize>,
) {
    let mut deferred = None;
    let mut in_flight = JoinSet::new();
    loop {
        while let Some(result) = in_flight.try_join_next() {
            if let Err(error) = result {
                tracing::error!(error = %error, task_name = "gateway priced completion", "gateway write task failed");
            }
        }
        if in_flight.len() >= MAX_IN_FLIGHT_BATCHES {
            join_one(&mut in_flight, "gateway priced completion").await;
        }
        let command = match deferred.take() {
            Some(command) => Some(command),
            None => receiver.recv().await,
        };
        match command {
            Some(PricedCompletionCommand::Complete(completion, first_reply)) => {
                let mut batch = Vec::with_capacity(MAX_BATCH_SIZE);
                batch.push((completion, first_reply));
                if inference_in_flight.load(Ordering::Relaxed) <= 1 {
                    while batch.len() < MAX_BATCH_SIZE {
                        match receiver.try_recv() {
                            Ok(PricedCompletionCommand::Complete(completion, reply)) => {
                                batch.push((completion, reply))
                            }
                            Ok(other) => {
                                deferred = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                } else {
                    let deadline = tokio::time::sleep(MAX_COMPLETION_BATCH_DELAY);
                    tokio::pin!(deadline);
                    while batch.len() < MAX_BATCH_SIZE {
                        tokio::select! {
                            _ = &mut deadline => break,
                            next = receiver.recv() => match next {
                                Some(PricedCompletionCommand::Complete(completion, reply)) => batch.push((completion, reply)),
                                Some(other) => {
                                    deferred = Some(other);
                                    break;
                                }
                                None => break,
                            }
                        }
                    }
                }
                let mut grouped = HashMap::new();
                for (completion, reply) in batch {
                    let scope = completion.scope;
                    grouped
                        .entry((scope.organization_id, scope.project_id))
                        .or_insert_with(|| (scope, Vec::new()))
                        .1
                        .push((completion, reply));
                }
                let store = store.for_completion_batch();
                in_flight.spawn(async move {
                    let mut group_tasks = JoinSet::new();
                    for (_, (scope, grouped_batch)) in grouped {
                        let store = store.clone();
                        group_tasks.spawn(async move {
                            persist_completion_batch(&store, Some(scope), grouped_batch).await;
                        });
                    }
                    drain(&mut group_tasks, "gateway priced completion group").await;
                });
            }
            Some(PricedCompletionCommand::Shutdown(reply)) => {
                drain(&mut in_flight, "gateway priced completion").await;
                let _ = reply.send(());
                return;
            }
            None => {
                drain(&mut in_flight, "gateway priced completion").await;
                return;
            }
        }
    }
}

async fn join_one(in_flight: &mut JoinSet<()>, task_name: &'static str) {
    if let Some(Err(error)) = in_flight.join_next().await {
        tracing::error!(error = %error, task_name, "gateway write task failed");
    }
}

async fn drain(in_flight: &mut JoinSet<()>, task_name: &'static str) {
    while !in_flight.is_empty() {
        join_one(in_flight, task_name).await;
    }
}

async fn persist_admission_batch(store: &Store, batch: Vec<PendingAdmission>) {
    use futures_util::StreamExt;
    let count = batch.len();
    let mut records = Vec::with_capacity(count);
    let mut replies = Vec::with_capacity(count);
    for admission in batch {
        records.push(admission.record);
        replies.push(admission.reply);
    }
    match store.admit_unpriced_gateway_batch(records.clone()).await {
        Ok(statuses) => {
            for (reply, status) in replies.into_iter().zip(statuses) {
                let _ = reply.send(Ok(status));
            }
        }
        Err(niu_storage::StoreError::EvaluationBindingMismatch) => {
            for reply in replies {
                let _ = reply.send(Err(AdmissionError::EvaluationBindingMismatch));
            }
        }
        Err(niu_storage::StoreError::EvaluationGrantRequired) => {
            for reply in replies {
                let _ = reply.send(Err(AdmissionError::EvaluationGrantRequired));
            }
        }
        Err(
            niu_storage::StoreError::ManagedRouteChanged
            | niu_storage::StoreError::GuardrailAdmissionConflict
            | niu_storage::StoreError::VendorRequestRateExceeded
            | niu_storage::StoreError::KeyRequestRateExceeded
            | niu_storage::StoreError::KeyRequestRateDisabled
            | niu_storage::StoreError::VendorRequestRateDisabled
            | niu_storage::StoreError::KeyConcurrencyExceeded
            | niu_storage::StoreError::KeyTokenRateExceeded
            | niu_storage::StoreError::KeyTokenBoundRequired,
        ) => {
            // These explicit admission errors prove the transaction rolled back.
            // Isolate rejected records with bounded concurrency without replaying ambiguous database failures.
            futures_util::stream::iter(records.into_iter().zip(replies))
                .for_each_concurrent(8, |(record, reply)| async move {
                    let result = match store.admit_unpriced_gateway_batch(vec![record]).await {
                        Ok(mut statuses) if statuses.len() == 1 => Ok(statuses.remove(0)),
                        Err(niu_storage::StoreError::GuardrailAdmissionConflict) => {
                            Err(AdmissionError::GuardrailAdmissionConflict)
                        }
                        Err(niu_storage::StoreError::ManagedRouteChanged) => {
                            Err(AdmissionError::ManagedRouteChanged)
                        }
                        Err(niu_storage::StoreError::VendorRequestRateExceeded) => {
                            Err(AdmissionError::VendorRequestRateExceeded)
                        }
                        Err(niu_storage::StoreError::KeyRequestRateExceeded) => {
                            Err(AdmissionError::RequestRateExceeded)
                        }
                        Err(niu_storage::StoreError::KeyRequestRateDisabled) => {
                            Err(AdmissionError::RequestRateDisabled)
                        }
                        Err(niu_storage::StoreError::VendorRequestRateDisabled) => {
                            Err(AdmissionError::VendorRequestRateDisabled)
                        }
                        Err(niu_storage::StoreError::KeyTokenRateExceeded) => {
                            Err(AdmissionError::TokenRateExceeded)
                        }
                        Err(niu_storage::StoreError::KeyTokenBoundRequired) => {
                            Err(AdmissionError::TokenBoundRequired)
                        }
                        Err(niu_storage::StoreError::KeyConcurrencyExceeded) => {
                            Err(AdmissionError::ConcurrencyExceeded)
                        }
                        Err(niu_storage::StoreError::Unauthorized) => {
                            Err(AdmissionError::Unauthorized)
                        }
                        Err(niu_storage::StoreError::Conflict) => Err(AdmissionError::Conflict),
                        Err(niu_storage::StoreError::AccountUnavailable) => {
                            Err(AdmissionError::AccountUnavailable)
                        }
                        _ => Err(AdmissionError::StorageUnavailable),
                    };
                    let _ = reply.send(result);
                })
                .await;
        }
        Err(error) => {
            tracing::warn!(error = %error, count, "gateway admission batch failed");
            for reply in replies {
                let _ = reply.send(Err(AdmissionError::StorageUnavailable));
            }
        }
    }
}

// A group can be blocked by a single attempt. Keep the original observations
// and split the group before waiting. A retry only invokes idempotent storage
// operations. It must never repeat a provider request or infer missing usage.
async fn write_completions(
    store: &Store,
    priced_scope: Option<TenantScope>,
    records: Vec<GatewayCompletion>,
) -> Result<(), StoreError> {
    match priced_scope {
        Some(scope) => {
            store
                .complete_and_settle_gateway_batch(scope, records)
                .await
        }
        None => store.complete_and_accrue_gateway_batch(records).await,
    }
}

fn completion_contention(error: &StoreError) -> bool {
    // Lock unavailable, deadlock, or serialization failure. In particular,
    // neither an unknown commit outcome nor contradictory usage qualifies.
    matches!(
        error
            .database_diagnostic()
            .and_then(|d| d.sqlstate)
            .as_deref(),
        Some("55P03" | "40P01" | "40001")
    )
}

pub(crate) async fn retry_completion_write<F: Future<Output = Result<(), StoreError>>>(
    attempt_id: Uuid,
    mut write: impl FnMut() -> F,
) -> Result<(), StoreError> {
    // Each operation starts fresh with the existing database timeouts.
    // Back off outside any transaction and stagger simultaneous completions.
    let started = tokio::time::Instant::now();
    let jitter = u64::from(attempt_id.as_bytes()[15] % 32);
    let mut delays = [50, 150, 350, 750].into_iter();
    loop {
        let Err(error) = write().await else {
            return Ok(());
        };
        if completion_contention(&error)
            && let Some(ms) = delays.next()
        {
            let delay = Duration::from_millis(ms + jitter);
            if started.elapsed() + delay < Duration::from_secs(4) {
                tokio::time::sleep(delay).await;
                continue;
            }
        }
        return Err(error);
    }
}

// The scoped lookup ID is written separately from accounting. Preserve it
// across the same transient errors, including on an interrupted stream.
pub(crate) async fn persist_completion_id(
    store: &Store,
    scope: TenantScope,
    attempt_id: Uuid,
    id: &str,
) -> Result<(), StoreError> {
    retry_completion_write(attempt_id, || {
        store.save_attempt_completion_id(scope, attempt_id, id)
    })
    .await
}

async fn persist_one_completion(
    store: &Store,
    priced_scope: Option<TenantScope>,
    record: GatewayCompletion,
) -> bool {
    let result = retry_completion_write(record.attempt_id, || {
        write_completions(store, priced_scope, vec![record.clone()])
    })
    .await;
    if let Err(error) = &result {
        tracing::warn!(
            error = %error,
            attempt_id = %record.attempt_id,
            "gateway completion fallback could not be persisted"
        );
    }
    result.is_ok()
}

async fn persist_completion_batch(
    store: &Store,
    priced_scope: Option<TenantScope>,
    batch: Vec<(GatewayCompletion, oneshot::Sender<bool>)>,
) {
    use futures_util::StreamExt;
    let records = batch.iter().map(|(record, _)| record.clone()).collect();
    let result = write_completions(store, priced_scope, records).await;
    if let Err(error) = &result {
        // Priced writes also have independent ledger stages. Preserve their
        // existing per-attempt fallback, even after a partial ledger commit.
        if priced_scope.is_some()
            || completion_contention(error)
            || matches!(
                error,
                StoreError::Conflict | StoreError::InvalidGatewayAdmissionBatch
            )
        {
            tracing::warn!(
                error = %error,
                count = batch.len(),
                "gateway completion batch failed; retrying records individually"
            );
            futures_util::stream::iter(batch)
                .for_each_concurrent(8, |(record, reply)| async move {
                    let persisted = persist_one_completion(store, priced_scope, record).await;
                    let _ = reply.send(persisted);
                })
                .await;
            return;
        }
        tracing::warn!(error = %error, count = batch.len(), "gateway completion batch failed");
    }
    for (_, reply) in batch {
        let _ = reply.send(result.is_ok());
    }
}

#[cfg(test)]
mod completion_tests;
