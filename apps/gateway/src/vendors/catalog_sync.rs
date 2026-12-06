//! Bounded background synchronization for descriptive upstream model catalog metadata
//! (`supported_parameters`, `max_completion_tokens`, `context_length`, modalities).
//!
//! Never modifies routes, pricing, billing, or provider offer qualifications: updates
//! run strictly through `Store::refresh_vendor_catalog` under `catalog_refresh`.

use std::time::Duration;

use tokio::{sync::watch, task::JoinHandle};

use crate::state::AppState;

const INITIAL_DELAY: Duration = Duration::from_secs(3);
const PERIODIC_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Run one non-destructive descriptive metadata refresh pass across eligible vendors.
/// Returns the total number of model rows whose catalog metadata changed.
pub(crate) async fn sync_once(state: &AppState, missing_supported_parameters_only: bool) -> u64 {
    if state.vendor_cipher.is_none() {
        return 0;
    }
    let vendors = match state
        .store
        .vendors_for_catalog_sync(missing_supported_parameters_only)
        .await
    {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(%error, "catalog metadata sync failed to list eligible vendors");
            return 0;
        }
    };
    let mut total_updated = 0u64;
    for vendor_id in vendors {
        let (revision, result) =
            match super::api::read_vendor_catalog_internal(state, vendor_id).await {
                Ok(pair) => pair,
                Err(_) => {
                    tracing::debug!(
                        vendor_id = %vendor_id,
                        "skipping vendor during background catalog metadata sync"
                    );
                    continue;
                }
            };
        let entries: Vec<(String, serde_json::Value)> = result["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| Some((entry["id"].as_str()?.to_owned(), entry["catalog"].clone())))
            .collect();
        if entries.is_empty() {
            continue;
        }
        match state
            .store
            .refresh_vendor_catalog(vendor_id, revision, entries)
            .await
        {
            Ok(updated) => {
                total_updated += updated;
                if updated > 0 {
                    tracing::info!(
                        vendor_id = %vendor_id,
                        updated,
                        "refreshed descriptive model catalog metadata"
                    );
                }
            }
            Err(error) => {
                tracing::debug!(
                    vendor_id = %vendor_id,
                    %error,
                    "background catalog metadata refresh skipped due to concurrent change or store error"
                );
            }
        }
    }
    total_updated
}

pub(crate) fn spawn(
    state: &AppState,
    mut shutdown: watch::Receiver<bool>,
) -> Option<JoinHandle<()>> {
    if std::env::var("NIU_DISABLE_CATALOG_SYNC")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
    {
        return None;
    }
    state.vendor_cipher.as_ref()?;
    let state = state.clone();
    Some(tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(INITIAL_DELAY) => {}
            _ = shutdown.changed() => return,
        }
        if *shutdown.borrow() {
            return;
        }
        // On boot, immediately backfill vendors with legacy empty supported_parameters
        // so capabilities.reasoning and catalog.supported_parameters populate automatically.
        let _ = sync_once(&state, true).await;

        let mut interval = tokio::time::interval(PERIODIC_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Consume immediate first tick so periodic runs happen every 6 hours.
        interval.tick().await;
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = shutdown.changed() => break,
            }
            if *shutdown.borrow() {
                break;
            }
            let _ = sync_once(&state, false).await;
        }
    }))
}
