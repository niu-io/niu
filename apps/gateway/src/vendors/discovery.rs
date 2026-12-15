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
    DiscoveredCatalogModel, DiscoveryReceiptStatus, ModelReadinessStage, ModelReadinessWorkItem,
    OperatorAuditActor, ProviderOfferInput, ProviderOfferSchedule, VendorDiscoveryClaim,
    VendorModelInput, vendor_account_scope_key,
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
    let _ = reconcile_isolated_credentials_once(state, lease_owner).await;
    let _ = reconcile_model_readiness_once(
        state,
        lease_owner,
        None,
        16,
        OperatorAuditActor::Installation,
    )
    .await;
    count
}

fn revalidation_backoff_seconds(attempt: i32) -> i64 {
    match attempt {
        ..=1 => 30,
        2 => 60,
        3 => 120,
        4 => 300,
        5 => 600,
        _ => 900,
    }
}

/// AO1 (.107): Independent, bounded automatic revalidation for isolated credentials.
/// Prefers an authoritative non-billable credential check first, then verifies the
/// current active route(s) with a bounded platform-funded readiness probe under
/// existing authorization before clearing isolation and retiring active incidents.
/// Never replays customer traffic, never charges customers, and never clears a
/// newer credential revision or paused/deleted key.
pub(crate) async fn reconcile_isolated_credentials_once(
    state: &AppState,
    lease_owner: &str,
) -> usize {
    let Some(cipher) = state.vendor_cipher.as_ref() else {
        return 0;
    };
    let claims = match state
        .store
        .claim_due_isolated_credential_revalidations(lease_owner, LEASE_SECONDS, CLAIM_BATCH_LIMIT)
        .await
    {
        Ok(claims) => claims,
        Err(error) => {
            tracing::warn!(%error, "failed to claim due isolated credential revalidations");
            return 0;
        }
    };
    let count = claims.len();
    for claim in claims {
        let next_attempt = claim.revalidation_attempts.saturating_add(1);
        let Ok(secret) = cipher.open(claim.vendor_id, &claim.credential_ciphertext) else {
            let _ = state
                .store
                .reschedule_isolated_credential_revalidation(
                    claim.vendor_id,
                    claim.credential_version,
                    lease_owner,
                    "credential_unavailable",
                    revalidation_backoff_seconds(next_attempt),
                )
                .await;
            continue;
        };

        // Step A: Authoritative non-billable credential verification first (AO1 291).
        let preset_id = claim.preset_id.as_deref().unwrap_or("custom");
        let verify_outcome = crate::vendors::credential_lifecycle::verify_upstream_credential(
            state,
            preset_id,
            &claim.adapter,
            &claim.api_base,
            &secret,
            &[],
            next_attempt,
        )
        .await;
        match verify_outcome {
            crate::vendors::credential_lifecycle::VerifyOutcome::Verified
            | crate::vendors::credential_lifecycle::VerifyOutcome::BatchContinue => {}
            crate::vendors::credential_lifecycle::VerifyOutcome::DefinitiveRejection {
                code,
                ..
            } => {
                let _ = state
                    .store
                    .reschedule_isolated_credential_revalidation(
                        claim.vendor_id,
                        claim.credential_version,
                        lease_owner,
                        code,
                        revalidation_backoff_seconds(next_attempt),
                    )
                    .await;
                continue;
            }
            crate::vendors::credential_lifecycle::VerifyOutcome::TransientError {
                code,
                retry_after_seconds,
                ..
            } => {
                let delay = retry_after_seconds
                    .max(revalidation_backoff_seconds(next_attempt))
                    .clamp(30, 900);
                let _ = state
                    .store
                    .reschedule_isolated_credential_revalidation(
                        claim.vendor_id,
                        claim.credential_version,
                        lease_owner,
                        code,
                        delay,
                    )
                    .await;
                continue;
            }
            crate::vendors::credential_lifecycle::VerifyOutcome::UncertainExecution {
                code,
                ..
            } => {
                let _ = state
                    .store
                    .reschedule_isolated_credential_revalidation(
                        claim.vendor_id,
                        claim.credential_version,
                        lease_owner,
                        code,
                        revalidation_backoff_seconds(next_attempt),
                    )
                    .await;
                continue;
            }
            crate::vendors::credential_lifecycle::VerifyOutcome::StaleOrSuperseded => {
                continue;
            }
        }

        // Step B: Platform-funded readiness check on current enabled route(s) under existing
        // authorization before restoring live customer traffic (AO1 291–294).
        let routes = match state
            .store
            .vendor_active_revalidation_routes(claim.vendor_id, 4)
            .await
        {
            Ok(rows) => rows,
            Err(_) => {
                let _ = state
                    .store
                    .reschedule_isolated_credential_revalidation(
                        claim.vendor_id,
                        claim.credential_version,
                        lease_owner,
                        "route_lookup_failed",
                        revalidation_backoff_seconds(next_attempt),
                    )
                    .await;
                continue;
            }
        };

        let mut verified_aliases: Vec<String> = Vec::new();
        let mut last_probe_err: &'static str = "probe_failed";
        for (alias, upstream_model, observed_version) in &routes {
            match probe_revalidation_route(
                state,
                &claim.adapter,
                &claim.api_base,
                &secret,
                upstream_model,
                observed_version.as_deref(),
            )
            .await
            {
                Ok(()) => verified_aliases.push(alias.clone()),
                Err(code) => last_probe_err = code,
            }
        }

        if routes.is_empty() || !verified_aliases.is_empty() {
            match state
                .store
                .complete_isolated_credential_revalidation_recovered(
                    claim.vendor_id,
                    claim.credential_version,
                    lease_owner,
                    &verified_aliases,
                )
                .await
            {
                Ok(true) => {
                    *state.route_registry.write().await = None;
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(
                        vendor_id = %claim.vendor_id,
                        %error,
                        "failed to finalize automatic credential recovery"
                    );
                }
            }
        } else {
            let _ = state
                .store
                .reschedule_isolated_credential_revalidation(
                    claim.vendor_id,
                    claim.credential_version,
                    lease_owner,
                    last_probe_err,
                    revalidation_backoff_seconds(next_attempt),
                )
                .await;
        }
    }
    count
}

async fn probe_revalidation_route(
    state: &AppState,
    protocol: &str,
    api_base: &str,
    api_key: &str,
    upstream_model: &str,
    expected_observed_version: Option<&str>,
) -> Result<(), &'static str> {
    let base = api_base.trim().trim_end_matches('/');
    let is_typesafe = crate::typesafe::matches(base);
    let (url, mut payload) = if is_typesafe {
        (
            format!("{base}/systemone"),
            json!({
                "model": upstream_model,
                "state": { "probe": "readiness" },
                "questions": {
                    "ready": {
                        "type": "noul",
                        "instructions": "Is this a readiness verification check?"
                    }
                }
            }),
        )
    } else if protocol == "gemini" {
        let model_seg = upstream_model.strip_prefix("models/").unwrap_or(upstream_model);
        (
            format!("{base}/models/{model_seg}:generateContent"),
            json!({
                "contents": [{ "role": "user", "parts": [{ "text": "Reply with OK." }] }],
                "generationConfig": { "maxOutputTokens": 8 }
            }),
        )
    } else if protocol == "anthropic" {
        (
            format!("{base}/messages"),
            json!({
                "model": upstream_model,
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "Reply with OK." }]
            }),
        )
    } else {
        (
            format!("{base}/chat/completions"),
            json!({
                "model": upstream_model,
                "messages": [{ "role": "user", "content": "Reply with OK." }],
                "max_tokens": 8
            }),
        )
    };

    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(5, 20));
    let client = crate::upstream::configured_client_for_endpoint(state, &url, timeout)
        .await
        .map_err(|_| "endpoint_blocked")?;

    let mut did_max_completion_retry = false;
    loop {
        let mut req = client
            .post(&url)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&payload);
        if protocol == "gemini" {
            req = req.header("x-goog-api-key", api_key);
        } else if protocol == "anthropic" {
            req = req
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01");
        } else {
            req = req.bearer_auth(api_key);
        }
        let mut resp = req.send().await.map_err(|err| {
            if err.is_timeout() {
                "probe_timeout"
            } else {
                "upstream_unreachable"
            }
        })?;
        let status = resp.status();
        let bytes = read_bounded_bytes(&mut resp, 262_144)
            .await
            .unwrap_or_default();
        if !status.is_success() {
            let text_lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            if status == reqwest::StatusCode::BAD_REQUEST
                && !did_max_completion_retry
                && !is_typesafe
                && protocol != "gemini"
                && protocol != "anthropic"
                && text_lower.contains("max_completion_tokens")
            {
                did_max_completion_retry = true;
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("max_tokens");
                    obj.insert("max_completion_tokens".to_owned(), json!(16));
                }
                continue;
            }
            return Err(match status.as_u16() {
                401 => "authentication_rejected",
                403 => "account_restricted",
                429 => "rate_limited",
                _ => "probe_http_error",
            });
        }
        let doc: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid_probe_response")?;
        let verified_proof = if is_typesafe {
            doc.get("answers")
                .and_then(|a| a.get("ready"))
                .and_then(|r| r.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("noul"))
                && doc
                    .get("usage")
                    .is_some_and(|u| u.get("input_tokens").and_then(Value::as_i64).is_some() && u.get("output_tokens").and_then(Value::as_i64).is_some())
        } else if protocol == "gemini" {
            doc.get("candidates")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        } else if protocol == "anthropic" {
            doc.get("content")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        } else {
            doc.get("choices")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        };
        if !verified_proof {
            return Err("probe_missing_generation_proof");
        }
        if let Some(prev) = expected_observed_version
            && let Some(curr) = doc
                .get("model")
                .or_else(|| doc.get("modelVersion"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && !prev.eq_ignore_ascii_case(curr)
        {
            return Err("model_version_mismatch");
        }
        return Ok(());
    }
}

/// Claim and process one bounded batch of discovered/pricing/verifying models across
/// enabled keys using exclusive `FOR UPDATE SKIP LOCKED` leases: resolves real pricing
/// evidence or account procurement terms, materializes routes & active offers, runs
/// bounded live execution probes, and publishes verified models (B1 / P0 .59).
pub(crate) async fn reconcile_model_readiness_once(
    state: &AppState,
    lease_owner: &str,
    provider_filter: Option<Uuid>,
    limit: i64,
    actor: OperatorAuditActor,
) -> usize {
    if state.vendor_cipher.is_none() {
        return 0;
    }
    let items = match state
        .store
        .claim_due_model_readiness_work(lease_owner, LEASE_SECONDS, provider_filter, limit)
        .await
    {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(%error, "failed to claim due model readiness work");
            return 0;
        }
    };
    let count = items.len();
    for item in items {
        reconcile_single_model_readiness(state, item, actor).await;
    }
    // Reconcile any pre-0481 upgraded multi-source routes into provider_managed pools
    // safely inside begin_route_write()/commit_route_write() (.68/.72).
    if let Ok(unpooled) = state
        .store
        .list_unpooled_verified_canonical_routes(16)
        .await
    {
        for (vendor_id, route_alias, canonical_id, observed_version, adapter, metadata) in unpooled {
            let protocol_family = match adapter.as_str() {
                "gemini" => "gemini",
                "anthropic" => "anthropic",
                _ => "openai_compatible",
            };
            let modality = if is_standard_text_metadata(&metadata) {
                "standard_text"
            } else {
                "other"
            };
            let sig = format!(
                "{}|{protocol_family}|{modality}",
                observed_version.trim().to_ascii_lowercase()
            );
            if state
                .store
                .promote_verified_vendor_model_route(
                    vendor_id,
                    &route_alias,
                    &canonical_id,
                    &sig,
                    true,
                )
                .await
                .is_ok()
            {
                crate::vendors::publication::invalidate_local_snapshot();
            }
        }
    }
    count
}

fn is_standard_text_metadata(metadata: &Value) -> bool {
    if metadata.get("video_schema").is_some() {
        return false;
    }
    let outputs = metadata
        .get("output_modalities")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_ascii_lowercase)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if outputs.is_empty() {
        return true;
    }
    outputs.iter().any(|m| m == "text")
}

fn choose_collision_free_route_alias(
    snapshot: &niu_storage::ModelCommercialSnapshot,
    vendor_id: Uuid,
    canonical_model_id: &str,
    upstream_model: &str,
) -> String {
    if let Some(ref existing) = snapshot.existing_route_alias {
        return existing.clone();
    }
    if snapshot.canonical_alias_owner.is_none() || snapshot.canonical_alias_owner == Some(vendor_id)
    {
        return canonical_model_id.to_owned();
    }
    let key_tag = &vendor_id.simple().to_string()[..8];
    let raw = format!("{}/{upstream_model}--{key_tag}", snapshot.provider_slug);
    raw.chars().take(200).collect()
}

/// Immediately materialize tariffs for any already-`ready` commercial models covered
/// by a newly saved selling policy (e.g., granting a workspace waiver to an additional
/// workspace) without re-probing or disrupting live routes.
pub(crate) async fn materialize_selling_policy_for_ready_models(
    state: &AppState,
    policy: &niu_storage::CommercialSellingPolicy,
    actor: niu_storage::OperatorAuditActor,
) {
    if policy.status != "active" {
        return;
    }
    let Ok(models) = state
        .store
        .list_ready_commercial_models_for_policy(policy)
        .await
    else {
        return;
    };
    for (
        canonical_model_id,
        offer_currency,
        offer_prompt_rate,
        offer_completion_rate,
        offer_cached_prompt_rate,
        offer_reasoning_completion_rate,
        offer_cache_write_prompt_rate,
    ) in models
    {
        if policy.scope_type == "workspace"
            && let (Some(org_id), Some(proj_id)) = (policy.organization_id, policy.project_id)
        {
            if !policy.allow_overwrite_existing
                && state
                    .store
                    .workspace_has_customer_tariff(org_id, proj_id, &canonical_model_id)
                    .await
                    .unwrap_or(false)
            {
                continue;
            }
            struct ReadyPolicyRates {
                prompt: i64,
                completion: i64,
                cached: Option<i64>,
                reasoning: Option<i64>,
                cache_write: Option<i64>,
            }
            let rates: Option<ReadyPolicyRates> = match policy.rule_kind.as_str() {
                "workspace_waiver" => {
                    if offer_prompt_rate == 0 && offer_completion_rate == 0 {
                        Some(ReadyPolicyRates {
                            prompt: 0,
                            completion: 0,
                            cached: None,
                            reasoning: None,
                            cache_write: None,
                        })
                    } else {
                        None
                    }
                }
                "pass_through_verified_upstream" => Some(ReadyPolicyRates {
                    prompt: offer_prompt_rate,
                    completion: offer_completion_rate,
                    cached: offer_cached_prompt_rate,
                    reasoning: offer_reasoning_completion_rate,
                    cache_write: offer_cache_write_prompt_rate,
                }),
                "fixed_rate" => match (policy.fixed_prompt_rate, policy.fixed_completion_rate) {
                    (Some(fp), Some(fc))
                        if fp >= offer_prompt_rate && fc >= offer_completion_rate =>
                    {
                        Some(ReadyPolicyRates {
                            prompt: fp,
                            completion: fc,
                            cached: None,
                            reasoning: None,
                            cache_write: None,
                        })
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(ReadyPolicyRates {
                prompt: sp,
                completion: sc,
                cached: scache,
                reasoning: sreason,
                cache_write: scwrite,
            }) = rates {
                let cached_s = scache.map(|v| v.to_string());
                let reason_s = sreason.map(|v| v.to_string());
                let cw_s = scwrite.map(|v| v.to_string());
                let ws_scope = niu_storage::TenantScope {
                    organization_id: org_id,
                    project_id: proj_id,
                };
                let _ = state
                    .store
                    .publish_customer_tariff_schedule(
                        ws_scope,
                        &ProviderOfferInput {
                            model_alias: canonical_model_id.clone(),
                            currency: offer_currency,
                            prompt_rate: sp.to_string(),
                            completion_rate: sc.to_string(),
                            expected_revision: None,
                        },
                        niu_storage::CustomerCategoryRates {
                            cached_prompt: cached_s.as_deref().map(Some),
                            reasoning_completion: reason_s.as_deref().map(Some),
                            cache_write_prompt: cw_s.as_deref().map(Some),
                        },
                        None,
                        None,
                        None,
                    )
                    .await;
                let _ = state
                    .store
                    .opt_out_workspace_retail_text_enrollment(
                        ws_scope,
                        &canonical_model_id,
                        "Authorized workspace selling policy",
                        actor,
                    )
                    .await;
            }
        } else if policy.scope_type == "platform_standard" {
            let rates: Option<(i64, i64)> = match policy.rule_kind.as_str() {
                "pass_through_verified_upstream"
                    if offer_prompt_rate > 0 || offer_completion_rate > 0 =>
                {
                    Some((offer_prompt_rate, offer_completion_rate))
                }
                "fixed_rate" => match (policy.fixed_prompt_rate, policy.fixed_completion_rate) {
                    (Some(fp), Some(fc))
                        if (fp > 0 || fc > 0)
                            && fp >= offer_prompt_rate
                            && fc >= offer_completion_rate =>
                    {
                        Some((fp, fc))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some((sp, sc)) = rates {
                let idempotency_key = {
                    use sha2::{Digest, Sha256};
                    let mut hasher = Sha256::new();
                    hasher.update(policy.id.as_bytes());
                    hasher.update(b":");
                    hasher.update(canonical_model_id.as_bytes());
                    hasher.update(b":");
                    hasher.update(offer_currency.as_bytes());
                    let digest = hasher.finalize();
                    let mut bytes = [0u8; 16];
                    bytes.copy_from_slice(&digest[..16]);
                    Uuid::from_bytes(bytes)
                };
                let _ = state
                    .store
                    .publish_retail_standard(
                        niu_storage::RetailStandardPublication {
                            model_alias: canonical_model_id,
                            currency: offer_currency,
                            schedule: niu_storage::RetailSchedule::Text(
                                niu_storage::TextRetailSchedule {
                                    prompt_rate: sp.to_string(),
                                    completion_rate: sc.to_string(),
                                    cached_prompt_rate: None,
                                    reasoning_completion_rate: None,
                                    cache_write_prompt_rate: None,
                                    context_tiers: Vec::new(),
                                    minimum_charge_nanos: "0".to_owned(),
                                    request_fee_nanos: "0".to_owned(),
                                },
                            ),
                            expected_version: "0".to_owned(),
                            idempotency_key,
                            reason: "Authorized platform standard selling policy".to_owned(),
                        },
                        actor,
                    )
                    .await;
            }
        }
    }
    crate::vendors::publication::invalidate_local_snapshot();
}

fn build_route_capabilities(metadata: &Value, adapter: &str) -> Value {
    let mut obj = serde_json::Map::new();
    if metadata.is_object() {
        obj.insert("catalog".to_owned(), metadata.clone());
    }
    match adapter {
        "gemini" => {
            obj.insert("supports_generate_content".to_owned(), Value::Bool(true));
            obj.insert(
                "supports_generate_content_streaming".to_owned(),
                Value::Bool(true),
            );
        }
        "anthropic" => {
            obj.insert("supports_messages".to_owned(), Value::Bool(true));
            obj.insert("supports_messages_streaming".to_owned(), Value::Bool(true));
        }
        _ => {}
    }
    Value::Object(obj)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedContextTier {
    minimum_input_tokens: String,
    prompt: i64,
    completion: i64,
    cached: Option<i64>,
    cache_write: Option<i64>,
    reasoning: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedQuoteRates {
    prompt: i64,
    completion: i64,
    cached: Option<i64>,
    cache_write: Option<i64>,
    reasoning: Option<i64>,
    context_tiers: Vec<ParsedContextTier>,
    effective_until_inclusive: Option<String>,
}

impl ParsedQuoteRates {
    fn scale_bps(&self, bps: i64) -> Self {
        let scale = |rate: i64| -> i64 {
            ((i128::from(rate) * i128::from(bps) + 9_999) / 10_000) as i64
        };
        Self {
            prompt: scale(self.prompt),
            completion: scale(self.completion),
            cached: self.cached.map(scale),
            cache_write: self.cache_write.map(scale),
            reasoning: self.reasoning.map(scale),
            context_tiers: self
                .context_tiers
                .iter()
                .map(|tier| ParsedContextTier {
                    minimum_input_tokens: tier.minimum_input_tokens.clone(),
                    prompt: scale(tier.prompt),
                    completion: scale(tier.completion),
                    cached: tier.cached.map(scale),
                    cache_write: tier.cache_write.map(scale),
                    reasoning: tier.reasoning.map(scale),
                })
                .collect(),
            effective_until_inclusive: self.effective_until_inclusive.clone(),
        }
    }

    fn to_storage_context_tiers(&self) -> Vec<niu_storage::ContextPriceTier> {
        self.context_tiers
            .iter()
            .map(|tier| niu_storage::ContextPriceTier {
                minimum_input_tokens: tier.minimum_input_tokens.clone(),
                prompt_rate: tier.prompt.to_string(),
                completion_rate: tier.completion.to_string(),
                cached_prompt_rate: tier.cached.map(|v| v.to_string()),
                cache_write_prompt_rate: tier.cache_write.map(|v| v.to_string()),
                reasoning_completion_rate: tier.reasoning.map(|v| v.to_string()),
            })
            .collect()
    }
}

const OFFICIAL_EVIDENCE_MAX_AGE_MS: u64 = 24 * 60 * 60 * 1000;

fn current_utc_iso_date_from_ms(now_ms: u64) -> String {
    let days = (now_ms / 86_400_000) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    format!("{year:04}-{m:02}-{d:02}")
}

/// Howard Hinnant's exact days-from-civil algorithm (days since 1970-01-01 UTC).
fn days_from_civil(year: i32, month: u8, day: u8) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1970..=2200).contains(&year) {
        return None;
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + (doe as i64) - 719_468)
}

/// Compute seconds until `00:00:00Z` on the UTC calendar day immediately AFTER
/// `effective_until_inclusive` (`YYYY-MM-DD`) so expiring official price windows
/// automatically recheck right at the rollover boundary.
fn seconds_until_utc_day_after(iso_date: &str, now_ms: u64) -> Option<i64> {
    let mut parts = iso_date.trim().split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let until_days = days_from_civil(year, month, day)?;
    let rollover_epoch_secs = until_days.checked_add(1)?.checked_mul(86_400)?;
    let now_secs = (now_ms / 1_000) as i64;
    let delta = rollover_epoch_secs.saturating_sub(now_secs);
    // Bound minimum to 60s so immediate post-expiry retries never tight-loop.
    Some(delta.max(60))
}

/// Resolve the authoritative official publisher adapter for a model/connection so
/// `discount_off_official` / `official_list` contracts ONLY reference verified
/// first-party official publisher list prices — NEVER channel/reseller net prices.
fn official_publisher_adapter_for(
    integration_adapter: &str,
    canonical_model_id: &str,
    upstream_model: &str,
    api_base: &str,
) -> Option<&'static str> {
    let canonical_lower = canonical_model_id.trim().to_ascii_lowercase();
    let upstream_lower = upstream_model
        .trim()
        .strip_prefix("models/")
        .unwrap_or(upstream_model.trim())
        .to_ascii_lowercase();
    if integration_adapter == "google"
        || canonical_lower.starts_with("google/")
        || upstream_lower.starts_with("gemini-")
    {
        return Some("google");
    }
    if integration_adapter == "typesafe"
        || canonical_lower.starts_with("typesafe/")
        || crate::typesafe::matches(api_base)
    {
        return Some("typesafe");
    }
    if integration_adapter == "deepseek"
        || canonical_lower.starts_with("deepseek/")
        || upstream_lower.starts_with("deepseek-")
    {
        return Some("deepseek");
    }
    None
}

/// Strict provenance, currency/schema version, freshness, and net-rate guard (.45 / .50):
/// ONLY evidence carrying `basis == "official_list"`, exact authoritative publisher `source`,
/// `normalization_version >= 2`, non-empty `source_digest`, and fresh `observed_at_ms` (<= 24h)
/// is eligible as an official list reference for `discount_off_official` / `official_list`!
/// Reseller/aggregator `basis == "advertised"`, net rates, or stale snapshots are REJECTED.
fn verify_official_list_evidence(
    evidence: &Value,
    expected_publisher_source: &str,
    now_ms: u64,
) -> bool {
    let norm_ver = evidence
        .get("normalization_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if norm_ver < 2 {
        return false;
    }
    let status = evidence.get("status").and_then(Value::as_str).unwrap_or("");
    if status != "available" && status != "partial" {
        return false;
    }
    let basis = evidence.get("basis").and_then(Value::as_str).unwrap_or("");
    if basis != "official_list" {
        return false;
    }
    let source = evidence.get("source").and_then(Value::as_str).unwrap_or("");
    if source != expected_publisher_source {
        return false;
    }
    let digest_ok = evidence
        .get("source_digest")
        .and_then(Value::as_str)
        .is_some_and(|d| !d.trim().is_empty());
    if !digest_ok {
        return false;
    }
    let Some(observed_at_ms) = evidence.get("observed_at_ms").and_then(Value::as_u64) else {
        return false;
    };
    if now_ms.saturating_sub(observed_at_ms) > OFFICIAL_EVIDENCE_MAX_AGE_MS {
        return false;
    }
    true
}

fn strip_model_prefixes_lower(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let no_models = trimmed.strip_prefix("models/").unwrap_or(&trimmed);
    for prefix in ["google/", "typesafe/", "deepseek/", "openai/", "anthropic/"] {
        if let Some(rest) = no_models.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    no_models.to_owned()
}

fn evidence_entry_matches_model(
    entry: &Value,
    upstream_model: &str,
    canonical_model_id: &str,
    allow_documented_family_match: bool,
) -> bool {
    let Some(entry_model) = entry.get("model").and_then(Value::as_str) else {
        return false;
    };
    let entry_norm = strip_model_prefixes_lower(entry_model);
    let up_norm = strip_model_prefixes_lower(upstream_model);
    let can_norm = strip_model_prefixes_lower(canonical_model_id);
    if entry_model.eq_ignore_ascii_case(upstream_model)
        || entry_model.eq_ignore_ascii_case(canonical_model_id)
        || entry_norm == up_norm
        || entry_norm == can_norm
    {
        return true;
    }
    if allow_documented_family_match
        && let Some(families) = entry
            .get("source_rules")
            .and_then(|r| r.get("applies_to_families"))
            .and_then(Value::as_array)
    {
        let fam_strs: Vec<&str> = families.iter().filter_map(Value::as_str).collect();
        if !fam_strs.is_empty()
            && (crate::providers::adapters::model_name_matches_families(&up_norm, &fam_strs)
                || crate::providers::adapters::model_name_matches_families(&can_norm, &fam_strs))
        {
            return true;
        }
    }
    false
}

/// Unified parser for BOTH live adapter quotes (serialized to `Value`) and persisted
/// `provider_price_evidence` JSON (.10 / .42 / .45 / .50):
/// - Accepts canonical adapter unit `"token"` as well as `"tokens"`.
/// - Accepts all canonical adapter meters (`input_tokens`, `output_tokens`, `cached_input_tokens`,
///   `cache_write_tokens`, `reasoning_tokens`) and legacy aliases.
/// - Preserves explicit zero rates (e.g. TypeSafe Jev's `Output tokens are free`).
/// - Rejects conditional rates (`condition != null`), audio-only models, unqualified tiered models,
///   or expired `effective_until_inclusive` date windows (fail closed!).
/// - Extracts structured `context_tiers` verbatim — NEVER flattens tiered models to a flat rate!
fn parse_quote_evidence_rates_nanos(
    evidence: &Value,
    upstream_model: &str,
    canonical_model_id: &str,
    target_currency: &str,
    now_ms: u64,
) -> Option<ParsedQuoteRates> {
    let basis = evidence.get("basis").and_then(Value::as_str).unwrap_or("");
    let allow_family_match = basis == "official_list";
    let prices = evidence.get("prices")?.as_array()?;
    let entry = prices.iter().find(|p| {
        evidence_entry_matches_model(p, upstream_model, canonical_model_id, allow_family_match)
    })?;

    // Reject models whose unsupported_dimensions explicitly flag unqualified tiers or audio-only!
    if let Some(unsupported) = entry.get("unsupported_dimensions").and_then(Value::as_array) {
        let has_blocking = unsupported.iter().filter_map(Value::as_str).any(|u| {
            matches!(
                u,
                "tiered_input_range_requires_qualification"
                    | "audio_only_modality"
                    | "missing_pricing_rules"
                    | "no_public_pricing_rule"
            )
        });
        if has_blocking {
            return None;
        }
    }

    // Verify date validity window (`effective_until_inclusive`) against current UTC date!
    let effective_until_inclusive = entry
        .get("source_rules")
        .and_then(|r| r.get("effective_until_inclusive"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(ref until_iso) = effective_until_inclusive {
        let today_iso = current_utc_iso_date_from_ms(now_ms);
        if today_iso.as_str() > until_iso.as_str() {
            // Stale/expired pricing window — refuse to reuse; caller must re-fetch fresh official doc!
            return None;
        }
    }

    let rates = entry.get("rates")?.as_array()?;
    let mut prompt: Option<i64> = None;
    let mut completion: Option<i64> = None;
    let mut cached: Option<i64> = None;
    let mut cache_write: Option<i64> = None;
    let mut reasoning: Option<i64> = None;
    for rate in rates {
        if rate.get("condition").is_some_and(|c| !c.is_null()) {
            continue;
        }
        let currency = rate.get("currency").and_then(Value::as_str).unwrap_or("");
        let unit = rate.get("unit").and_then(Value::as_str).unwrap_or("");
        let per_units = rate.get("per_units").and_then(Value::as_u64).unwrap_or(0);
        if !currency.eq_ignore_ascii_case(target_currency)
            || !matches!(unit, "token" | "tokens")
            || per_units == 0
        {
            continue;
        }
        let Some(amount) = rate.get("amount").and_then(Value::as_str) else {
            continue;
        };
        let Some(base_nanos) =
            crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(amount)
        else {
            continue;
        };
        let scaled = if per_units == 1_000_000 {
            base_nanos
        } else {
            let num = i128::from(base_nanos).checked_mul(1_000_000)?;
            let denom = i128::from(per_units);
            i64::try_from((num + denom - 1) / denom).ok()?
        };
        match rate.get("meter").and_then(Value::as_str).unwrap_or("") {
            "input_tokens" | "input" | "prompt" | "uncached_input" => prompt = Some(scaled),
            "output_tokens" | "output" | "completion" => completion = Some(scaled),
            "cached_input_tokens" | "cached_input" | "cache_read" => cached = Some(scaled),
            "cache_write_tokens" | "cache_write" => cache_write = Some(scaled),
            "reasoning_tokens" | "reasoning_output" => reasoning = Some(scaled),
            _ => {}
        }
    }

    // Parse structured `context_tiers` fail-closed (NEVER flatten a tiered schedule into a flat rate!).
    let mut context_tiers = Vec::new();
    if let Some(raw_tiers) = entry
        .get("source_rules")
        .and_then(|r| r.get("context_tiers"))
        .and_then(Value::as_array)
    {
        if !target_currency.eq_ignore_ascii_case("USD") && !raw_tiers.is_empty() {
            return None;
        }
        for tier in raw_tiers {
            let min_tokens = tier
                .get("minimum_input_tokens")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))?;
            let p_str = tier.get("prompt_per_1m_usd").and_then(Value::as_str)?;
            let c_str = tier.get("completion_per_1m_usd").and_then(Value::as_str)?;
            let tp = crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(p_str)?;
            let tc = crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(c_str)?;
            let tcached = match tier.get("cached_prompt_per_1m_usd").and_then(Value::as_str) {
                Some(s) => Some(
                    crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(s)?,
                ),
                None => None,
            };
            let tcw = match tier
                .get("cache_write_prompt_per_1m_usd")
                .and_then(Value::as_str)
            {
                Some(s) => Some(
                    crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(s)?,
                ),
                None => None,
            };
            let treas = match tier
                .get("reasoning_completion_per_1m_usd")
                .and_then(Value::as_str)
            {
                Some(s) => Some(
                    crate::providers::procurement_terms::parse_decimal_to_nanos_per_million(s)?,
                ),
                None => None,
            };
            context_tiers.push(ParsedContextTier {
                minimum_input_tokens: min_tokens.to_owned(),
                prompt: tp,
                completion: tc,
                cached: tcached,
                cache_write: tcw,
                reasoning: treas,
            });
        }
    }

    Some(ParsedQuoteRates {
        prompt: prompt?,
        completion: completion?,
        cached,
        cache_write,
        reasoning,
        context_tiers,
        effective_until_inclusive,
    })
}

fn adapter_supports_official_pricing_fetch(adapter_id: &str) -> bool {
    crate::providers::adapters::find(adapter_id).is_some_and(|a| {
        matches!(
            a.descriptor().price_support,
            crate::providers::adapters::PriceSupport::ModelCatalog
                | crate::providers::adapters::PriceSupport::OfficialMarkdown
                | crate::providers::adapters::PriceSupport::OfficialPageJson
        )
    })
}

#[allow(clippy::too_many_arguments)]
async fn materialize_route_for_model(
    state: &AppState,
    vendor_id: Uuid,
    adapter: &str,
    route_alias: &str,
    canonical_model_id: &str,
    upstream_model: &str,
    public_catalog: bool,
    metadata: &Value,
    existing_revision: Option<i64>,
) -> Result<(), niu_storage::StoreError> {
    let caps = build_route_capabilities(metadata, adapter);
    state
        .store
        .upsert_vendor_model(
            vendor_id,
            VendorModelInput {
                alias: route_alias.to_owned(),
                upstream_model: upstream_model.to_owned(),
                public_catalog,
                enabled: true,
                capabilities: caps,
                pricing: None,
                expected_revision: existing_revision,
            },
        )
        .await?;
    let _ = state
        .store
        .set_vendor_model_verified_identity(vendor_id, route_alias, canonical_model_id, None)
        .await;
    crate::vendors::publication::invalidate_local_snapshot();
    Ok(())
}

enum SellingAuthStatus {
    Authorized,
    Missing,
    BelowCost,
}

/// R1 (.66 / .59): Resolve existing customer selling authorization or materialize
/// pre-authorized selling policies (`commercial_selling_policies`) in strict priority
/// order WITHOUT overwriting existing prices, WITHOUT inferring free usage from
/// `unlimited_credit`/local/personal/missing, and WITHOUT creating globally free prices.
#[allow(clippy::too_many_arguments)]
async fn ensure_selling_authorization_for_model(
    state: &AppState,
    item: &ModelReadinessWorkItem,
    snapshot: &niu_storage::ModelCommercialSnapshot,
    account_scope_key: &str,
    is_standard_text: bool,
    offer_currency: &str,
    offer_prompt_rate: i64,
    offer_completion_rate: i64,
    offer_cached_prompt_rate: Option<i64>,
    offer_reasoning_completion_rate: Option<i64>,
    offer_cache_write_prompt_rate: Option<i64>,
    offer_context_tiers: &[niu_storage::ContextPriceTier],
    actor: OperatorAuditActor,
) -> SellingAuthStatus {
    // Priority 1: Existing published platform standard retail price on canonical model ID.
    let existing_std_matches = snapshot.retail_currency.as_deref() == Some(offer_currency)
        && snapshot.retail_prompt_rate.is_some()
        && snapshot.retail_completion_rate.is_some();
    let existing_std_below_cost = existing_std_matches
        && (snapshot.retail_prompt_rate.is_some_and(|r| r < offer_prompt_rate)
            || snapshot
                .retail_completion_rate
                .is_some_and(|r| r < offer_completion_rate));

    // Priority 2: Apply any matching active pre-authorized commercial selling policies
    // (workspace waivers for verified 0/0 models, workspace pass-through, or platform standard policies)
    // WITHOUT ever overwriting an existing workspace tariff or published standard price!
    if let Ok(policies) = state
        .store
        .resolve_matching_selling_policies(
            item.provider_id,
            account_scope_key,
            &item.canonical_model_id,
            &item.upstream_model,
            is_standard_text,
            offer_currency,
        )
        .await
    {
        for policy in policies {
            if policy.scope_type == "workspace" {
                let (Some(org_id), Some(proj_id)) = (policy.organization_id, policy.project_id)
                else {
                    continue;
                };
                if !policy.allow_overwrite_existing
                    && state
                        .store
                        .workspace_has_customer_tariff(org_id, proj_id, &item.canonical_model_id)
                        .await
                        .unwrap_or(false)
                {
                    continue;
                }
                struct MaterializedWorkspaceRates {
                    prompt: i64,
                    completion: i64,
                    cached: Option<i64>,
                    reasoning: Option<i64>,
                    cache_write: Option<i64>,
                }
                let rates: Option<MaterializedWorkspaceRates> = match policy.rule_kind.as_str() {
                    "workspace_waiver" => {
                        // Strictly allowed ONLY when upstream procurement is contractually verified 0/0!
                        if offer_prompt_rate == 0 && offer_completion_rate == 0 {
                            Some(MaterializedWorkspaceRates {
                                prompt: 0,
                                completion: 0,
                                cached: None,
                                reasoning: None,
                                cache_write: None,
                            })
                        } else {
                            None
                        }
                    }
                    "pass_through_verified_upstream" => Some(MaterializedWorkspaceRates {
                        prompt: offer_prompt_rate,
                        completion: offer_completion_rate,
                        cached: offer_cached_prompt_rate,
                        reasoning: offer_reasoning_completion_rate,
                        cache_write: offer_cache_write_prompt_rate,
                    }),
                    "fixed_rate" => match (policy.fixed_prompt_rate, policy.fixed_completion_rate) {
                        (Some(fp), Some(fc))
                            if fp >= offer_prompt_rate && fc >= offer_completion_rate =>
                        {
                            Some(MaterializedWorkspaceRates {
                                prompt: fp,
                                completion: fc,
                                cached: None,
                                reasoning: None,
                                cache_write: None,
                            })
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(MaterializedWorkspaceRates {
                    prompt: sp,
                    completion: sc,
                    cached: scache,
                    reasoning: sreason,
                    cache_write: scwrite,
                }) = rates
                {
                    let cached_s = scache.map(|v| v.to_string());
                    let reason_s = sreason.map(|v| v.to_string());
                    let cw_s = scwrite.map(|v| v.to_string());
                    let ws_scope = niu_storage::TenantScope {
                        organization_id: org_id,
                        project_id: proj_id,
                    };
                    let _ = state
                        .store
                        .publish_customer_tariff_schedule(
                            ws_scope,
                            &ProviderOfferInput {
                                model_alias: item.canonical_model_id.clone(),
                                currency: offer_currency.to_owned(),
                                prompt_rate: sp.to_string(),
                                completion_rate: sc.to_string(),
                                expected_revision: None,
                            },
                            niu_storage::CustomerCategoryRates {
                                cached_prompt: cached_s.as_deref().map(Some),
                                reasoning_completion: reason_s.as_deref().map(Some),
                                cache_write_prompt: cw_s.as_deref().map(Some),
                            },
                            None,
                            None,
                            if !offer_context_tiers.is_empty()
                                && policy.rule_kind == "pass_through_verified_upstream"
                            {
                                Some(offer_context_tiers)
                            } else {
                                None
                            },
                        )
                        .await;
                    let _ = state
                        .store
                        .opt_out_workspace_retail_text_enrollment(
                            ws_scope,
                            &item.canonical_model_id,
                            "Authorized workspace selling policy",
                            actor,
                        )
                        .await;
                }
            } else if policy.scope_type == "platform_standard" {
                if existing_std_matches && !policy.allow_overwrite_existing {
                    continue;
                }
                let rates: Option<(i64, i64)> = match policy.rule_kind.as_str() {
                    "pass_through_verified_upstream"
                        if offer_prompt_rate > 0 || offer_completion_rate > 0 =>
                    {
                        Some((offer_prompt_rate, offer_completion_rate))
                    }
                    "fixed_rate" => match (policy.fixed_prompt_rate, policy.fixed_completion_rate) {
                        (Some(fp), Some(fc))
                            if (fp > 0 || fc > 0)
                                && fp >= offer_prompt_rate
                                && fc >= offer_completion_rate =>
                        {
                            Some((fp, fc))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((sp, sc)) = rates {
                    // Never flatten a context-tiered schedule under a fixed-rate selling policy
                    if policy.rule_kind == "fixed_rate" && !offer_context_tiers.is_empty() {
                        continue;
                    }
                    let pass_through = policy.rule_kind == "pass_through_verified_upstream";
                    let _ = state
                        .store
                        .publish_retail_standard(
                            niu_storage::RetailStandardPublication {
                                model_alias: item.canonical_model_id.clone(),
                                currency: offer_currency.to_owned(),
                                schedule: niu_storage::RetailSchedule::Text(
                                    niu_storage::TextRetailSchedule {
                                        prompt_rate: sp.to_string(),
                                        completion_rate: sc.to_string(),
                                        cached_prompt_rate: if pass_through {
                                            offer_cached_prompt_rate.map(|v| v.to_string())
                                        } else {
                                            None
                                        },
                                        reasoning_completion_rate: if pass_through {
                                            offer_reasoning_completion_rate.map(|v| v.to_string())
                                        } else {
                                            None
                                        },
                                        cache_write_prompt_rate: if pass_through {
                                            offer_cache_write_prompt_rate.map(|v| v.to_string())
                                        } else {
                                            None
                                        },
                                        context_tiers: if pass_through {
                                            offer_context_tiers.to_vec()
                                        } else {
                                            Vec::new()
                                        },
                                        minimum_charge_nanos: "0".to_owned(),
                                        request_fee_nanos: "0".to_owned(),
                                    },
                                ),
                                expected_version: "0".to_owned(),
                                idempotency_key: {
                                    use sha2::{Digest, Sha256};
                                    let mut hasher = Sha256::new();
                                    hasher.update(policy.id.as_bytes());
                                    hasher.update(b":");
                                    hasher.update(item.canonical_model_id.as_bytes());
                                    hasher.update(b":");
                                    hasher.update(offer_currency.as_bytes());
                                    let digest = hasher.finalize();
                                    let mut bytes = [0u8; 16];
                                    bytes.copy_from_slice(&digest[..16]);
                                    Uuid::from_bytes(bytes)
                                },
                                reason: format!("Authorized selling policy v{}", policy.version),
                            },
                            actor,
                        )
                        .await;
                }
            }
        }
    }

    // Re-check whether a sustainable platform standard price OR workspace-scoped tariff now exists.
    if let Ok(Some((std_cur, std_p, std_c))) = state
        .store
        .platform_retail_text_pricing(&item.canonical_model_id)
        .await
        && std_cur == offer_currency
        && std_p >= offer_prompt_rate
        && std_c >= offer_completion_rate
    {
        return SellingAuthStatus::Authorized;
    }

    if state
        .store
        .has_sustainable_workspace_tariff(
            &item.canonical_model_id,
            offer_currency,
            offer_prompt_rate,
            offer_completion_rate,
        )
        .await
        .unwrap_or(false)
    {
        return SellingAuthStatus::Authorized;
    }

    if existing_std_below_cost {
        SellingAuthStatus::BelowCost
    } else {
        SellingAuthStatus::Missing
    }
}

async fn reconcile_single_model_readiness(
    state: &AppState,
    item: ModelReadinessWorkItem,
    actor: OperatorAuditActor,
) {
    let Ok(Some(vendor)) = state.store.vendor(item.vendor_id).await else {
        return;
    };
    let Ok(Some(ciphertext)) = state.store.vendor_credential_ciphertext(item.vendor_id).await
    else {
        return;
    };
    if !vendor.enabled || ciphertext.is_empty() {
        return;
    }
    let current_rev = state
        .store
        .vendor_credential_effective_revision(item.vendor_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(0);
    if current_rev != item.credential_version {
        return;
    }
    let Ok(Some(snapshot)) = state
        .store
        .model_commercial_readiness_snapshot(
            item.provider_id,
            item.vendor_id,
            &item.upstream_model,
            &item.canonical_model_id,
        )
        .await
    else {
        return;
    };

    let route_alias = choose_collision_free_route_alias(
        &snapshot,
        item.vendor_id,
        &item.canonical_model_id,
        &item.upstream_model,
    );
    let is_owner_funded =
        item.is_personal || state.operating_mode == crate::state::OperatingMode::Internal;
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "USD".to_owned());

    // Step 1: Resolve pricing & materialize durable route + active offer (unless already Verifying with route+offer+selling auth).
    let (acct_scope, _) = vendor_account_scope_key(item.vendor_id, item.credential_version, None);
    let is_std_text = is_standard_text_metadata(&item.catalog_metadata);
    let keep_existing_public = snapshot.existing_route_alias.is_some()
        && matches!(item.stage, ModelReadinessStage::Ready);
    let is_scheduled_pricing_refresh =
        matches!(item.stage, ModelReadinessStage::Ready) && item.pricing_next_check_due;

    let ready_for_live_probe = if is_owner_funded {
        if materialize_route_for_model(
            state,
            item.vendor_id,
            &vendor.adapter,
            &route_alias,
            &item.canonical_model_id,
            &item.upstream_model,
            false,
            &item.catalog_metadata,
            snapshot.existing_route_revision,
        )
        .await
        .is_ok()
        {
            let _ = state
                .store
                .record_model_pricing_outcome(
                    item.vendor_id,
                    item.provider_id,
                    item.credential_version,
                    item.lease_generation,
                    &item.upstream_model,
                    Some(&route_alias),
                    ModelReadinessStage::Verifying,
                    "owner_funded",
                    Some("owner_funded"),
                    None,
                    true,
                    None,
                    None,
                    Some(0),
                    true,
                )
                .await;
            true
        } else {
            false
        }
    } else if !is_scheduled_pricing_refresh
        && snapshot.has_active_offer
        && let (Some(off_cur), Some(off_p), Some(off_c)) = (
            snapshot.active_offer_currency.as_deref(),
            snapshot.active_offer_prompt_rate,
            snapshot.active_offer_completion_rate,
        )
    {
        match ensure_selling_authorization_for_model(
            state,
            &item,
            &snapshot,
            &acct_scope,
            is_std_text,
            off_cur,
            off_p,
            off_c,
            None,
            None,
            None,
            &[],
            actor,
        )
        .await
        {
            SellingAuthStatus::Authorized => {
                let _ = state
                    .store
                    .record_model_pricing_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(&route_alias),
                        ModelReadinessStage::Verifying,
                        "existing_offer",
                        Some("existing_offer"),
                        None,
                        true,
                        None,
                        None,
                        Some(0),
                        true,
                    )
                    .await;
                true
            }
            auth_fail => {
                let err_code = if matches!(auth_fail, SellingAuthStatus::BelowCost) {
                    "retail_below_cost"
                } else {
                    "missing_retail_price"
                };
                let _ = state
                    .store
                    .record_model_pricing_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(&route_alias),
                        ModelReadinessStage::PricingRequired,
                        "existing_offer",
                        Some("existing_offer"),
                        None,
                        true,
                        Some(err_code),
                        None,
                        None,
                        false,
                    )
                    .await;
                false
            }
        }
    } else {
        // Commercial mode without an active offer yet:
        // 1) Check server-scoped account procurement terms first (never leaking across accounts/revisions).
        let active_term = state
            .store
            .resolve_effective_procurement_term(
                item.provider_id,
                &acct_scope,
                &item.canonical_model_id,
                &item.upstream_model,
                is_std_text,
            )
            .await
            .ok()
            .flatten();

        if let Some(term) = active_term {
            if matches!(
                term.basis_kind.as_str(),
                "fixed_net_rate" | "internal_operating"
            ) && let (Some(p_rate), Some(c_rate)) =
                (term.fixed_prompt_rate, term.fixed_completion_rate)
            {
                let route_res = materialize_route_for_model(
                    state,
                    item.vendor_id,
                    &vendor.adapter,
                    &route_alias,
                    &item.canonical_model_id,
                    &item.upstream_model,
                    keep_existing_public,
                    &item.catalog_metadata,
                    snapshot.existing_route_revision,
                )
                .await;
                if let Err(err) = route_res {
                    tracing::warn!(
                        vendor_id = %item.vendor_id,
                        route_alias = %route_alias,
                        error = ?err,
                        "reconcile_single_model_readiness failed to materialize route for account terms; scheduling retry"
                    );
                    let _ = state
                        .store
                        .record_model_pricing_outcome(
                            item.vendor_id,
                            item.provider_id,
                            item.credential_version,
                            item.lease_generation,
                            &item.upstream_model,
                            Some(&route_alias),
                            ModelReadinessStage::CheckingPricing,
                            "checking",
                            Some("account_terms"),
                            Some(term.version),
                            true,
                            Some("route_materialization_retry"),
                            Some(30),
                            Some(30),
                            false,
                        )
                        .await;
                    false
                } else {
                    let cached_str = term.fixed_cached_prompt_rate.map(|v| v.to_string());
                    let cw_str = term.fixed_cache_write_prompt_rate.map(|v| v.to_string());
                    let reas_str = term.fixed_reasoning_completion_rate.map(|v| v.to_string());
                    let updating_existing_offer = snapshot.existing_offer_revision.is_some();
                    let offer_res = state
                        .store
                        .publish_and_activate_provider_offer_schedule(
                            item.provider_id,
                            &ProviderOfferInput {
                                model_alias: route_alias.clone(),
                                currency: term.currency.clone(),
                                prompt_rate: p_rate.to_string(),
                                completion_rate: c_rate.to_string(),
                                expected_revision: snapshot.existing_offer_revision,
                            },
                            ProviderOfferSchedule {
                                cached_prompt_rate: if updating_existing_offer {
                                    Some(cached_str.as_deref())
                                } else {
                                    cached_str.as_deref().map(Some)
                                },
                                reasoning_completion_rate: if updating_existing_offer {
                                    Some(reas_str.as_deref())
                                } else {
                                    reas_str.as_deref().map(Some)
                                },
                                cache_write_prompt_rate: if updating_existing_offer {
                                    Some(cw_str.as_deref())
                                } else {
                                    cw_str.as_deref().map(Some)
                                },
                                context_tiers: if updating_existing_offer {
                                    Some(&[])
                                } else {
                                    None
                                },
                            },
                            actor,
                        )
                        .await;
                    match offer_res {
                        Ok(_) => {
                            crate::vendors::publication::invalidate_local_snapshot();
                            match ensure_selling_authorization_for_model(
                                state,
                                &item,
                                &snapshot,
                                &acct_scope,
                                is_std_text,
                                &term.currency,
                                p_rate,
                                c_rate,
                                term.fixed_cached_prompt_rate,
                                term.fixed_reasoning_completion_rate,
                                term.fixed_cache_write_prompt_rate,
                                &[],
                                actor,
                            )
                            .await
                            {
                                SellingAuthStatus::Authorized => {
                                    let (next_stage, next_work, keep_lease, run_probe) =
                                        if is_scheduled_pricing_refresh && keep_existing_public {
                                            (ModelReadinessStage::Ready, None, false, false)
                                        } else {
                                            (ModelReadinessStage::Verifying, Some(0), true, true)
                                        };
                                    let _ = state
                                        .store
                                        .record_model_pricing_outcome(
                                            item.vendor_id,
                                            item.provider_id,
                                            item.credential_version,
                                            item.lease_generation,
                                            &item.upstream_model,
                                            Some(&route_alias),
                                            next_stage,
                                            "contract_applied",
                                            Some("account_terms"),
                                            Some(term.version),
                                            true,
                                            None,
                                            None,
                                            next_work,
                                            keep_lease,
                                        )
                                        .await;
                                    run_probe
                                }
                                auth_fail => {
                                    let err_code =
                                        if matches!(auth_fail, SellingAuthStatus::BelowCost) {
                                            "retail_below_cost"
                                        } else {
                                            "missing_retail_price"
                                        };
                                    let _ = state
                                        .store
                                        .record_model_pricing_outcome(
                                            item.vendor_id,
                                            item.provider_id,
                                            item.credential_version,
                                            item.lease_generation,
                                            &item.upstream_model,
                                            Some(&route_alias),
                                            ModelReadinessStage::PricingRequired,
                                            "contract_applied",
                                            Some("account_terms"),
                                            Some(term.version),
                                            true,
                                            Some(err_code),
                                            None,
                                            None,
                                            false,
                                        )
                                        .await;
                                    false
                                }
                            }
                        }
                        Err(err) => {
                            tracing::warn!(
                                vendor_id = %item.vendor_id,
                                route_alias = %route_alias,
                                existing_offer_revision = ?snapshot.existing_offer_revision,
                                error = ?err,
                                "reconcile_single_model_readiness failed to publish/activate offer from account terms; scheduling retry"
                            );
                            let _ = state
                                .store
                                .record_model_pricing_outcome(
                                    item.vendor_id,
                                    item.provider_id,
                                    item.credential_version,
                                    item.lease_generation,
                                    &item.upstream_model,
                                    Some(&route_alias),
                                    ModelReadinessStage::CheckingPricing,
                                    "checking",
                                    Some("account_terms"),
                                    Some(term.version),
                                    true,
                                    Some("offer_activation_retry"),
                                    Some(30),
                                    Some(30),
                                    false,
                                )
                                .await;
                            false
                        }
                    }
                }
            } else if matches!(
                term.basis_kind.as_str(),
                "discount_off_official" | "official_list"
            ) {
                // BV1 (.163) + .45 / .50: A stored discount/official-list agreement MUST ONLY
                // discount verified, current first-party `basis == "official_list"` publisher
                // pricing (never reseller/channel `advertised` net quotes, stale snapshots, or
                // unverified provider evidence). Unifies live fetch + persisted evidence through
                // ONE verified parser, preserving context tiers and date validity windows.
                let bps = if term.basis_kind == "official_list" {
                    10_000i64
                } else {
                    i64::from(term.discount_bps.unwrap_or(10_000).clamp(1, 10_000))
                };

                let integration = state
                    .store
                    .vendor_integration(item.vendor_id)
                    .await
                    .ok()
                    .flatten();
                let adapter_id = integration
                    .as_ref()
                    .map(|i| i.effective_type.as_str())
                    .unwrap_or("custom");
                let publisher_adapter_id = official_publisher_adapter_for(
                    adapter_id,
                    &item.canonical_model_id,
                    &item.upstream_model,
                    &vendor.api_base,
                );
                let expected_publisher_source = publisher_adapter_id
                    .and_then(crate::providers::adapters::find)
                    .map(|a| a.descriptor().price_source);
                let now_ms = crate::providers::adapters::now_ms().unwrap_or(0);

                let mut resolved_quote: Option<ParsedQuoteRates> = None;
                if let (Some(pub_id), Some(pub_source)) =
                    (publisher_adapter_id, expected_publisher_source)
                {
                    if adapter_supports_official_pricing_fetch(pub_id)
                        && let Ok(quote) = crate::providers::adapters::pricing(state, pub_id).await
                        && let Ok(val) = serde_json::to_value(&quote)
                    {
                        if let Some(ref integ) = integration
                            && integ.effective_type == pub_id
                        {
                            let _ = state
                                .store
                                .save_provider_price_evidence(
                                    item.provider_id,
                                    &integ.effective_type,
                                    integ.revision,
                                    val.clone(),
                                )
                                .await;
                        }
                        if verify_official_list_evidence(&val, pub_source, now_ms) {
                            resolved_quote = parse_quote_evidence_rates_nanos(
                                &val,
                                &item.upstream_model,
                                &item.canonical_model_id,
                                &term.currency,
                                now_ms,
                            );
                        }
                    }
                    // Fall back ONLY to persisted evidence proven to be current official_list from
                    // the authoritative publisher URL (never reseller net rates or stale docs!).
                    if resolved_quote.is_none()
                        && let Ok(Some((_, evidence_val))) = state
                            .store
                            .latest_provider_price_evidence(item.provider_id)
                            .await
                        && verify_official_list_evidence(&evidence_val, pub_source, now_ms)
                    {
                        resolved_quote = parse_quote_evidence_rates_nanos(
                            &evidence_val,
                            &item.upstream_model,
                            &item.canonical_model_id,
                            &term.currency,
                            now_ms,
                        );
                    }
                }

                if let Some(base_rates) = resolved_quote {
                    let expiry_recheck_secs = base_rates
                        .effective_until_inclusive
                        .as_deref()
                        .and_then(|d| seconds_until_utc_day_after(d, now_ms));
                    let scaled = base_rates.scale_bps(bps);
                    let p_rate = scaled.prompt;
                    let c_rate = scaled.completion;
                    let cached_rate = scaled.cached;
                    let cw_rate = scaled.cache_write;
                    let reas_rate = scaled.reasoning;
                    let offer_tiers = scaled.to_storage_context_tiers();
                    tracing::info!(
                        vendor_id = %item.vendor_id,
                        provider_id = %item.provider_id,
                        canonical_model_id = %item.canonical_model_id,
                        upstream_model = %item.upstream_model,
                        term_version = term.version,
                        discount_bps = bps,
                        prompt_rate = p_rate,
                        completion_rate = c_rate,
                        context_tier_count = offer_tiers.len(),
                        effective_until_inclusive = ?base_rates.effective_until_inclusive,
                        next_pricing_recheck_secs = ?expiry_recheck_secs,
                        scheduled_refresh = is_scheduled_pricing_refresh,
                        "Resolved verified official list pricing for account procurement term"
                    );
                    if materialize_route_for_model(
                        state,
                        item.vendor_id,
                        &vendor.adapter,
                        &route_alias,
                        &item.canonical_model_id,
                        &item.upstream_model,
                        keep_existing_public,
                        &item.catalog_metadata,
                        snapshot.existing_route_revision,
                    )
                    .await
                    .is_ok()
                    {
                        let cached_str = cached_rate.map(|v| v.to_string());
                        let cw_str = cw_rate.map(|v| v.to_string());
                        let reas_str = reas_rate.map(|v| v.to_string());
                        let updating_existing_offer = snapshot.existing_offer_revision.is_some();
                        let offer_res = state
                            .store
                            .publish_and_activate_provider_offer_schedule(
                                item.provider_id,
                                &ProviderOfferInput {
                                    model_alias: route_alias.clone(),
                                    currency: term.currency.clone(),
                                    prompt_rate: p_rate.to_string(),
                                    completion_rate: c_rate.to_string(),
                                    expected_revision: snapshot.existing_offer_revision,
                                },
                                ProviderOfferSchedule {
                                    cached_prompt_rate: if updating_existing_offer {
                                        Some(cached_str.as_deref())
                                    } else {
                                        cached_str.as_deref().map(Some)
                                    },
                                    reasoning_completion_rate: if updating_existing_offer {
                                        Some(reas_str.as_deref())
                                    } else {
                                        reas_str.as_deref().map(Some)
                                    },
                                    cache_write_prompt_rate: if updating_existing_offer {
                                        Some(cw_str.as_deref())
                                    } else {
                                        cw_str.as_deref().map(Some)
                                    },
                                    context_tiers: if !offer_tiers.is_empty() {
                                        Some(offer_tiers.as_slice())
                                    } else if updating_existing_offer {
                                        Some(&[])
                                    } else {
                                        None
                                    },
                                },
                                actor,
                            )
                            .await;
                        if offer_res.is_ok() {
                            crate::vendors::publication::invalidate_local_snapshot();
                            match ensure_selling_authorization_for_model(
                                state,
                                &item,
                                &snapshot,
                                &acct_scope,
                                is_std_text,
                                &term.currency,
                                p_rate,
                                c_rate,
                                cached_rate,
                                reas_rate,
                                cw_rate,
                                &offer_tiers,
                                actor,
                            )
                            .await
                            {
                                SellingAuthStatus::Authorized => {
                                    let (next_stage, next_work, keep_lease, run_probe) =
                                        if is_scheduled_pricing_refresh && keep_existing_public {
                                            (ModelReadinessStage::Ready, None, false, false)
                                        } else {
                                            (ModelReadinessStage::Verifying, Some(0), true, true)
                                        };
                                    let _ = state
                                        .store
                                        .record_model_pricing_outcome(
                                            item.vendor_id,
                                            item.provider_id,
                                            item.credential_version,
                                            item.lease_generation,
                                            &item.upstream_model,
                                            Some(&route_alias),
                                            next_stage,
                                            "contract_applied",
                                            Some("account_terms"),
                                            Some(term.version),
                                            true,
                                            None,
                                            expiry_recheck_secs,
                                            next_work,
                                            keep_lease,
                                        )
                                        .await;
                                    run_probe
                                }
                                auth_fail => {
                                    let err_code =
                                        if matches!(auth_fail, SellingAuthStatus::BelowCost) {
                                            "retail_below_cost"
                                        } else {
                                            "missing_retail_price"
                                        };
                                    let _ = state
                                        .store
                                        .record_model_pricing_outcome(
                                            item.vendor_id,
                                            item.provider_id,
                                            item.credential_version,
                                            item.lease_generation,
                                            &item.upstream_model,
                                            Some(&route_alias),
                                            ModelReadinessStage::PricingRequired,
                                            "contract_applied",
                                            Some("account_terms"),
                                            Some(term.version),
                                            true,
                                            Some(err_code),
                                            expiry_recheck_secs,
                                            None,
                                            false,
                                        )
                                        .await;
                                    false
                                }
                            }
                        } else {
                            let _ = state
                                .store
                                .record_model_pricing_outcome(
                                    item.vendor_id,
                                    item.provider_id,
                                    item.credential_version,
                                    item.lease_generation,
                                    &item.upstream_model,
                                    Some(&route_alias),
                                    ModelReadinessStage::CheckingPricing,
                                    "checking",
                                    Some("account_terms"),
                                    Some(term.version),
                                    true,
                                    Some("offer_activation_retry"),
                                    Some(30),
                                    Some(30),
                                    false,
                                )
                                .await;
                            false
                        }
                    } else {
                        let _ = state
                            .store
                            .record_model_pricing_outcome(
                                item.vendor_id,
                                item.provider_id,
                                item.credential_version,
                                item.lease_generation,
                                &item.upstream_model,
                                Some(&route_alias),
                                ModelReadinessStage::CheckingPricing,
                                "checking",
                                Some("account_terms"),
                                Some(term.version),
                                true,
                                Some("route_materialization_retry"),
                                Some(30),
                                Some(30),
                                false,
                            )
                            .await;
                        false
                    }
                } else {
                    let retry_secs =
                        backoff_seconds_for_attempt(item.pricing_attempt_count + 1).clamp(300, 1800);
                    if let Err(err) = state
                        .store
                        .record_model_pricing_outcome(
                            item.vendor_id,
                            item.provider_id,
                            item.credential_version,
                            item.lease_generation,
                            &item.upstream_model,
                            Some(&route_alias),
                            ModelReadinessStage::AwaitingPricing,
                            "awaiting_official_reference",
                            Some("account_terms"),
                            Some(term.version),
                            true,
                            Some("awaiting_official_reference_price"),
                            Some(retry_secs),
                            Some(retry_secs),
                            false,
                        )
                        .await
                    {
                        tracing::warn!(
                            vendor_id = %item.vendor_id,
                            upstream_model = %item.upstream_model,
                            error = ?err,
                            "record_model_pricing_outcome failed for awaiting_official_reference"
                        );
                    }
                    false
                }
            } else {
                if let Err(err) = state
                    .store
                    .record_model_pricing_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(&route_alias),
                        ModelReadinessStage::AwaitingPricing,
                        "awaiting_official_reference",
                        Some("account_terms"),
                        Some(term.version),
                        true,
                        Some("awaiting_official_reference_price"),
                        Some(1800),
                        Some(1800),
                        false,
                    )
                    .await
                {
                    tracing::warn!(
                        vendor_id = %item.vendor_id,
                        upstream_model = %item.upstream_model,
                        error = ?err,
                        "record_model_pricing_outcome failed for fallback awaiting_official_reference"
                    );
                }
                false
            }
        } else {
            // 2) Check whether this provider integration exposes a verified official or machine-readable
            //    pricing document (`ModelCatalog`, `OfficialMarkdown`, or `OfficialPageJson`), unifying
            //    live fetch and persisted evidence through the exact same parser (.10 / .42 / .45).
            let integration = state
                .store
                .vendor_integration(item.vendor_id)
                .await
                .ok()
                .flatten();
            let adapter_id = integration
                .as_ref()
                .map(|i| i.effective_type.as_str())
                .unwrap_or("custom");
            let has_official_or_catalog_quote = adapter_supports_official_pricing_fetch(adapter_id);
            let now_ms = crate::providers::adapters::now_ms().unwrap_or(0);

            if has_official_or_catalog_quote {
                match crate::providers::adapters::pricing(state, adapter_id).await {
                    Ok(quote) => {
                        let quote_val = serde_json::to_value(&quote).ok();
                        let pricing_source_label = if quote.basis == "official_list" {
                            "official_list_public"
                        } else {
                            "provider_quote"
                        };
                        let saved_rev = if let (Some(integ), Some(val)) = (&integration, &quote_val) {
                            state
                                .store
                                .save_provider_price_evidence(
                                    item.provider_id,
                                    &integ.effective_type,
                                    integ.revision,
                                    val.clone(),
                                )
                                .await
                                .ok()
                                .and_then(|v| v["revision"].as_str()?.parse::<i64>().ok())
                        } else {
                            None
                        };
                        let parsed_rates = quote_val.as_ref().and_then(|val| {
                            parse_quote_evidence_rates_nanos(
                                val,
                                &item.upstream_model,
                                &item.canonical_model_id,
                                &platform_currency,
                                now_ms,
                            )
                        });
                        if let Some(rates) = parsed_rates
                            && materialize_route_for_model(
                                state,
                                item.vendor_id,
                                &vendor.adapter,
                                &route_alias,
                                &item.canonical_model_id,
                                &item.upstream_model,
                                keep_existing_public,
                                &item.catalog_metadata,
                                snapshot.existing_route_revision,
                            )
                            .await
                            .is_ok()
                        {
                            let p_rate = rates.prompt;
                            let c_rate = rates.completion;
                            let cached = rates.cached;
                            let cw = rates.cache_write;
                            let reas = rates.reasoning;
                            let offer_tiers = rates.to_storage_context_tiers();
                            let expiry_recheck_secs = rates
                                .effective_until_inclusive
                                .as_deref()
                                .and_then(|d| seconds_until_utc_day_after(d, now_ms));
                            tracing::info!(
                                vendor_id = %item.vendor_id,
                                provider_id = %item.provider_id,
                                adapter_id = %adapter_id,
                                canonical_model_id = %item.canonical_model_id,
                                upstream_model = %item.upstream_model,
                                pricing_source = pricing_source_label,
                                prompt_rate = p_rate,
                                completion_rate = c_rate,
                                context_tier_count = offer_tiers.len(),
                                effective_until_inclusive = ?rates.effective_until_inclusive,
                                next_pricing_recheck_secs = ?expiry_recheck_secs,
                                scheduled_refresh = is_scheduled_pricing_refresh,
                                "Resolved official/catalog quote pricing for discovered model"
                            );
                            let cached_s = cached.map(|v| v.to_string());
                            let cw_s = cw.map(|v| v.to_string());
                            let reas_s = reas.map(|v| v.to_string());
                            let updating_existing_offer = snapshot.existing_offer_revision.is_some();
                            let offer_res = state
                                .store
                                .publish_and_activate_provider_offer_schedule(
                                    item.provider_id,
                                    &ProviderOfferInput {
                                        model_alias: route_alias.clone(),
                                        currency: platform_currency.clone(),
                                        prompt_rate: p_rate.to_string(),
                                        completion_rate: c_rate.to_string(),
                                        expected_revision: snapshot.existing_offer_revision,
                                    },
                                    ProviderOfferSchedule {
                                        cached_prompt_rate: if updating_existing_offer {
                                            Some(cached_s.as_deref())
                                        } else {
                                            cached_s.as_deref().map(Some)
                                        },
                                        reasoning_completion_rate: if updating_existing_offer {
                                            Some(reas_s.as_deref())
                                        } else {
                                            reas_s.as_deref().map(Some)
                                        },
                                        cache_write_prompt_rate: if updating_existing_offer {
                                            Some(cw_s.as_deref())
                                        } else {
                                            cw_s.as_deref().map(Some)
                                        },
                                        context_tiers: if !offer_tiers.is_empty() {
                                            Some(offer_tiers.as_slice())
                                        } else if updating_existing_offer {
                                            Some(&[])
                                        } else {
                                            None
                                        },
                                    },
                                    actor,
                                )
                                .await;
                            if offer_res.is_ok() {
                                crate::vendors::publication::invalidate_local_snapshot();
                                match ensure_selling_authorization_for_model(
                                    state,
                                    &item,
                                    &snapshot,
                                    &acct_scope,
                                    is_std_text,
                                    &platform_currency,
                                    p_rate,
                                    c_rate,
                                    cached,
                                    reas,
                                    cw,
                                    &offer_tiers,
                                    actor,
                                )
                                .await
                                {
                                    SellingAuthStatus::Authorized => {
                                        let (next_stage, next_work, keep_lease, run_probe) =
                                            if is_scheduled_pricing_refresh && keep_existing_public {
                                                (ModelReadinessStage::Ready, None, false, false)
                                            } else {
                                                (ModelReadinessStage::Verifying, Some(0), true, true)
                                            };
                                        let _ = state
                                            .store
                                            .record_model_pricing_outcome(
                                                item.vendor_id,
                                                item.provider_id,
                                                item.credential_version,
                                                item.lease_generation,
                                                &item.upstream_model,
                                                Some(&route_alias),
                                                next_stage,
                                                "quoted",
                                                Some(pricing_source_label),
                                                saved_rev,
                                                true,
                                                None,
                                                expiry_recheck_secs,
                                                next_work,
                                                keep_lease,
                                            )
                                            .await;
                                        run_probe
                                    }
                                    auth_fail => {
                                        let err_code =
                                            if matches!(auth_fail, SellingAuthStatus::BelowCost) {
                                                "retail_below_cost"
                                            } else {
                                                "missing_retail_price"
                                            };
                                        let _ = state
                                            .store
                                            .record_model_pricing_outcome(
                                                item.vendor_id,
                                                item.provider_id,
                                                item.credential_version,
                                                item.lease_generation,
                                                &item.upstream_model,
                                                Some(&route_alias),
                                                ModelReadinessStage::PricingRequired,
                                                "quoted",
                                                Some(pricing_source_label),
                                                saved_rev,
                                                true,
                                                Some(err_code),
                                                expiry_recheck_secs,
                                                None,
                                                false,
                                            )
                                            .await;
                                        false
                                    }
                                }
                            } else {
                                tracing::warn!(
                                    vendor_id = %item.vendor_id,
                                    route_alias = %route_alias,
                                    existing_offer_revision = ?snapshot.existing_offer_revision,
                                    error = ?offer_res.err(),
                                    "reconcile_single_model_readiness failed to publish/activate provider quote offer; scheduling retry"
                                );
                                let _ = state
                                    .store
                                    .record_model_pricing_outcome(
                                        item.vendor_id,
                                        item.provider_id,
                                        item.credential_version,
                                        item.lease_generation,
                                        &item.upstream_model,
                                        Some(&route_alias),
                                        ModelReadinessStage::CheckingPricing,
                                        "checking",
                                        Some(pricing_source_label),
                                        saved_rev,
                                        true,
                                        Some("offer_activation_retry"),
                                        Some(30),
                                        Some(30),
                                        false,
                                    )
                                    .await;
                                false
                            }
                        } else {
                            let _ = state
                                .store
                                .record_model_pricing_outcome(
                                    item.vendor_id,
                                    item.provider_id,
                                    item.credential_version,
                                    item.lease_generation,
                                    &item.upstream_model,
                                    None,
                                    ModelReadinessStage::AwaitingPricing,
                                    "quote_unavailable",
                                    Some("provider_quote"),
                                    saved_rev,
                                    true,
                                    Some("model_not_in_provider_quote"),
                                    Some(1800),
                                    Some(1800),
                                    false,
                                )
                                .await;
                            false
                        }
                    }
                    Err(err) => {
                        let retry_secs = backoff_seconds_for_attempt(item.pricing_attempt_count + 1);
                        tracing::warn!(
                            vendor_id = %item.vendor_id,
                            provider_id = %item.provider_id,
                            adapter_id = %adapter_id,
                            canonical_model_id = %item.canonical_model_id,
                            scheduled_refresh = is_scheduled_pricing_refresh,
                            retry_secs = retry_secs,
                            error = ?err,
                            "Official/catalog quote fetch failed; scheduling bounded retry"
                        );
                        let (next_stage, next_status, next_work) =
                            if is_scheduled_pricing_refresh && keep_existing_public {
                                // Do not disrupt live service on a transient upstream fetch error;
                                // keep Ready and retry via `pricing_next_check_at`.
                                (ModelReadinessStage::Ready, "quoted", None)
                            } else {
                                (
                                    ModelReadinessStage::CheckingPricing,
                                    "quote_unavailable",
                                    Some(retry_secs),
                                )
                            };
                        let _ = state
                            .store
                            .record_model_pricing_outcome(
                                item.vendor_id,
                                item.provider_id,
                                item.credential_version,
                                item.lease_generation,
                                &item.upstream_model,
                                None,
                                next_stage,
                                next_status,
                                Some("provider_quote"),
                                None,
                                true,
                                Some("quote_fetch_failed"),
                                Some(retry_secs),
                                next_work,
                                false,
                            )
                            .await;
                        false
                    }
                }
            } else {
                let _ = state
                    .store
                    .record_model_pricing_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        None,
                        ModelReadinessStage::AwaitingPricing,
                        "no_quote_endpoint",
                        None,
                        None,
                        false,
                        Some("procurement_terms_required"),
                        None,
                        None,
                        false,
                    )
                    .await;
                false
            }
        }
    };

    if !ready_for_live_probe {
        return;
    }

    // Step 2: Execute ONE bounded REAL live execution verification probe against the
    // actual upstream endpoint and publish atomically once verified!
    execute_live_readiness_probe(state, &item, &vendor, &ciphertext, &route_alias).await;
}

async fn execute_live_readiness_probe(
    state: &AppState,
    item: &ModelReadinessWorkItem,
    vendor: &niu_storage::VendorView,
    ciphertext: &[u8],
    route_alias: &str,
) {
    let Some(cipher) = state.vendor_cipher.as_ref() else {
        return;
    };
    let Ok(api_key) = cipher.open(vendor.id, ciphertext) else {
        return;
    };
    let base = vendor.api_base.trim().trim_end_matches('/');
    let is_typesafe = crate::typesafe::matches(base);
    let protocol = vendor.adapter.as_str();
    let (url, mut payload) = if is_typesafe {
        (
            format!("{base}/systemone"),
            json!({
                "model": item.upstream_model,
                "state": { "probe": "readiness" },
                "questions": {
                    "ready": {
                        "type": "noul",
                        "instructions": "Is this a readiness verification check?"
                    }
                }
            }),
        )
    } else if protocol == "gemini" {
        let model_seg = item
            .upstream_model
            .strip_prefix("models/")
            .unwrap_or(&item.upstream_model);
        (
            format!("{base}/models/{model_seg}:generateContent"),
            json!({
                "contents": [{ "role": "user", "parts": [{ "text": "Reply with OK." }] }],
                "generationConfig": { "maxOutputTokens": 8 }
            }),
        )
    } else if protocol == "anthropic" {
        (
            format!("{base}/messages"),
            json!({
                "model": item.upstream_model,
                "max_tokens": 8,
                "messages": [{ "role": "user", "content": "Reply with OK." }]
            }),
        )
    } else {
        (
            format!("{base}/chat/completions"),
            json!({
                "model": item.upstream_model,
                "messages": [{ "role": "user", "content": "Reply with OK." }],
                "max_tokens": 8
            }),
        )
    };

    let timeout = Duration::from_secs(state.config.server.request_timeout_seconds.clamp(5, 20));
    let Ok(client) = crate::upstream::configured_client_for_endpoint(state, &url, timeout).await
    else {
        let _ = state
            .store
            .record_model_probe_outcome(
                item.vendor_id,
                item.provider_id,
                item.credential_version,
                item.lease_generation,
                &item.upstream_model,
                Some(route_alias),
                ModelReadinessStage::VerificationFailed,
                None,
                Some("endpoint_blocked"),
                None,
                json!({ "stage": "verifying", "outcome": "endpoint_blocked" }),
            )
            .await;
        return;
    };

    let mut did_max_completion_retry = false;
    loop {
        let mut req = client
            .post(&url)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&payload);
        if protocol == "gemini" {
            req = req.header("x-goog-api-key", &api_key);
        } else if protocol == "anthropic" {
            req = req
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01");
        } else {
            req = req.bearer_auth(&api_key);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                let code = if err.is_timeout() {
                    "probe_timeout"
                } else {
                    "upstream_unreachable"
                };
                let next_secs = if item.probe_attempt_count < 3 {
                    Some(backoff_seconds_for_attempt(item.probe_attempt_count + 1))
                } else {
                    None
                };
                let _ = state
                    .store
                    .record_model_probe_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(route_alias),
                        ModelReadinessStage::Verifying,
                        None,
                        Some(code),
                        next_secs,
                        json!({ "stage": "verifying", "outcome": code }),
                    )
                    .await;
                return;
            }
        };

        let status = resp.status();
        let status_code = status.as_u16() as i32;
        let mut resp = resp;
        let bytes = read_bounded_bytes(&mut resp, 262_144)
            .await
            .unwrap_or_default();

        if !status.is_success() {
            let text_lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            // Deterministic OpenAI `max_tokens` -> `max_completion_tokens` parameter fallback.
            if status == reqwest::StatusCode::BAD_REQUEST
                && !did_max_completion_retry
                && !is_typesafe
                && protocol != "gemini"
                && protocol != "anthropic"
                && text_lower.contains("max_completion_tokens")
            {
                did_max_completion_retry = true;
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("max_tokens");
                    obj.insert("max_completion_tokens".to_owned(), json!(16));
                }
                continue;
            }

            if status == reqwest::StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
                || text_lower.contains("region not supported")
                || text_lower.contains("unsupported_country_region_territory")
            {
                let _ = state
                    .store
                    .record_vendor_model_unhealthy(
                        item.vendor_id,
                        route_alias,
                        "region_unavailable",
                        Some(status_code),
                        1800,
                    )
                    .await;
                let _ = state
                    .store
                    .record_model_probe_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(route_alias),
                        ModelReadinessStage::Restricted,
                        None,
                        Some("region_restricted"),
                        Some(REGION_RESTRICTED_RECHECK_SECS),
                        json!({ "stage": "verifying", "outcome": "region_restricted", "http_status": status_code }),
                    )
                    .await;
                return;
            }

            if matches!(
                status,
                reqwest::StatusCode::NOT_FOUND
                    | reqwest::StatusCode::FORBIDDEN
                    | reqwest::StatusCode::UNAUTHORIZED
            ) {
                let health_kind = if status == reqwest::StatusCode::NOT_FOUND {
                    "not_found"
                } else {
                    "refused"
                };
                let _ = state
                    .store
                    .record_vendor_model_unhealthy(
                        item.vendor_id,
                        route_alias,
                        health_kind,
                        Some(status_code),
                        1800,
                    )
                    .await;
                let _ = state
                    .store
                    .record_model_probe_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(route_alias),
                        ModelReadinessStage::VerificationFailed,
                        None,
                        Some(health_kind),
                        None,
                        json!({ "stage": "verifying", "outcome": health_kind, "http_status": status_code }),
                    )
                    .await;
                return;
            }

            let next_secs = if item.probe_attempt_count < 3 {
                Some(backoff_seconds_for_attempt(item.probe_attempt_count + 1))
            } else {
                None
            };
            let _ = state
                .store
                .record_model_probe_outcome(
                    item.vendor_id,
                    item.provider_id,
                    item.credential_version,
                    item.lease_generation,
                    &item.upstream_model,
                    Some(route_alias),
                    ModelReadinessStage::Verifying,
                    None,
                    Some("probe_transient_error"),
                    next_secs,
                    json!({ "stage": "verifying", "outcome": "transient_error", "http_status": status_code }),
                )
                .await;
            return;
        }

        let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
            let _ = state
                .store
                .record_model_probe_outcome(
                    item.vendor_id,
                    item.provider_id,
                    item.credential_version,
                    item.lease_generation,
                    &item.upstream_model,
                    Some(route_alias),
                    ModelReadinessStage::VerificationFailed,
                    None,
                    Some("invalid_probe_response"),
                    None,
                    json!({ "stage": "verifying", "outcome": "invalid_response", "http_status": status_code }),
                )
                .await;
            return;
        };

        let verified_proof = if is_typesafe {
            doc.get("answers")
                .and_then(|a| a.get("ready"))
                .and_then(|r| r.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("noul"))
                && doc
                    .get("usage")
                    .is_some_and(|u| u.get("input_tokens").and_then(Value::as_i64).is_some() && u.get("output_tokens").and_then(Value::as_i64).is_some())
        } else if protocol == "gemini" {
            doc.get("candidates")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        } else if protocol == "anthropic" {
            doc.get("content")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        } else {
            doc.get("choices")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        };

        if !verified_proof {
            let _ = state
                .store
                .record_model_probe_outcome(
                    item.vendor_id,
                    item.provider_id,
                    item.credential_version,
                    item.lease_generation,
                    &item.upstream_model,
                    Some(route_alias),
                    ModelReadinessStage::VerificationFailed,
                    None,
                    Some("probe_missing_generation_proof"),
                    None,
                    json!({ "stage": "verifying", "outcome": "missing_proof", "http_status": status_code }),
                )
                .await;
            return;
        }

        let observed_model = doc
            .get("model")
            .or_else(|| doc.get("modelVersion"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        // G1 version-drift check: if a previously pinned observed version changed, suspend!
        if let (Some(prev), Some(curr)) = (&item.observed_model_version, &observed_model)
            && !prev.eq_ignore_ascii_case(curr)
        {
            let _ = state
                .store
                .record_vendor_model_unhealthy(
                    item.vendor_id,
                    route_alias,
                    "refused",
                    Some(status_code),
                    3600,
                )
                .await;
            let _ = state
                .store
                .record_model_probe_outcome(
                    item.vendor_id,
                    item.provider_id,
                    item.credential_version,
                    item.lease_generation,
                    &item.upstream_model,
                    Some(route_alias),
                    ModelReadinessStage::MismatchSuspended,
                    Some(curr),
                    Some("model_version_mismatch"),
                    None,
                    json!({ "stage": "verifying", "outcome": "version_mismatch", "observed_model": curr }),
                )
                .await;
            return;
        }

        // S1 (.68): Build runtime identity signature (`observed_version|protocol_family|modality`)
        // and atomically promote `public_catalog` + synchronize the `provider_managed` canonical
        // pool ONLY when runtime signatures agree! Incompatible revisions sharing a display name
        // are isolated as `MismatchSuspended` without affecting existing live sources.
        let version_token = observed_model
            .as_deref()
            .unwrap_or(&item.upstream_model)
            .trim()
            .to_ascii_lowercase();
        let protocol_family = if is_typesafe {
            "typesafe"
        } else {
            match protocol {
                "gemini" => "gemini",
                "anthropic" => "anthropic",
                _ => "openai_compatible",
            }
        };
        let modality = if is_standard_text_metadata(&item.catalog_metadata) {
            "standard_text"
        } else {
            "other"
        };
        let identity_sig = format!("{version_token}|{protocol_family}|{modality}");

        match state
            .store
            .promote_verified_vendor_model_route(
                item.vendor_id,
                route_alias,
                &item.canonical_model_id,
                &identity_sig,
                !item.is_personal,
            )
            .await
        {
            Ok(outcome) if outcome.conflicting_aliases.iter().any(|a| a == route_alias) => {
                let _ = state
                    .store
                    .record_vendor_model_unhealthy(
                        item.vendor_id,
                        route_alias,
                        "refused",
                        Some(status_code),
                        3600,
                    )
                    .await;
                let _ = state
                    .store
                    .record_model_probe_outcome(
                        item.vendor_id,
                        item.provider_id,
                        item.credential_version,
                        item.lease_generation,
                        &item.upstream_model,
                        Some(route_alias),
                        ModelReadinessStage::MismatchSuspended,
                        observed_model.as_deref(),
                        Some("identity_version_conflict"),
                        None,
                        json!({
                            "stage": "verifying",
                            "outcome": "identity_version_conflict",
                            "observed_model": observed_model,
                        }),
                    )
                    .await;
                crate::vendors::publication::invalidate_local_snapshot();
                return;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(
                    vendor_id = %item.vendor_id,
                    route_alias,
                    error = ?err,
                    "Failed to promote verified vendor model route"
                );
                return;
            }
        }

        let _ = state
            .store
            .record_model_probe_outcome(
                item.vendor_id,
                item.provider_id,
                item.credential_version,
                item.lease_generation,
                &item.upstream_model,
                Some(route_alias),
                ModelReadinessStage::Ready,
                observed_model.as_deref(),
                None,
                None,
                json!({ "stage": "verifying", "outcome": "verified", "http_status": status_code, "observed_model": observed_model }),
            )
            .await;
        let _ = state
            .store
            .record_vendor_model_healthy(item.vendor_id, route_alias, Some(status_code))
            .await;
        let _ = state
            .store
            .clear_vendor_cooldown_for_revision(item.vendor_id, item.credential_version)
            .await;
        crate::vendors::publication::invalidate_local_snapshot();
        return;
    }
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
    let trimmed_upstream = upstream_model.trim();
    let stripped_upstream = trimmed_upstream
        .strip_prefix("models/")
        .unwrap_or(trimmed_upstream);
    let candidate = match trimmed_base {
        "https://generativelanguage.googleapis.com/v1beta" => {
            let clean = stripped_upstream
                .strip_prefix("google/")
                .unwrap_or(stripped_upstream);
            format!("google/{clean}")
        }
        "https://api.typesafe.ai/v1" => {
            let clean = trimmed_upstream
                .strip_prefix("typesafe/")
                .unwrap_or(trimmed_upstream);
            format!("typesafe/{clean}")
        }
        "https://api.openai.com/v1" => {
            let clean = trimmed_upstream
                .strip_prefix("openai/")
                .unwrap_or(trimmed_upstream);
            format!("openai/{clean}")
        }
        "https://api.anthropic.com/v1" => {
            let clean = trimmed_upstream
                .strip_prefix("anthropic/")
                .unwrap_or(trimmed_upstream);
            format!("anthropic/{clean}")
        }
        "https://api.deepseek.com" | "https://api.deepseek.com/v1" => {
            let clean = trimmed_upstream
                .strip_prefix("deepseek/")
                .unwrap_or(trimmed_upstream);
            format!("deepseek/{clean}")
        }
        "https://dashscope.aliyuncs.com/compatible-mode/v1" => {
            let clean = trimmed_upstream
                .strip_prefix("qwen/")
                .unwrap_or(trimmed_upstream);
            format!("qwen/{clean}")
        }
        _ => trimmed_upstream.to_owned(),
    };
    if candidate.len() <= 200 {
        candidate
    } else {
        trimmed_upstream.chars().take(200).collect()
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
        // Never mark a newly discovered model as `checking_pricing` before a real pricing
        // evaluation runs (.59). The durable readiness reconciler claims `discovered` models
        // immediately and records exact pricing/probe outcomes.
        let (initial_unpriced_stage, initial_unpriced_error_code) =
            (ModelReadinessStage::Discovered, None);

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

    #[test]
    fn official_evidence_guard_blocks_net_rates_and_stale_docs_and_preserves_tiers_and_free_output() {
        let dec15_ms: u64 = 1_797_300_000_000; // ~2026-12-15 UTC
        let google_source = crate::providers::adapters::find("google")
            .unwrap()
            .descriptor()
            .price_source;
        let typesafe_source = crate::providers::adapters::find("typesafe")
            .unwrap()
            .descriptor()
            .price_source;

        assert!(adapter_supports_official_pricing_fetch("google"));
        assert!(adapter_supports_official_pricing_fetch("typesafe"));
        assert!(adapter_supports_official_pricing_fetch("openrouter"));

        // 1. Reseller `advertised` evidence MUST BE REJECTED for official-list discounting!
        let reseller_evidence = json!({
            "normalization_version": 2,
            "status": "available",
            "basis": "advertised",
            "source": google_source,
            "source_digest": "abc123",
            "observed_at_ms": dec15_ms,
            "prices": []
        });
        assert!(!verify_official_list_evidence(
            &reseller_evidence,
            google_source,
            dec15_ms
        ));

        // 2. Stale (>24h) official_list evidence MUST BE REJECTED!
        let stale_official = json!({
            "normalization_version": 2,
            "status": "partial",
            "basis": "official_list",
            "source": google_source,
            "source_digest": "abc123",
            "observed_at_ms": dec15_ms - (25 * 3_600 * 1_000),
            "prices": []
        });
        assert!(!verify_official_list_evidence(
            &stale_official,
            google_source,
            dec15_ms
        ));

        // 3. Verified Google official_list with context tiers (<=200k + >200k) preserves and scales tiers!
        let google_tiered = json!({
            "normalization_version": 2,
            "status": "partial",
            "basis": "official_list",
            "source": google_source,
            "source_digest": "sha256-valid",
            "observed_at_ms": dec15_ms - 60_000,
            "prices": [{
                "model": "gemini-3.1-pro-preview",
                "source_rules": {
                    "paid_tier_only": true,
                    "context_tiers": [{
                        "minimum_input_tokens": "200001",
                        "prompt_per_1m_usd": "4.00",
                        "completion_per_1m_usd": "18.00",
                        "cached_prompt_per_1m_usd": "0.40"
                    }]
                },
                "rates": [
                    { "condition": null, "meter": "input_tokens", "amount": "2.00", "currency": "USD", "per_units": 1000000, "unit": "token" },
                    { "condition": null, "meter": "output_tokens", "amount": "12.00", "currency": "USD", "per_units": 1000000, "unit": "token" },
                    { "condition": null, "meter": "cached_input_tokens", "amount": "0.20", "currency": "USD", "per_units": 1000000, "unit": "token" },
                    { "condition": "batch", "meter": "input_tokens", "amount": "1.00", "currency": "USD", "per_units": 1000000, "unit": "token" }
                ],
                "unsupported_dimensions": ["context_cache_storage_per_hour"]
            }]
        });
        assert!(verify_official_list_evidence(
            &google_tiered,
            google_source,
            dec15_ms
        ));
        let parsed = parse_quote_evidence_rates_nanos(
            &google_tiered,
            "models/gemini-3.1-pro-preview",
            "google/gemini-3.1-pro-preview",
            "USD",
            dec15_ms,
        )
        .expect("should parse tiered Google rates");
        assert_eq!(parsed.prompt, 2_000_000_000);
        assert_eq!(parsed.completion, 12_000_000_000);
        assert_eq!(parsed.cached, Some(200_000_000));
        assert_eq!(parsed.context_tiers.len(), 1);
        assert_eq!(parsed.context_tiers[0].minimum_input_tokens, "200001");
        assert_eq!(parsed.context_tiers[0].prompt, 4_000_000_000);
        assert_eq!(parsed.context_tiers[0].completion, 18_000_000_000);

        // 80% discount scales BOTH base rates AND >200k tier cleanly!
        let discounted = parsed.scale_bps(8000);
        assert_eq!(discounted.prompt, 1_600_000_000);
        assert_eq!(discounted.completion, 9_600_000_000);
        assert_eq!(discounted.context_tiers[0].prompt, 3_200_000_000);
        assert_eq!(discounted.context_tiers[0].completion, 14_400_000_000);

        // 4. Expired date-window snapshot (`effective_until_inclusive < today`) MUST BE REJECTED!
        let expired_window = json!({
            "normalization_version": 2,
            "status": "partial",
            "basis": "official_list",
            "source": google_source,
            "source_digest": "sha256-old",
            "observed_at_ms": dec15_ms,
            "prices": [{
                "model": "gemini-3.8-flash",
                "source_rules": { "effective_until_inclusive": "2026-12-01" },
                "rates": [
                    { "condition": null, "meter": "input_tokens", "amount": "0.75", "currency": "USD", "per_units": 1000000, "unit": "token" },
                    { "condition": null, "meter": "output_tokens", "amount": "3.75", "currency": "USD", "per_units": 1000000, "unit": "token" }
                ],
                "unsupported_dimensions": []
            }]
        });
        assert!(
            parse_quote_evidence_rates_nanos(
                &expired_window,
                "models/gemini-3.8-flash",
                "google/gemini-3.8-flash",
                "USD",
                dec15_ms,
            )
            .is_none()
        );

        // 5. TypeSafe Jev explicit free output ($0.042 input + $0 output) parses cleanly via documented family!
        let typesafe_ev = json!({
            "normalization_version": 2,
            "status": "available",
            "basis": "official_list",
            "source": typesafe_source,
            "source_digest": "sha256-jev",
            "observed_at_ms": dec15_ms,
            "prices": [{
                "model": "jev",
                "source_rules": {
                    "applies_to_families": ["jev", "systemone", "system-one"],
                    "explicit_free_output": true
                },
                "rates": [
                    { "condition": null, "meter": "input_tokens", "amount": "0.042", "currency": "USD", "per_units": 1000000, "unit": "token" },
                    { "condition": null, "meter": "output_tokens", "amount": "0", "currency": "USD", "per_units": 1000000, "unit": "token" }
                ],
                "unsupported_dimensions": []
            }]
        });
        assert!(verify_official_list_evidence(
            &typesafe_ev,
            typesafe_source,
            dec15_ms
        ));
        let jev_parsed = parse_quote_evidence_rates_nanos(
            &typesafe_ev,
            "jev-1",
            "typesafe/jev-1",
            "USD",
            dec15_ms,
        )
        .expect("should parse TypeSafe Jev rates");
        assert_eq!(jev_parsed.prompt, 42_000_000);
        assert_eq!(jev_parsed.completion, 0);

        // Distinct TypeSafe versions & documented aliases map to Jev pricing without collapsing revisions!
        for (up, can) in [
            ("jev-1.15", "typesafe/jev-1.15"),
            ("jev-latest", "typesafe/jev-latest"),
            ("systemone", "typesafe/systemone"),
            ("system-one", "typesafe/system-one"),
        ] {
            let r = parse_quote_evidence_rates_nanos(&typesafe_ev, up, can, "USD", dec15_ms)
                .unwrap_or_else(|| panic!("expected match for {up}/{can}"));
            assert_eq!(r.prompt, 42_000_000);
            assert_eq!(r.completion, 0);
        }
        // Unrelated model name MUST NOT match TypeSafe Jev family!
        assert!(
            parse_quote_evidence_rates_nanos(
                &typesafe_ev,
                "jeopardy-1",
                "typesafe/jeopardy-1",
                "USD",
                dec15_ms,
            )
            .is_none()
        );
    }

    #[test]
    fn canonical_aliases_prevent_double_prefix_and_keep_revisions_distinct() {
        assert_eq!(
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-2.5-flash-lite",
            ),
            "google/gemini-2.5-flash-lite"
        );
        assert_eq!(
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "google/gemini-2.5-flash-lite",
            ),
            "google/gemini-2.5-flash-lite"
        );
        assert_ne!(
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-2.5-flash",
            ),
            canonical_model_id_for_endpoint(
                "https://generativelanguage.googleapis.com/v1beta",
                "models/gemini-2.5-flash-lite",
            )
        );
        assert_eq!(
            canonical_model_id_for_endpoint("https://api.typesafe.ai/v1", "jev-1.15"),
            "typesafe/jev-1.15"
        );
        assert_eq!(
            canonical_model_id_for_endpoint("https://api.typesafe.ai/v1", "typesafe/jev-1.15"),
            "typesafe/jev-1.15"
        );
        assert_ne!(
            canonical_model_id_for_endpoint("https://api.typesafe.ai/v1", "jev-1.15"),
            canonical_model_id_for_endpoint("https://api.typesafe.ai/v1", "jev-latest")
        );
    }

    #[test]
    fn validity_window_expiry_recheck_targets_utc_day_rollover() {
        // 2026-12-31T23:55:00Z -> 300s until 2027-01-01T00:00:00Z
        let rollover_2027_ms =
            (days_from_civil(2027, 1, 1).unwrap() * 86_400) as u64 * 1_000;
        let five_min_before = rollover_2027_ms - 300_000;
        assert_eq!(
            seconds_until_utc_day_after("2026-12-31", five_min_before),
            Some(300)
        );
        // 16 days before rollover -> exact 16 * 86400 seconds
        let dec16_midnight = rollover_2027_ms - (16 * 86_400 * 1_000);
        assert_eq!(
            seconds_until_utc_day_after("2026-12-31", dec16_midnight),
            Some(16 * 86_400)
        );
        // Already past expiry -> bounded minimum 60s retry (never 0 / tight loop)
        assert_eq!(
            seconds_until_utc_day_after("2026-12-31", rollover_2027_ms + 3_600_000),
            Some(60)
        );
        // Invalid date -> None
        assert_eq!(seconds_until_utc_day_after("not-a-date", five_min_before), None);
    }
}
