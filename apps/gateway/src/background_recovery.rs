//! Independent schedules for content maintenance and financial recovery.
//! Content has a dedicated bounded pool; financial scans keep their existing pool.
use niu_storage::Store;
use tokio::task::JoinHandle;

pub(crate) fn spawn(
    store: Store,
    content_store: Store,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> [JoinHandle<()>; 2] {
    let recovery_store = content_store;
    let mut cleanup_shutdown = shutdown.clone();
    let cleanup = tokio::spawn(async move {
        let mut interval = interval();
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = cleanup_shutdown.changed() => break,
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_generations_instructions()
                .await
                .is_err()
            {
                tracing::warn!("Expired generations instruction cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_video_composer_drafts()
                .await
                .is_err()
            {
                tracing::warn!("Expired video composer draft cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_chat_unsent_drafts()
                .await
                .is_err()
            {
                tracing::warn!("Expired chat unsent draft cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store.purge_expired_video_intents().await.is_err() {
                tracing::warn!("Expired video intent cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_request_payloads()
                .await
                .is_err()
            {
                tracing::warn!("Expired request payload cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_media_result_references()
                .await
                .is_err()
            {
                tracing::warn!("Expired media result cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_inspected_image_sources()
                .await
                .is_err()
            {
                tracing::warn!("Expired inspected image source cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .recover_interrupted_asset_image_ingestions()
                .await
                .is_err()
            {
                tracing::warn!("Interrupted image ingestion recovery requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .recover_interrupted_ingested_image_reads()
                .await
                .is_err()
            {
                tracing::warn!("Interrupted image readiness recovery requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store
                .purge_expired_workspace_provider_verification_sessions()
                .await
                .is_err()
            {
                tracing::warn!("Expired provider verification cleanup requires retry");
            }
            if *cleanup_shutdown.borrow() {
                break;
            }
            if recovery_store.purge_expired_key_secrets().await.is_err() {
                tracing::warn!("Expired API key secret cleanup requires retry");
            }
        }
    });
    let recovery_store = store;
    let mut financial_shutdown = shutdown;
    let financial = tokio::spawn(async move {
        let mut interval = interval();
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = financial_shutdown.changed() => break,
            }
            if *financial_shutdown.borrow() {
                break;
            }
            for failure in recovery_store.recover_financial_work().await {
                match failure {
                    niu_storage::FinancialRecoveryFailure::Attempts { stage, count } => {
                        tracing::warn!(
                            stage,
                            failures = count,
                            "Financial recovery requires retry"
                        );
                    }
                    niu_storage::FinancialRecoveryFailure::Storage { stage } => {
                        tracing::warn!(stage, "Financial recovery storage unavailable");
                    }
                }
            }
        }
    });
    [cleanup, financial]
}

fn interval() -> tokio::time::Interval {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval
}
