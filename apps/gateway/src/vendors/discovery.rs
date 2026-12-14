//! Durable background model discovery, bounded multi-page catalog fetching,
//! automatic readiness reconciliation, and canonical admin models API (J1 / B1 / G1 / H1).
//!
//! Guarantees:
//! - Opening a UI page (`GET`) never performs upstream discovery or mutates credentials.
//! - Complete authenticated empty catalogs (`succeeded_empty`, `discovered_count = 0`) are
//!   strictly separated from unqueried, timed out, rate-limited, region-restricted,
//!   partially paginated, or unsupported listings (`discovered_count = null`).
//! - Listing failures never invalidate a previously verified credential and preserve
//!   previously verified supply within its validity terms.

use std::collections::BTreeSet;
use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, header},
    response::IntoResponse,
};
use niu_storage::{
    DiscoveredCatalogModel, DiscoveryReceiptStatus, ModelReadinessStage, VendorDiscoveryClaim,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::watch, task::JoinHandle};
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

const MAX_DISCOVERY_PAGES: usize = 5;
const MAX_TOTAL_DISCOVERY_BYTES: usize = 4 * 1024 * 1024;
const MAX_SINGLE_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_OPENROUTER_KEY_BYTES: usize = 65_536;
const LEASE_SECONDS: i64 = 60;
const CLAIM_BATCH_LIMIT: i64 = 8;
const POLL_INTERVAL: Duration = Duration::from_secs(10);
const INITIAL_DELAY: Duration = Duration::from_millis(500);

const EMPTY_CATALOG_RECHECK_SECS: i64 = 30 * 60;
const NONEMPTY_CATALOG_REFRESH_SECS: i64 = 6 * 60 * 60;
const REGION_RESTRICTED_RECHECK_SECS: i64 = 30 * 60;
const RETRY_AFTER_MIN_SECS: i64 = 30;
const RETRY_AFTER_MAX_SECS: i64 = 30 * 60;

/// Enqueue durable discovery for `vendor_id` and wake the background worker immediately.
pub(crate) async fn trigger_vendor_discovery(state: &AppState, vendor_id: Uuid) {
    if state.vendor_cipher.is_none() {
        return;
    }
    match state.store.enqueue_vendor_discovery(vendor_id).await {
        Ok(true) => {
            state.discovery_notify.notify_one();
        }
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(vendor_id = %vendor_id, %error, "failed to enqueue vendor discovery");
        }
    }
}

/// Spawn the durable background model discovery reconciler.
pub(crate) fn spawn_worker(
    state: &AppState,
    mut shutdown: watch::Receiver<bool>,
) -> Option<JoinHandle<()>> {
    if std::env::var("NIU_DISABLE_DISCOVERY_WORKER")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
    {
        return None;
    }
    state.vendor_cipher.as_ref()?;
    let state = state.clone();
    let lease_owner = format!("discovery-{}", Uuid::new_v4());
    Some(tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(INITIAL_DELAY) => {}
            _ = shutdown.changed() => return,
        }
        if *shutdown.borrow() {
            return;
        }
        // Immediate startup reconciliation for any upgraded or newly saved keys lacking receipts.
        let _ = reconcile_due_once(&state, &lease_owner).await;

        let mut interval = tokio::time::interval(POLL_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        interval.tick().await;
        loop {
            tokio::select! {
                _ = state.discovery_notify.notified() => {}
                _ = interval.tick() => {}
                _ = shutdown.changed() => break,
            }
            if *shutdown.borrow() {
                break;
            }
            let _ = reconcile_due_once(&state, &lease_owner).await;
        }
    }))
}

/// Seed any missing receipts for enabled keys and execute one bounded batch of due
/// discovery work. Exposed for deterministic PG17 integration testing.
pub(crate) async fn reconcile_due_once(state: &AppState, lease_owner: &str) -> usize {
    if state.vendor_cipher.is_none() {
        return 0;
    }
    if let Err(error) = state.store.seed_missing_vendor_discovery_receipts().await {
        tracing::warn!(%error, "failed to seed missing vendor discovery receipts");
        return 0;
    }
    let claims = match state
        .store
        .claim_due_vendor_discovery(lease_owner, LEASE_SECONDS, CLAIM_BATCH_LIMIT)
        .await
    {
        Ok(claims) => claims,
        Err(error) => {
            tracing::warn!(%error, "failed to claim due vendor discovery jobs");
            return 0;
        }
    };
    let count = claims.len();
    for claim in claims {
        execute_claimed_discovery(state, claim).await;
    }
    count
}

enum DiscoveryFetchOutcome {
    Complete {
        vendor_revision: i64,
        inventory_scope: &'static str,
        models: Vec<DiscoveredCatalogModel>,
        refresh_catalog_entries: Vec<(String, Value)>,
    },
    Failed {
        status: DiscoveryReceiptStatus,
        error_code: &'static str,
        http_status: Option<i16>,
        retry_after_secs: Option<i64>,
    },
}

fn backoff_seconds_for_attempt(attempt: i32) -> i64 {
    match attempt.max(1) {
        1 => 120,
        2 => 300,
        3 => 900,
        _ => 1800,
    }
}

fn next_check_seconds_for_failure(
    status: DiscoveryReceiptStatus,
    attempt: i32,
    retry_after_secs: Option<i64>,
) -> Option<i64> {
    match status {
        DiscoveryReceiptStatus::Unsupported => None,
        DiscoveryReceiptStatus::RegionRestricted => Some(REGION_RESTRICTED_RECHECK_SECS),
        DiscoveryReceiptStatus::RateLimited => {
            let secs = retry_after_secs
                .map(|s| s.clamp(RETRY_AFTER_MIN_SECS, RETRY_AFTER_MAX_SECS))
                .unwrap_or_else(|| backoff_seconds_for_attempt(attempt));
            Some(secs)
        }
        DiscoveryReceiptStatus::Timeout
        | DiscoveryReceiptStatus::Incomplete
        | DiscoveryReceiptStatus::TransientError => Some(backoff_seconds_for_attempt(attempt)),
        DiscoveryReceiptStatus::CredentialRejected => {
            // Re-check periodically without invalidating a good credential from a listing call.
            Some(REGION_RESTRICTED_RECHECK_SECS)
        }
        _ => None,
    }
}

async fn execute_claimed_discovery(state: &AppState, claim: VendorDiscoveryClaim) {
    let outcome = fetch_vendor_catalog_for_discovery(state, claim.vendor_id).await;
    match outcome {
        DiscoveryFetchOutcome::Complete {
            vendor_revision,
            inventory_scope,
            models,
            refresh_catalog_entries,
        } => {
            let next_secs = if models.is_empty() {
                EMPTY_CATALOG_RECHECK_SECS
            } else {
                NONEMPTY_CATALOG_REFRESH_SECS
            };
            match state
                .store
                .record_vendor_discovery_success(
                    claim.vendor_id,
                    claim.generation,
                    claim.credential_version,
                    inventory_scope,
                    &models,
                    Some(next_secs),
                )
                .await
            {
                Ok(true) => {
                    if !refresh_catalog_entries.is_empty() {
                        // Use the exact vendor revision observed before the upstream fetch so a
                        // concurrent key rotation or endpoint edit atomically rejects stale metadata.
                        let _ = state
                            .store
                            .refresh_vendor_catalog(
                                claim.vendor_id,
                                vendor_revision,
                                refresh_catalog_entries,
                            )
                            .await;
                    }
                }
                Ok(false) => {
                    tracing::debug!(
                        vendor_id = %claim.vendor_id,
                        generation = claim.generation,
                        "discarded stale discovery completion after concurrent claim"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        vendor_id = %claim.vendor_id,
                        %error,
                        "failed to persist vendor discovery success receipt"
                    );
                }
            }
        }
        DiscoveryFetchOutcome::Failed {
            status,
            error_code,
            http_status,
            retry_after_secs,
        } => {
            let next_check_secs =
                next_check_seconds_for_failure(status, claim.attempt_count, retry_after_secs);
            if let Err(error) = state
                .store
                .record_vendor_discovery_failure(
                    claim.vendor_id,
                    claim.generation,
                    claim.credential_version,
                    status,
                    error_code,
                    http_status,
                    next_check_secs,
                )
                .await
            {
                tracing::warn!(
                    vendor_id = %claim.vendor_id,
                    %error,
                    "failed to persist vendor discovery failure receipt"
                );
            }
        }
    }
}

async fn read_bounded_bytes(
    response: &mut reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            "timeout"
        } else {
            "upstream_unreachable"
        }
    })? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err("catalog_incomplete");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<i64> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim();
    raw.parse::<i64>()
        .ok()
        .map(|secs| secs.clamp(0, RETRY_AFTER_MAX_SECS))
}

fn body_looks_like_region_or_policy_restriction(body: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_lowercase();
    lower.contains("region")
        || lower.contains("country")
        || lower.contains("territory")
        || lower.contains("geo")
        || lower.contains("location is not supported")
        || lower.contains("not available in your")
        || lower.contains("unsupported_country")
        || lower.contains("legal reasons")
        || lower.contains("unavailable for legal")
}

fn classify_non_success_status(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    body: &[u8],
) -> DiscoveryFetchOutcome {
    let code_i16 = i16::try_from(status.as_u16()).ok();
    if status == reqwest::StatusCode::REQUEST_TIMEOUT
        || status == reqwest::StatusCode::GATEWAY_TIMEOUT
    {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::Timeout,
            error_code: "timeout",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::RateLimited,
            error_code: "rate_limited",
            http_status: code_i16,
            retry_after_secs: parse_retry_after(headers),
        };
    }
    if status == reqwest::StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::RegionRestricted,
            error_code: "region_restricted",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
    {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::Unsupported,
            error_code: "catalog_unsupported",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        if body_looks_like_region_or_policy_restriction(body) {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::RegionRestricted,
                error_code: "region_restricted",
                http_status: code_i16,
                retry_after_secs: None,
            };
        }
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::CredentialRejected,
            error_code: "credential_rejected",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::CredentialRejected,
            error_code: "credential_rejected",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    if status.is_redirection() {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::TransientError,
            error_code: "redirect_blocked",
            http_status: code_i16,
            retry_after_secs: None,
        };
    }
    DiscoveryFetchOutcome::Failed {
        status: DiscoveryReceiptStatus::TransientError,
        error_code: "upstream_error",
        http_status: code_i16,
        retry_after_secs: None,
    }
}

/// Resolve canonical public model ID matching `niu_public_model_id(endpoint, upstream)`
/// in SQL without concatenating channel slugs or merging distinct versions.
pub(crate) fn canonical_model_id_for_endpoint(api_base: &str, upstream_model: &str) -> String {
    let trimmed_base = api_base.trim().trim_end_matches('/');
    let stripped_upstream = upstream_model
        .trim()
        .strip_prefix("models/")
        .unwrap_or(upstream_model.trim());
    let candidate = match trimmed_base {
        "https://generativelanguage.googleapis.com/v1beta" => {
            format!("google/{stripped_upstream}")
        }
        "https://api.typesafe.ai/v1" => format!("typesafe/{}", upstream_model.trim()),
        "https://api.openai.com/v1" => format!("openai/{}", upstream_model.trim()),
        "https://api.anthropic.com/v1" => format!("anthropic/{}", upstream_model.trim()),
        "https://api.deepseek.com" | "https://api.deepseek.com/v1" => {
            format!("deepseek/{}", upstream_model.trim())
        }
        "https://dashscope.aliyuncs.com/compatible-mode/v1" => {
            format!("qwen/{}", upstream_model.trim())
        }
        _ => upstream_model.trim().to_owned(),
    };
    if candidate.len() <= 200 {
        candidate
    } else {
        upstream_model.trim().chars().take(200).collect()
    }
}

fn gemini_entry_supports_inference(raw: &Value) -> bool {
    let Some(methods) = raw.get("supportedGenerationMethods").and_then(Value::as_array) else {
        return true;
    };
    if methods.is_empty() {
        return true;
    }
    methods.iter().any(|m| {
        matches!(
            m.as_str(),
            Some(
                "generateContent"
                    | "streamGenerateContent"
                    | "predict"
                    | "predictLongRunning"
                    | "generateImages"
                    | "embedContent"
            )
        )
    })
}

async fn fetch_vendor_catalog_for_discovery(
    state: &AppState,
    vendor_id: Uuid,
) -> DiscoveryFetchOutcome {
    let vendor = match state.store.vendor(vendor_id).await {
        Ok(Some(v)) => v,
        _ => {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::TransientError,
                error_code: "vendor_unavailable",
                http_status: None,
                retry_after_secs: None,
            };
        }
    };
    let integration = match state.store.vendor_integration(vendor_id).await {
        Ok(Some(i)) => i,
        _ => {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::TransientError,
                error_code: "vendor_unavailable",
                http_status: None,
                retry_after_secs: None,
            };
        }
    };
    let ciphertext = match state.store.vendor_credential_ciphertext(vendor_id).await {
        Ok(Some(bytes)) if !bytes.is_empty() => bytes,
        _ => {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::CredentialRejected,
                error_code: "credential_missing",
                http_status: None,
                retry_after_secs: None,
            };
        }
    };
    let Some(cipher) = state.vendor_cipher.as_ref() else {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::TransientError,
            error_code: "encryption_unavailable",
            http_status: None,
            retry_after_secs: None,
        };
    };
    let Ok(api_key) = cipher.open(vendor_id, &ciphertext) else {
        return DiscoveryFetchOutcome::Failed {
            status: DiscoveryReceiptStatus::TransientError,
            error_code: "credential_unreadable",
            http_status: None,
            retry_after_secs: None,
        };
    };

    let is_openrouter = integration.effective_type == "openrouter";
    let is_typesafe = integration.effective_type == "typesafe"
        || crate::typesafe::matches(&vendor.api_base);
    let catalog_adapter = if is_openrouter {
        "openrouter"
    } else if is_typesafe {
        "typesafe"
    } else {
        vendor.adapter.as_str()
    };
    let catalog_path = if is_openrouter {
        "models/user"
    } else {
        "models"
    };
    let endpoint = format!("{}/{catalog_path}", vendor.api_base.trim_end_matches('/'));
    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(2, 15));
    let client = match crate::upstream::configured_client_for_endpoint(state, &endpoint, timeout)
        .await
    {
        Ok(c) => c,
        Err(crate::upstream::EndpointError::PrivateAddress) => {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::TransientError,
                error_code: "endpoint_blocked",
                http_status: None,
                retry_after_secs: None,
            };
        }
        Err(_) => {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::TransientError,
                error_code: "upstream_unreachable",
                http_status: None,
                retry_after_secs: None,
            };
        }
    };

    if is_openrouter {
        let key_endpoint = format!("{}/key", vendor.api_base.trim_end_matches('/'));
        let mut resp = match client
            .get(&key_endpoint)
            .bearer_auth(&api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return DiscoveryFetchOutcome::Failed {
                    status: if e.is_timeout() {
                        DiscoveryReceiptStatus::Timeout
                    } else {
                        DiscoveryReceiptStatus::TransientError
                    },
                    error_code: if e.is_timeout() {
                        "timeout"
                    } else {
                        "upstream_unreachable"
                    },
                    http_status: None,
                    retry_after_secs: None,
                };
            }
        };
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = read_bounded_bytes(&mut resp, MAX_OPENROUTER_KEY_BYTES)
            .await
            .unwrap_or_default();
        if !status.is_success() {
            return classify_non_success_status(status, &headers, &bytes);
        }
        let Ok(identity) = serde_json::from_slice::<Value>(&bytes) else {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::Incomplete,
                error_code: "invalid_catalog_response",
                http_status: None,
                retry_after_secs: None,
            };
        };
        if identity["data"]["label"].as_str().is_none()
            || identity["data"]["is_free_tier"].as_bool().is_none()
        {
            return DiscoveryFetchOutcome::Failed {
                status: DiscoveryReceiptStatus::Incomplete,
                error_code: "invalid_catalog_response",
                http_status: None,
                retry_after_secs: None,
            };
        }
    }

    // Determine whether this integration exposes machine-readable prices (e.g. OpenRouter)
    // vs official human-readable pricing pages (e.g. Google/OpenAI/Anthropic/TypeSafe).
    let has_machine_readable_pricing = crate::providers::adapters::find(&integration.effective_type)
        .is_some_and(|a| {
            matches!(
                a.descriptor().price_support,
                crate::providers::adapters::PriceSupport::ModelCatalog
            )
        });

    let mut total_bytes = 0usize;
    let mut raw_models: Vec<Value> = Vec::new();
    let mut next_page_token: Option<String> = None;
    let mut after_id: Option<String> = None;

    for page_idx in 0..MAX_DISCOVERY_PAGES {
        let mut req = client
            .get(&endpoint)
            .header(reqwest::header::ACCEPT, "application/json");
        if catalog_adapter == "anthropic" {
            req = req
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01")
                .query(&[("limit", "1000")]);
            if let Some(ref cursor) = after_id {
                req = req.query(&[("after_id", cursor.as_str())]);
            }
        } else if catalog_adapter == "gemini" {
            req = req
                .header("x-goog-api-key", &api_key)
                .query(&[("pageSize", "1000")]);
            if let Some(ref token) = next_page_token {
                req = req.query(&[("pageToken", token.as_str())]);
            }
        } else {
            req = req.bearer_auth(&api_key);
            if is_openrouter {
                req = req.query(&[("output_modalities", "all")]);
            }
        }

        let mut resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                return DiscoveryFetchOutcome::Failed {
                    status: if e.is_timeout() {
                        DiscoveryReceiptStatus::Timeout
                    } else {
                        DiscoveryReceiptStatus::TransientError
                    },
                    error_code: if e.is_timeout() {
                        "timeout"
                    } else {
                        "upstream_unreachable"
                    },
                    http_status: None,
                    retry_after_secs: None,
                };
            }
        };
        let status = resp.status();
        let headers = resp.headers().clone();
        if !status.is_success() {
            let err_bytes = read_bounded_bytes(&mut resp, 8192).await.unwrap_or_default();
            return classify_non_success_status(status, &headers, &err_bytes);
        }

        let remaining = MAX_TOTAL_DISCOVERY_BYTES.saturating_sub(total_bytes);
        let page_cap = remaining.min(MAX_SINGLE_PAGE_BYTES);
        let bytes = match read_bounded_bytes(&mut resp, page_cap).await {
            Ok(b) => b,
            Err("timeout") => {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Timeout,
                    error_code: "timeout",
                    http_status: None,
                    retry_after_secs: None,
                };
            }
            Err("catalog_incomplete") => {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "catalog_incomplete",
                    http_status: None,
                    retry_after_secs: None,
                };
            }
            Err(_) => {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::TransientError,
                    error_code: "upstream_unreachable",
                    http_status: None,
                    retry_after_secs: None,
                };
            }
        };
        total_bytes = total_bytes.saturating_add(bytes.len());

        let doc: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "invalid_catalog_response",
                    http_status: None,
                    retry_after_secs: None,
                };
            }
        };

        if catalog_adapter == "gemini" {
            let Some(models_arr) = doc.get("models").and_then(Value::as_array) else {
                // Gemini returns `{}` when a credential sees 0 models on an empty page ONLY if
                // `models` is absent AND no `error` / `nextPageToken` exists; require `models`
                // array for strict confirmation so malformed JSON is never mistaken for 0.
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "invalid_catalog_response",
                    http_status: None,
                    retry_after_secs: None,
                };
            };
            for item in models_arr {
                if !gemini_entry_supports_inference(item) {
                    continue;
                }
                let Some(id) = item
                    .get("name")
                    .and_then(Value::as_str)
                    .and_then(|n| n.strip_prefix("models/"))
                    .filter(|id| !id.is_empty() && id.len() <= 200)
                else {
                    continue;
                };
                raw_models.push(json!({
                    "id": id,
                    "name": item.get("displayName"),
                    "description": item.get("description"),
                    "context_length": item.get("inputTokenLimit"),
                    "top_provider": { "max_completion_tokens": item.get("outputTokenLimit") }
                }));
            }
            let next_tok = doc
                .get("nextPageToken")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty());
            if let Some(tok) = next_tok {
                if page_idx + 1 >= MAX_DISCOVERY_PAGES {
                    return DiscoveryFetchOutcome::Failed {
                        status: DiscoveryReceiptStatus::Incomplete,
                        error_code: "catalog_incomplete",
                        http_status: None,
                        retry_after_secs: None,
                    };
                }
                next_page_token = Some(tok.to_owned());
                continue;
            }
            break;
        } else if catalog_adapter == "anthropic" {
            let Some(models_arr) = doc.get("data").and_then(Value::as_array) else {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "invalid_catalog_response",
                    http_status: None,
                    retry_after_secs: None,
                };
            };
            raw_models.extend(models_arr.iter().cloned());
            let has_more = doc.get("has_more").and_then(Value::as_bool);
            match has_more {
                Some(false) => break,
                Some(true) => {
                    let cursor = doc
                        .get("last_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty());
                    if page_idx + 1 >= MAX_DISCOVERY_PAGES || cursor.is_none() {
                        return DiscoveryFetchOutcome::Failed {
                            status: DiscoveryReceiptStatus::Incomplete,
                            error_code: "catalog_incomplete",
                            http_status: None,
                            retry_after_secs: None,
                        };
                    }
                    after_id = cursor.map(str::to_owned);
                    continue;
                }
                None => {
                    return DiscoveryFetchOutcome::Failed {
                        status: DiscoveryReceiptStatus::Incomplete,
                        error_code: "catalog_incomplete",
                        http_status: None,
                        retry_after_secs: None,
                    };
                }
            }
        } else if catalog_adapter == "typesafe" {
            let Some(models_arr) = doc.get("models").and_then(Value::as_array) else {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "invalid_catalog_response",
                    http_status: None,
                    retry_after_secs: None,
                };
            };
            for item in models_arr {
                let Some(id) = item
                    .get("name")
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty() && id.len() <= 200)
                else {
                    continue;
                };
                raw_models.push(json!({
                    "id": id,
                    "name": item.get("name").or_else(|| item.get("id")),
                    "description": item.get("description"),
                }));
            }
            break;
        } else {
            let Some(models_arr) = doc.get("data").and_then(Value::as_array) else {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "invalid_catalog_response",
                    http_status: None,
                    retry_after_secs: None,
                };
            };
            if doc.get("has_more").and_then(Value::as_bool) == Some(true) {
                return DiscoveryFetchOutcome::Failed {
                    status: DiscoveryReceiptStatus::Incomplete,
                    error_code: "catalog_incomplete",
                    http_status: None,
                    retry_after_secs: None,
                };
            }
            raw_models.extend(models_arr.iter().cloned());
            break;
        }
    }

    let mut seen = BTreeSet::new();
    let mut models = Vec::new();
    let mut refresh_catalog_entries = Vec::new();
    for raw in &raw_models {
        let Some(upstream_id) = raw
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.len() <= 200)
        else {
            continue;
        };
        if !seen.insert(upstream_id.to_owned()) {
            continue;
        }
        let metadata = crate::providers::adapters::metadata(&integration.effective_type, raw);
        let display_name = raw
            .get("name")
            .or_else(|| raw.get("display_name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 300)
            .or(metadata.name.as_deref())
            .map(str::to_owned);
        let metadata_json = serde_json::to_value(&metadata).unwrap_or_else(|_| json!({}));
        refresh_catalog_entries.push((upstream_id.to_owned(), metadata_json.clone()));

        let canonical_id = canonical_model_id_for_endpoint(&vendor.api_base, upstream_id);
        let (initial_unpriced_stage, initial_unpriced_error_code) = if has_machine_readable_pricing
        {
            (ModelReadinessStage::CheckingPricing, None)
        } else {
            (
                ModelReadinessStage::CheckingPricing,
                Some("missing_procurement_basis".to_owned()),
            )
        };

        models.push(DiscoveredCatalogModel {
            upstream_model: upstream_id.to_owned(),
            canonical_model_id: canonical_id,
            display_name,
            catalog_metadata: metadata_json,
            initial_unpriced_stage,
            initial_unpriced_error_code,
        });
    }

    DiscoveryFetchOutcome::Complete {
        vendor_revision: vendor.revision,
        inventory_scope: if is_openrouter {
            "credential_filtered"
        } else {
            "instance_reported"
        },
        models,
        refresh_catalog_entries,
    }
}

#[derive(Debug, Deserialize)]
pub struct AdminModelsQuery {
    pub provider: Option<String>,
    pub q: Option<String>,
}

/// Pure read-only canonical admin model index (`GET /api/v1/admin/models`).
/// ```openapi
/// {
///   "path": "/api/v1/admin/models",
///   "method": "get",
///   "operation": {
///     "operationId": "listAdminModels",
///     "tags": ["Providers"],
///     "summary": "List distinct canonical platform models with per-provider readiness and source progress",
///     "description": "Platform administrators only. Returns distinct canonical public models deduplicated across keys and providers, optionally filtered by durable readable provider slug or ID (?provider=) and search query (?q=). Pure read with zero upstream side effects on open. Counts verified ready supply strictly within the requested scope while distinguishing global availability (served_elsewhere). Excludes provider credentials and raw upstream errors.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       {
///         "name": "provider",
///         "in": "query",
///         "required": false,
///         "schema": { "type": "string", "maxLength": 200 },
///         "description": "Optional durable provider slug or UUID to scope the model index."
///       },
///       {
///         "name": "q",
///         "in": "query",
///         "required": false,
///         "schema": { "type": "string", "maxLength": 200 },
///         "description": "Optional case-insensitive filter across canonical model ID, display name, upstream model ID, and provider name."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Canonical model index with readiness summary and admin-only source progress.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["summary", "data"],
///               "properties": {
///                 "provider": { "type": ["object", "null"] },
///                 "summary": { "type": "object" },
///                 "data": { "type": "array", "items": { "type": "object" } }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Invalid or expired administrative credential." },
///       "403": { "description": "Platform administration permission required." },
///       "404": { "description": "Requested provider filter does not exist." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn list_admin_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminModelsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let Some(response) = state
        .store
        .list_admin_models(query.provider.as_deref(), query.q.as_deref())
        .await
        .map_err(ApiError::from_store)?
    else {
        return Err(ApiError::not_found());
    };
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::to_value(response).map_err(|_| ApiError::unavailable())?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_model_id_preserves_distinct_versions_and_publishers() {
        assert_eq!(
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-2.5-flash"
            ),
            "google/gemini-2.5-flash"
        );
        assert_eq!(
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-3.5-flash-lite"
            ),
            "google/gemini-3.5-flash-lite"
        );
        assert_eq!(
            canonical_model_id_for_endpoint("https://api.typesafe.ai/v1", "jev-1"),
            "typesafe/jev-1"
        );
        assert_eq!(
            canonical_model_id_for_endpoint("https://custom.example.com/v1", "my-custom-model"),
            "my-custom-model"
        );
    }

    #[test]
    fn region_restriction_451_and_timeout_never_report_empty_and_schedule_recheck() {
        let headers = reqwest::header::HeaderMap::new();
        let outcome = classify_non_success_status(
            reqwest::StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
            &headers,
            b"{\"error\":\"unavailable for legal reasons\"}",
        );
        match outcome {
            DiscoveryFetchOutcome::Failed {
                status,
                error_code,
                http_status,
                ..
            } => {
                assert_eq!(status, DiscoveryReceiptStatus::RegionRestricted);
                assert_eq!(error_code, "region_restricted");
                assert_eq!(http_status, Some(451));
                assert!(next_check_seconds_for_failure(status, 1, None).is_some());
            }
            _ => panic!("expected Failed outcome for 451"),
        }

        let unsupported =
            classify_non_success_status(reqwest::StatusCode::NOT_FOUND, &headers, b"Not Found");
        match unsupported {
            DiscoveryFetchOutcome::Failed {
                status, error_code, ..
            } => {
                assert_eq!(status, DiscoveryReceiptStatus::Unsupported);
                assert_eq!(error_code, "catalog_unsupported");
                assert!(next_check_seconds_for_failure(status, 1, None).is_none());
            }
            _ => panic!("expected Unsupported outcome for 404"),
        }
    }
}
