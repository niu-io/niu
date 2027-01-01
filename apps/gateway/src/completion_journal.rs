//! Optional, local write-ahead records for terminal provider observations.
//! No replay path can dispatch inference. Only database evidence can price it.
mod disk;
mod maintenance;
use crate::admission::retry_completion_write;
use disk::Disk;
pub(crate) use maintenance::recover;
use niu_storage::{GatewayCompletion, GatewayReceipt, ModalityTokenDetail, Store, StoreError};
use std::{
    collections::VecDeque,
    env,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, watch},
    task::{self, JoinHandle},
};
use uuid::Uuid;

enum Outcome {
    Retired,
    Retry,
    Review,
    Unreadable,
    CleanupUnconfirmed,
}

pub(crate) struct Journal {
    disk: Arc<Disk>,
    pending: Mutex<VecDeque<Uuid>>,
    writers: Semaphore,
}

impl Journal {
    pub(crate) fn from_env() -> Result<Option<Arc<Self>>, &'static str> {
        Self::open(true)
    }

    fn open(initialize: bool) -> Result<Option<Arc<Self>>, &'static str> {
        let settings = (
            env::var_os("NIU_COMPLETION_JOURNAL_DIR"),
            env::var_os("NIU_COMPLETION_JOURNAL_KEY"),
        );
        let (dir, key) = match settings {
            (None, None) => return Ok(None),
            (Some(dir), Some(key)) => (dir, key),
            _ => return Err("Set both NIU_COMPLETION_JOURNAL_DIR and NIU_COMPLETION_JOURNAL_KEY"),
        };
        let key = key.to_str().ok_or("Invalid completion journal key")?;
        let (disk, names) = Disk::open(dir.into(), key, initialize).map_err(|_| {
            "Cannot open completion journal. Check the private directory, exclusive ownership and encryption key."
        })?;
        tracing::info!(pending = names.len(), "completion journal enabled");
        Ok(Some(Arc::new(Self {
            disk: Arc::new(disk),
            pending: Mutex::new(names.into()),
            writers: Semaphore::new(4),
        })))
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<Uuid>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    // Return false to use the normal completion writer when no durable
    // observation was made. Never withhold an upstream response on disk errors.
    pub(crate) async fn record(
        &self,
        store: &Store,
        observation: &GatewayCompletion,
        id: &str,
        modalities: &[ModalityTokenDetail],
    ) -> bool {
        let Some(usage) = observation.usage else {
            return false;
        };
        let id = id.trim();
        if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
            return false;
        }
        let mut modalities = modalities.to_owned();
        for m in &mut modalities {
            m.modality = match m.modality.trim().to_ascii_uppercase().as_str() {
                label @ ("TEXT" | "IMAGE" | "AUDIO" | "VIDEO" | "DOCUMENT") => label.to_owned(),
                _ => "OTHER".to_owned(),
            };
        }
        modalities.sort_by(|a, b| a.modality.cmp(&b.modality));
        if modalities
            .windows(2)
            .any(|pair| pair[0].modality == pair[1].modality)
        {
            tracing::warn!(attempt_id = %observation.attempt_id, "duplicate modality breakdown, using the standard database writer");
            return false;
        }
        let receipt = GatewayReceipt {
            organization_id: observation.scope.organization_id,
            project_id: observation.scope.project_id,
            attempt_id: observation.attempt_id,
            completion_id: id.to_owned(),
            usage,
            provider_model: observation
                .provider_model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty() && m.len() <= 200 && !m.chars().any(char::is_control))
                .map(str::to_owned),
            token_categories: observation.token_categories,
            finish_reasons: observation.finish_reasons.clone(),
            modalities,
        };
        let disk = self.disk.clone();
        let Ok(Ok((name, receipt))) =
            task::spawn_blocking(move || disk.append(&receipt).map(|id| (id, receipt))).await
        else {
            tracing::error!(attempt_id = %observation.attempt_id, "completion journal unavailable or full, using the database writer without crash recovery");
            return false;
        };
        self.commit(store, name, &receipt, false).await;
        true
    }

    async fn commit(
        &self,
        store: &Store,
        name: Uuid,
        receipt: &GatewayReceipt,
        replay: bool,
    ) -> Outcome {
        let Ok(_permit) = self.writers.acquire().await else {
            return Outcome::Retry;
        };
        // Retry only work on an already dispatched attempt. A queued receipt
        // also needs readback because a previous writer may have exited between
        // recording usage and finishing the individual ledgers.
        let mut result =
            retry_completion_write(receipt.attempt_id, || store.record_gateway_receipt(receipt))
                .await;
        if replay && result.is_ok() {
            result = store.verify_recovered_receipt(receipt).await;
        }
        match result {
            Ok(()) => {
                let disk = self.disk.clone();
                if matches!(
                    task::spawn_blocking(move || disk.retire(name)).await,
                    Ok(Ok(()))
                ) {
                    Outcome::Retired
                } else {
                    tracing::error!(record = %name, "durable completion journal cleanup needs review");
                    Outcome::CleanupUnconfirmed
                }
            }
            Err(StoreError::Database(_)) => {
                self.queue().push_back(name);
                tracing::warn!(record = %name, "completion retained for database recovery");
                Outcome::Retry
            }
            Err(_) => {
                tracing::error!(record = %name, "conflicting, invalid or unsettled completion retained for operator review");
                Outcome::Review
            }
        }
    }

    async fn replay(&self, store: &Store, name: Uuid) -> Outcome {
        let disk = self.disk.clone();
        match task::spawn_blocking(move || disk.load(name)).await {
            Ok(Ok(receipt)) => self.commit(store, name, &receipt, true).await,
            _ => {
                tracing::error!(record = %name, "unreadable completion retained for operator review");
                Outcome::Unreadable
            }
        }
    }

    pub(crate) fn spawn(
        self: Arc<Self>,
        store: Store,
        mut shutdown: watch::Receiver<bool>,
    ) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(5));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _=shutdown.changed()=>break,
                    _=ticker.tick()=>{}
                }
                let attempts = self.queue().len().min(16);
                for _ in 0..attempts {
                    if *shutdown.borrow() {
                        return;
                    }
                    let Some(name) = self.queue().pop_front() else {
                        break;
                    };
                    self.replay(&store, name).await;
                }
            }
        })
    }
}
