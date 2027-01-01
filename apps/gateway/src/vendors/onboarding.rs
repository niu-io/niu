//! Durable one-step Provider credential onboarding, live official pricing
//! verification, lease-fenced bounded probes with non-duplicating probe ledger,
//! candidate-before-cutover safe key rotation, and revision-pinned pause impact.

use super::{
    crypto::CredentialCipher,
    models::{make_model, validate_model},
};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use uuid::Uuid;

const DEFAULT_PROBE_BUDGET_CAP_NANOS: i64 = 2_000_000; // $0.002 USD default single-run verification cap
const MAX_PROBE_BUDGET_CAP_NANOS: i64 = 100_000_000; // $0.10 hard upper ceiling per job
#[derive(Clone, Copy, Default, Deserialize)]
pub enum ProbeCurrency {
    #[default]
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "CNY")]
    Cny,
}

impl ProbeCurrency {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Usd => "USD",
            Self::Cny => "CNY",
        }
    }
}
fn native_reasoning(model: &str) -> bool {
    ["o1", "o3", "o4", "gpt-5"].iter().any(|prefix| {
        model == *prefix
            || model
                .strip_prefix(prefix)
                .is_some_and(|s| s.starts_with(['-', '.']))
    })
}

const MAX_CATALOG_PAGES: usize = 8;
const MAX_CATALOG_PAGE_BYTES: usize = 2 * 1024 * 1024;

const JOB_LEASE_SECONDS: i64 = 120;

/// Chat templates and routing instructions count as input even for a one-line
/// probe. Unlike the generation limit, this is a reservation allowance. Check
/// reported usage before accepting evidence, including on compatible proxies.
pub(super) const TEMPLATED_PROBE_INPUT_TOKENS: i64 = 128;

/// Reserve an input allowance and enforce a combined upstream generation
/// limit for visible and reasoning tokens. Never guess a thinking budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProbeHardCap {
    pub(crate) max_prompt_tokens: i64,
    pub(crate) max_output_tokens: i64,
    pub(crate) max_thinking_tokens: i64,
    pub(crate) gemini_disable_thinking: bool,
    pub(crate) text_only_modality: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardConnectionInput {
    pub preset_id: Option<String>,
    pub provider_id: Option<Uuid>,
    pub name: Option<String>,
    pub key_alias: Option<String>,
    pub adapter: Option<String>,
    pub api_base: Option<String>,
    pub api_key: String,
    pub account_scope_key: Option<String>,
    #[serde(default)]
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    pub probe_budget_currency: ProbeCurrency,
    #[serde(default)]
    pub auto_publish_standard_price: bool,
    #[serde(default)]
    pub retail_publication_consent: bool,
    #[serde(default)]
    pub auto_publish_retail_margin_bps: Option<i32>,
    pub idempotency_key: Option<Uuid>,
    pub personal_organization_id: Option<Uuid>,
    #[serde(default)]
    pub access_scope: Option<niu_storage::VendorAccessScope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyCredentialInput {
    pub upstream_models: Option<Vec<String>>,
    pub expected_revision: i64,
    #[serde(default = "default_true")]
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    pub probe_budget_currency: ProbeCurrency,
    #[serde(default)]
    pub auto_publish_standard_price: bool,
    #[serde(default)]
    pub retail_publication_consent: bool,
    #[serde(default)]
    pub auto_publish_retail_margin_bps: Option<i32>,
    pub idempotency_key: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotateCandidateInput {
    pub api_key: String,
    pub expected_revision: i64,
    pub candidate_account_scope_key: Option<String>,
    #[serde(default = "default_true")]
    pub probe_budget_authorized: bool,
    pub probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    pub probe_budget_currency: ProbeCurrency,
    pub idempotency_key: Option<Uuid>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ConfirmRotateCandidateInput {
    #[serde(default)]
    pub approved_lost_models: Option<Vec<String>>,
    #[serde(default)]
    pub allow_unproven_account_deactivation: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseResumeInput {
    pub expected_revision: i64,
    #[serde(default)]
    pub probe_budget_cap_nanos: Option<i64>,
    #[serde(default)]
    pub probe_budget_currency: ProbeCurrency,
    #[serde(default)]
    pub auto_publish_standard_price: bool,
    #[serde(default)]
    pub retail_publication_consent: bool,
    #[serde(default)]
    pub auto_publish_retail_margin_bps: Option<i32>,
    #[serde(default)]
    pub idempotency_key: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameKeyAliasInput {
    pub key_alias: String,
}

fn header_idempotency_uuid(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|s| Uuid::parse_str(s).ok())
}

fn effective_probe_cap_nanos(authorized: bool, requested: Option<i64>) -> i64 {
    if !authorized {
        return 0;
    }
    match requested {
        // Default single-run verification cap is $0.002 USD; preserve lower requested caps.
        None => DEFAULT_PROBE_BUDGET_CAP_NANOS,
        Some(v) => v.clamp(0, MAX_PROBE_BUDGET_CAP_NANOS),
    }
}

fn default_true() -> bool {
    true
}

fn resolve_actor(auth: &crate::state::AdminAuthorization) -> niu_storage::OperatorAuditActor {
    match auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    }
}

/// One-step Provider onboarding (`202 Accepted` for new durable job; `200 OK`
/// with `deduplicated: true` when the exact credential already exists in the
/// same security domain—never resurrecting paused credentials).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/onboard",
///   "method": "post",
///   "operation": {
///     "operationId": "onboardProviderConnection",
///     "summary": "Onboard a Provider credential with durable discovery and optional bounded verification",
///     "description": "Platform administration only. Saves an encrypted Provider API key, deduplicates identical keys within the same security domain via keyed HMAC fingerprint without resurrecting paused keys, and launches a durable background onboarding job (catalog discovery, official pricing resolution, optional platform-borne bounded live probe, and opt-in standard retail price publication when explicit consent is recorded).",
///     "security": [{ "bearerAuth": [] }],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["api_key"],
///             "properties": {
///               "preset_id": { "type": ["string", "null"] },
///               "provider_id": { "type": ["string", "null"], "format": "uuid" },
///               "name": { "type": ["string", "null"] },
///               "key_alias": { "type": ["string", "null"] },
///               "adapter": { "type": ["string", "null"] },
///               "api_base": { "type": ["string", "null"] },
///               "api_key": { "type": "string", "minLength": 1 },
///               "account_scope_key": { "type": ["string", "null"] },
///               "probe_budget_authorized": { "type": "boolean" },
///               "probe_budget_currency": { "type": "string", "enum": ["USD", "CNY"], "default": "USD" },
///               "probe_budget_cap_nanos": { "type": ["integer", "null"], "minimum": 0 },
///               "auto_publish_standard_price": { "type": "boolean" },
///               "retail_publication_consent": { "type": "boolean" },
///               "auto_publish_retail_margin_bps": { "type": ["integer", "null"], "minimum": 0, "maximum": 9999 },
///               "idempotency_key": { "type": ["string", "null"], "format": "uuid" },
///               "personal_organization_id": { "type": ["string", "null"], "format": "uuid", "deprecated": true, "description": "Omit for shared Providers. A non-null owner is rejected before discovery or storage." },
///               "access_scope": { "type": ["string", "null"], "enum": ["commercial", null], "description": "Omit or set commercial for a shared Provider connection. Legacy direct account scopes are rejected." }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Existing identical credential located in the same security domain (deduplicated)",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["deduplicated", "vendor_id"],
///                   "properties": {
///                     "deduplicated": { "type": "boolean" },
///                     "vendor_id": { "type": "string", "format": "uuid" },
///                     "provider_id": { "type": ["string", "null"], "format": "uuid" },
///                     "job": { "type": ["object", "null"], "additionalProperties": true }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "202": {
///         "description": "Credential saved and durable onboarding job accepted",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["deduplicated", "vendor_id"],
///                   "properties": {
///                     "deduplicated": { "type": "boolean" },
///                     "vendor_id": { "type": "string", "format": "uuid" },
///                     "provider_id": { "type": ["string", "null"], "format": "uuid" },
///                     "job": { "type": ["object", "null"], "additionalProperties": true }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid ownership, preset, API key, consent or endpoint settings" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "409": { "description": "Conflicting provider or credential state" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn onboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<OnboardConnectionInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);
    super::api::validate_credential_funding(
        state.operating_mode,
        input.personal_organization_id,
        input.access_scope,
    )?;
    if input.personal_organization_id.is_none()
        && matches!(
            input.access_scope,
            Some(
                niu_storage::VendorAccessScope::Personal | niu_storage::VendorAccessScope::Internal
            )
        )
    {
        return Err(ApiError::invalid_request(
            "A legacy direct credential needs its funding account",
        ));
    }

    let normalized_secret = CredentialCipher::normalize_credential_secret(&input.api_key)
        .map_err(|_| ApiError::invalid_request("Provide a valid non-empty Provider API key"))?;
    let key_last4 = CredentialCipher::masked_last4(normalized_secret);

    let preset_desc = match input
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => Some(
            crate::providers::adapters::find(id)
                .ok_or_else(|| ApiError::invalid_request("Choose a supported Provider preset"))?
                .descriptor(),
        ),
        None => None,
    };

    let (name, adapter, api_base, integration_type) = if let Some(desc) = preset_desc {
        let name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(desc.name)
            .to_owned();
        let api_base = input
            .api_base
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(desc.api_base)
            .to_owned();
        (
            name,
            desc.protocol.to_owned(),
            api_base,
            Some(desc.id.to_owned()),
        )
    } else {
        // When adding another API key to an existing Provider (`provider_id` supplied),
        // inherit the Provider's name (and unambiguous sibling endpoint/adapter if omitted)
        // so quick-add flows never fail when only `provider_id` + `api_key` are sent.
        let mut fallback_provider_name: Option<String> = None;
        let mut fallback_adapter: Option<String> = None;
        let mut fallback_api_base: Option<String> = None;
        if let Some(pid) = input.provider_id {
            fallback_provider_name = state.store.provider_business_name(pid).await.ok().flatten();
            if let Ok(siblings) = state.store.supplier_vendors(pid).await {
                let adapters: BTreeSet<String> = siblings
                    .iter()
                    .map(|v| v.adapter.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                let bases: BTreeSet<String> = siblings
                    .iter()
                    .map(|v| v.api_base.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                if adapters.len() == 1 {
                    fallback_adapter = adapters.into_iter().next();
                }
                if bases.len() == 1 {
                    fallback_api_base = bases.into_iter().next();
                }
            }
        }
        let name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or(fallback_provider_name)
            .ok_or_else(|| {
                ApiError::invalid_request("Provider name is required for custom services")
            })?;
        let adapter = input
            .adapter
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .or(fallback_adapter)
            .unwrap_or_else(|| "openai".to_owned());
        let api_base = input
            .api_base
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or(fallback_api_base)
            .ok_or_else(|| {
                ApiError::invalid_request("API base URL is required for custom services")
            })?;
        (name, adapter, api_base, None)
    };

    validate_model(
        "validation",
        make_model(&adapter, &api_base, "validation", json!({}), None)?,
    )?;

    // Validation above guarantees that an explicit owner is never dropped.
    let personal_owner = input.personal_organization_id;
    let access_scope = input.access_scope.unwrap_or(if personal_owner.is_some() {
        niu_storage::VendorAccessScope::Personal
    } else {
        niu_storage::VendorAccessScope::Commercial
    });
    let security_domain_key = match personal_owner {
        Some(org) => format!("org:{org}"),
        None => "commercial".to_owned(),
    };

    let probe_cap =
        effective_probe_cap_nanos(input.probe_budget_authorized, input.probe_budget_cap_nanos);
    let probe_payer = if personal_owner.is_some() {
        "owner_account"
    } else {
        "platform"
    };

    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let vendor_id = Uuid::new_v4();
    let ciphertext = cipher
        .seal(vendor_id, normalized_secret)
        .map_err(ApiError::invalid_request)?;
    let hmac = cipher
        .fingerprint_credential(&security_domain_key, &adapter, &api_base, normalized_secret)
        .map_err(ApiError::invalid_request)?;

    let margin_bps = input.auto_publish_retail_margin_bps.unwrap_or(0);
    if !(0..10_000).contains(&margin_bps) {
        return Err(ApiError::invalid_request(
            "Target retail margin basis points must be between 0 and 9999",
        ));
    }
    if input.auto_publish_standard_price && !input.retail_publication_consent {
        return Err(ApiError::invalid_request(
            "Publishing standard selling prices requires explicit operator consent to the publication scope and basis.",
        ));
    }
    if input.auto_publish_standard_price && !input.probe_budget_authorized {
        return Err(ApiError::invalid_request(
            "Publishing standard selling prices requires authorized live model verification.",
        ));
    }
    let retail_policy = publication_policy(input.auto_publish_standard_price, margin_bps);

    let result = state
        .store
        .onboard_or_dedup_vendor_credential(niu_storage::OnboardVendorCredentialInput {
            vendor_id,
            name: &name,
            key_alias: input.key_alias.as_deref(),
            adapter: &adapter,
            api_base: &api_base,
            integration_type: integration_type.as_deref(),
            existing_provider_id: input.provider_id,
            create_supplier: input.provider_id.is_none() && personal_owner.is_none(),
            personal_owner,
            access_scope,
            security_domain_key: &security_domain_key,
            account_scope_key: input.account_scope_key.as_deref(),
            credential_ciphertext: &ciphertext,
            credential_hmac_sha256: &hmac,
            key_last4: key_last4.as_deref(),
            probe_budget_authorized: input.probe_budget_authorized,
            probe_budget_cap_nanos: probe_cap,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer,
            auto_publish_standard_price: input.auto_publish_standard_price,
            retail_publication_consent: input.retail_publication_consent,
            auto_publish_retail_margin_bps: margin_bps,
            retail_publication_policy: &retail_policy,
            idempotency_key: input
                .idempotency_key
                .or_else(|| header_idempotency_uuid(&headers))
                .unwrap_or_else(Uuid::new_v4),
            actor,
        })
        .await
        .map_err(ApiError::from_store)?;

    if !result.deduplicated
        && let Some(job) = &result.job
    {
        let bg_state = state.clone();
        let job_id = job.id;
        tokio::spawn(async move {
            execute_onboarding_job(&bg_state, job_id).await;
        });
    }

    let status = if result.deduplicated {
        StatusCode::OK
    } else {
        StatusCode::ACCEPTED
    };
    Ok((status, Json(json!({ "data": result }))))
}

/// Durable read of onboarding / rotation progress, credential identity, and
/// per-model readiness (survives page reload and disconnects).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/onboarding",
///   "method": "get",
///   "operation": {
///     "operationId": "getProviderConnectionOnboardingState",
///     "summary": "Read durable onboarding and rotation state for a Provider credential",
///     "description": "Platform administration only. Returns current credential revision, active or recent onboarding/rotation job progress, probe spend and coverage diff, and per-model pricing/verification readiness.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Durable onboarding and readiness snapshot",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["vendor_id"],
///                   "properties": {
///                     "vendor_id": { "type": "string", "format": "uuid" },
///                     "latest_job": { "type": ["object", "null"], "additionalProperties": true },
///                     "models": { "type": "array", "items": { "type": "object", "additionalProperties": true } }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn onboarding_state(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let payload = state
        .store
        .get_vendor_onboarding_state(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": payload })))
}

/// Authorize and start durable live verification (`reverify`) on an already-saved
/// credential (e.g., continuing after free discovery-only onboarding) without
/// asking the operator to re-enter the API key.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/verify",
///   "method": "post",
///   "operation": {
///     "operationId": "verifyProviderConnection",
///     "summary": "Start bounded live verification on a saved Provider credential",
///     "description": "Platform administration only. Starts a lease-fenced verification job on an existing credential revision without re-entering the secret. Enforces explicit operator consent before publishing standard selling prices.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expected_revision"],
///             "properties": {
///               "upstream_models": { "type": "array", "minItems": 1, "maxItems": 500, "uniqueItems": true, "items": { "type": "string", "minLength": 1, "maxLength": 200 }, "description": "Exact upstream IDs from this key’s catalog. Import and verify only this selection. Omit for full discovery. Up to three live checks per job within the authorized budget." },
///               "expected_revision": { "type": "integer", "minimum": 1 },
///               "probe_budget_authorized": { "type": "boolean" },
///               "probe_budget_currency": { "type": "string", "enum": ["USD", "CNY"], "default": "USD" },
///               "probe_budget_cap_nanos": { "type": ["integer", "null"], "minimum": 0 },
///               "auto_publish_standard_price": { "type": "boolean" },
///               "retail_publication_consent": { "type": "boolean" },
///               "auto_publish_retail_margin_bps": { "type": ["integer", "null"], "minimum": 0, "maximum": 9999 },
///               "idempotency_key": { "type": ["string", "null"], "format": "uuid" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "202": {
///         "description": "Verification job started",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "status"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "status": { "type": "string" }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid revision or missing publication consent" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" },
///       "409": { "description": "Stale credential revision or active job conflict" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn start_verify_credential(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<VerifyCredentialInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);

    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    let margin_bps = input.auto_publish_retail_margin_bps.unwrap_or(0);
    if !(0..10_000).contains(&margin_bps) {
        return Err(ApiError::invalid_request(
            "Target retail margin basis points must be between 0 and 9999",
        ));
    }
    if input.auto_publish_standard_price && !input.retail_publication_consent {
        return Err(ApiError::invalid_request(
            "Publishing standard selling prices requires explicit operator consent to the publication scope and basis.",
        ));
    }
    if input.auto_publish_standard_price && !input.probe_budget_authorized {
        return Err(ApiError::invalid_request(
            "Publishing standard selling prices requires authorized live model verification.",
        ));
    }

    if let Some((rem, until)) = state
        .store
        .active_upstream_retry_after_wait(id, None)
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::upstream_retry_after_active(
            u32::try_from(rem).unwrap_or(1),
            &until,
        ));
    }
    let served_models = state
        .store
        .vendor_served_models(id)
        .await
        .map_err(ApiError::from_store)?;
    let enabled_served: Vec<_> = served_models.into_iter().filter(|m| m.enabled).collect();
    if !enabled_served.is_empty() {
        let mut min_wait: Option<(i32, String)> = None;
        let mut all_blocked = true;
        for m in &enabled_served {
            if let Some(wait) = state
                .store
                .active_upstream_retry_after_wait(id, Some(&m.alias))
                .await
                .map_err(ApiError::from_store)?
            {
                if min_wait.as_ref().is_none_or(|prev| wait.0 < prev.0) {
                    min_wait = Some(wait);
                }
            } else {
                all_blocked = false;
                break;
            }
        }
        if all_blocked && let Some((rem, until)) = min_wait {
            return Err(ApiError::upstream_retry_after_active(
                u32::try_from(rem).unwrap_or(1),
                &until,
            ));
        }
    }

    let personal_owner = state
        .store
        .personal_vendor_organization(id)
        .await
        .map_err(ApiError::from_store)?;
    let probe_payer = if personal_owner.is_some() {
        "owner_account"
    } else {
        "platform"
    };
    let probe_cap =
        effective_probe_cap_nanos(input.probe_budget_authorized, input.probe_budget_cap_nanos);
    let mut retail_policy = publication_policy(input.auto_publish_standard_price, margin_bps);

    if let Some(ids) = input.upstream_models {
        if ids.is_empty()
            || ids.len() > 500
            || ids.iter().any(|id| {
                id.is_empty()
                    || id.trim() != id
                    || id.chars().count() > 200
                    || id.chars().any(char::is_control)
            })
            || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
        {
            return Err(ApiError::invalid_request(
                "Select one to 500 distinct model IDs from this key's catalog",
            ));
        }
        retail_policy["upstream_models"] = json!(ids);
    }

    let job = state
        .store
        .start_credential_verification_job(niu_storage::StartCredentialVerificationInput {
            vendor_id: id,
            job_id: Uuid::new_v4(),
            expected_vendor_revision: input.expected_revision,
            probe_budget_authorized: input.probe_budget_authorized,
            probe_budget_cap_nanos: probe_cap,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer,
            auto_publish_standard_price: input.auto_publish_standard_price,
            retail_publication_consent: input.retail_publication_consent,
            auto_publish_retail_margin_bps: margin_bps,
            retail_publication_policy: &retail_policy,
            idempotency_key: input
                .idempotency_key
                .or_else(|| header_idempotency_uuid(&headers))
                .unwrap_or_else(Uuid::new_v4),
            actor,
        })
        .await
        .map_err(ApiError::from_store)?;

    let bg_state = state.clone();
    let started_id = job.id;
    tokio::spawn(async move {
        execute_onboarding_job(&bg_state, started_id).await;
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "data": job }))))
}

/// Stage a candidate API key for verification & coverage diff BEFORE replacing
/// the live credential (`202 Accepted`; `409 Conflict` with duplicate identity
/// if the secret already belongs to this or a sibling connection).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/rotate",
///   "method": "post",
///   "operation": {
///     "operationId": "startProviderConnectionRotation",
///     "summary": "Stage and verify a candidate replacement key before atomic cutover",
///     "description": "Platform administration only. Stages a candidate API key encrypted under the target revision without interrupting the active key. Verifies model coverage and procurement account scope before cutting over; pauses at `waiting_confirmation` if coverage narrows or procurement scope differs.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["api_key", "expected_revision"],
///             "properties": {
///               "api_key": { "type": "string", "minLength": 1 },
///               "expected_revision": { "type": "integer", "minimum": 1 },
///               "candidate_account_scope_key": { "type": ["string", "null"] },
///               "probe_budget_authorized": { "type": "boolean" },
///               "probe_budget_currency": { "type": "string", "enum": ["USD", "CNY"], "default": "USD" },
///               "probe_budget_cap_nanos": { "type": ["integer", "null"], "minimum": 0 },
///               "idempotency_key": { "type": ["string", "null"], "format": "uuid" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "202": {
///         "description": "Candidate rotation job accepted",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "status"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "status": { "type": "string" }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid API key or revision" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" },
///       "409": { "description": "Duplicate credential, stale revision, or active rotation conflict" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn start_rotate_candidate(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<RotateCandidateInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);

    if input.expected_revision < 1 {
        return Err(ApiError::invalid_request(
            "A positive credential revision is required",
        ));
    }
    let normalized_secret = CredentialCipher::normalize_credential_secret(&input.api_key)
        .map_err(|_| ApiError::invalid_request("Provide a valid non-empty replacement API key"))?;
    let candidate_last4 = CredentialCipher::masked_last4(normalized_secret);

    let vendor = state
        .store
        .vendor(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    if vendor.revision != input.expected_revision {
        return Err(ApiError::from_store(niu_storage::StoreError::Conflict));
    }

    let personal_owner = state
        .store
        .personal_vendor_organization(id)
        .await
        .map_err(ApiError::from_store)?;
    let security_domain_key = match personal_owner {
        Some(org) => format!("org:{org}"),
        None => "commercial".to_owned(),
    };
    let probe_payer = if personal_owner.is_some() {
        "owner_account"
    } else {
        "platform"
    };
    let probe_cap =
        effective_probe_cap_nanos(input.probe_budget_authorized, input.probe_budget_cap_nanos);

    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let job_id = Uuid::new_v4();
    let candidate_revision = vendor
        .revision
        .checked_add(1)
        .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::Conflict))?;
    let candidate_ciphertext = cipher
        .seal_rotation_candidate(id, job_id, candidate_revision, normalized_secret)
        .map_err(ApiError::invalid_request)?;
    let candidate_hmac = cipher
        .fingerprint_credential(
            &security_domain_key,
            &vendor.adapter,
            &vendor.api_base,
            normalized_secret,
        )
        .map_err(ApiError::invalid_request)?;

    // Reject re-submitting the identical currently stored API key even on
    // legacy connections that lack a `vendor_credential_metadata` row so
    // rotating to the same key can never launder health or Retry-After isolation.
    if let Some(existing_ct) = state
        .store
        .vendor_credential_ciphertext(id)
        .await
        .map_err(ApiError::from_store)?
        && !existing_ct.is_empty()
        && let Ok(existing_secret) = cipher.open(id, &existing_ct)
        && let Ok(existing_hmac) = cipher.fingerprint_credential(
            &security_domain_key,
            &vendor.adapter,
            &vendor.api_base,
            existing_secret.trim(),
        )
        && existing_hmac == candidate_hmac
    {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "error": {
                    "type": "duplicate_credential",
                    "message": "This API key is already saved on this connection. Supply a different key to rotate."
                }
            })),
        ));
    }

    match state
        .store
        .start_candidate_key_rotation(niu_storage::StartCandidateRotationInput {
            vendor_id: id,
            job_id,
            expected_vendor_revision: input.expected_revision,
            security_domain_key: &security_domain_key,
            candidate_account_scope_key: input.candidate_account_scope_key.as_deref(),
            candidate_ciphertext: &candidate_ciphertext,
            candidate_hmac_sha256: &candidate_hmac,
            candidate_last4: candidate_last4.as_deref(),
            probe_budget_authorized: input.probe_budget_authorized,
            probe_budget_cap_nanos: probe_cap,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer,
            idempotency_key: input
                .idempotency_key
                .or_else(|| header_idempotency_uuid(&headers))
                .unwrap_or_else(Uuid::new_v4),
            actor,
        })
        .await
        .map_err(ApiError::from_store)?
    {
        niu_storage::StartCandidateRotationOutcome::Started(job) => {
            let bg_state = state.clone();
            let started_id = job.id;
            tokio::spawn(async move {
                execute_onboarding_job(&bg_state, started_id).await;
            });
            Ok((StatusCode::ACCEPTED, Json(json!({ "data": job }))))
        }
        niu_storage::StartCandidateRotationOutcome::DuplicateKey(dup) => {
            let suffix = dup
                .key_last4
                .as_deref()
                .map(|l4| format!(" (...{l4})"))
                .unwrap_or_default();
            let label = format!("{}{}", dup.short_label, suffix);
            Ok((
                StatusCode::CONFLICT,
                Json(json!({
                    "error": {
                        "type": "duplicate_credential",
                        "message": format!("This API key is already saved as {label}.")
                    },
                    "duplicate": dup
                })),
            ))
        }
    }
}

/// Explicitly confirm swapping a `waiting_confirmation` rotation candidate
/// whose verified model coverage is smaller than the current key or whose
/// procurement account scope differs. In-transaction checks re-verify live
/// models, candidate probe evidence, exact lost-model approval, and account scope!
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/rotate/{job_id}/confirm",
///   "method": "post",
///   "operation": {
///     "operationId": "confirmProviderConnectionRotation",
///     "summary": "Confirm atomic cutover for a staged Provider key rotation",
///     "description": "Platform administration only. Explicitly authorizes cutting over a `waiting_confirmation` candidate key after verifying coverage reduction and procurement account scope changes inside a single transaction.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "job_id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": false,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "properties": {
///               "approved_lost_models": { "type": ["array", "null"], "items": { "type": "string" } },
///               "allow_unproven_account_deactivation": { "type": "boolean" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Candidate key atomically promoted to live credential",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["vendor", "job", "reauthorized_offers"],
///                   "properties": {
///                     "vendor": { "type": "object", "additionalProperties": true },
///                     "job": { "type": "object", "additionalProperties": true },
///                     "reauthorized_offers": { "type": "integer" }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid confirmation payload" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Rotation job not found" },
///       "409": { "description": "Rotation job is not awaiting confirmation or state changed" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn confirm_rotate_candidate(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);

    let input: ConfirmRotateCandidateInput = if body.is_empty() {
        ConfirmRotateCandidateInput::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| ApiError::invalid_request("Invalid rotation confirmation payload"))?
    };

    let Some((job, Some(candidate_ct))) = state
        .store
        .get_vendor_onboarding_job(id, job_id)
        .await
        .map_err(ApiError::from_store)?
    else {
        return Err(ApiError::not_found());
    };
    if job.job_kind != "rotate_candidate" || job.status != "waiting_confirmation" {
        return Err(ApiError::from_store(niu_storage::StoreError::Conflict));
    }
    let candidate_rev = job
        .candidate_revision
        .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::Conflict))?;
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let candidate_secret = cipher
        .open_rotation_candidate(id, job.id, candidate_rev, &candidate_ct)
        .map_err(|_| ApiError::unavailable())?;
    let re_sealed = cipher
        .seal(id, &candidate_secret)
        .map_err(|_| ApiError::unavailable())?;

    let approved_lost = input.approved_lost_models.unwrap_or_default();

    let (vendor, finished, reauthorized) = state
        .store
        .complete_candidate_key_rotation_swap(
            job.id,
            id,
            &re_sealed,
            niu_storage::SwapAuthorization::ConfirmedReduction {
                actor,
                approved_lost_models: &approved_lost,
                allow_unproven_account_deactivation: input.allow_unproven_account_deactivation,
            },
        )
        .await
        .map_err(ApiError::from_store)?;

    Ok(Json(json!({
        "data": {
            "vendor": vendor,
            "job": finished,
            "reauthorized_offers": reauthorized
        }
    })))
}

/// Cancel an in-progress or waiting candidate rotation without touching the live key.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/rotate/{job_id}/cancel",
///   "method": "post",
///   "operation": {
///     "operationId": "cancelProviderConnectionRotation",
///     "summary": "Cancel a staged Provider key rotation without interrupting the active key",
///     "description": "Platform administration only. Cancels an active or waiting candidate key rotation and erases the staged candidate ciphertext while keeping the current live key uninterrupted.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
///       { "name": "job_id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Cancelled rotation job",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "status"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "status": { "type": "string" }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Rotation job not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn cancel_rotate_candidate(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let job = state
        .store
        .cancel_candidate_key_rotation(id, job_id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": job })))
}

/// Revision-pinned pause impact preview (affected models + remaining fallback sources).
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/impact",
///   "method": "get",
///   "operation": {
///     "operationId": "getProviderConnectionPauseImpact",
///     "summary": "Preview model availability impact of pausing a Provider credential",
///     "description": "Platform administration only. Computes revision-pinned pause impact listing models currently served by this key and whether sibling fallback sources remain available.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "responses": {
///       "200": {
///         "description": "Pause impact preview",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["vendor_id", "revision"],
///                   "properties": {
///                     "vendor_id": { "type": "string", "format": "uuid" },
///                     "revision": { "type": "integer" },
///                     "affected_models": { "type": "array", "items": { "type": "object", "additionalProperties": true } }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn pause_impact(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let impact = state
        .store
        .vendor_pause_impact(id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": impact })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/pause",
///   "method": "post",
///   "operation": {
///     "operationId": "pauseProviderConnection",
///     "summary": "Pause a Provider credential immediately while preserving in-flight settlement",
///     "description": "Platform administration only. Revision-fenced pause that immediately stops new request dispatch on this credential while letting in-flight requests settle under their pinned agreement.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expected_revision"],
///             "properties": {
///               "expected_revision": { "type": "integer", "minimum": 1 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Paused credential state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["id", "enabled", "revision"],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "enabled": { "type": "boolean" },
///                     "revision": { "type": "integer" }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" },
///       "409": { "description": "Stale expected_revision" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn pause_credential(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<PauseResumeInput>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let vendor = state
        .store
        .set_vendor_pause_state(id, input.expected_revision, true)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({ "data": vendor })))
}

/// Rename ONLY the operator-visible `key_alias` on `vendor_credential_metadata`
/// without mutating `vendors` or bumping `vendors.revision`, preserving all bound
/// contracts, readiness records, verification status, and active jobs.
///
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}",
///   "method": "patch",
///   "operation": {
///     "operationId": "renameProviderConnectionAlias",
///     "summary": "Rename a Provider API key alias without rotating or invalidating its revision",
///     "description": "Platform administration only. Updates ONLY vendor_credential_metadata.key_alias (initializing metadata for legacy connections if needed) without modifying vendors.revision or invalidating bound contracts and verification evidence.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["key_alias"],
///             "properties": {
///               "key_alias": { "type": "string", "minLength": 1, "maxLength": 100 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Updated credential metadata identity",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["vendor_id", "short_label", "active_vendor_revision"],
///                   "properties": {
///                     "vendor_id": { "type": "string", "format": "uuid" },
///                     "short_label": { "type": "string" },
///                     "key_alias": { "type": ["string", "null"] },
///                     "active_vendor_revision": { "type": "integer" }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid key alias" },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn rename_connection_alias(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<RenameKeyAliasInput>,
) -> Result<Json<Value>, ApiError> {
    state.authorize_platform_headers(&headers).await?;
    let trimmed = input.key_alias.trim();
    let char_len = trimmed.chars().count();
    if char_len == 0 || char_len > 100 {
        return Err(ApiError::invalid_request(
            "Provide a key alias between 1 and 100 characters",
        ));
    }
    let identity = state
        .store
        .rename_vendor_key_alias(id, trimmed)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "data": identity })))
}

/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/connections/{id}/resume",
///   "method": "post",
///   "operation": {
///     "operationId": "resumeProviderConnection",
///     "summary": "Re-verify and resume a paused Provider credential",
///     "description": "Platform administration only. Persists a durable re-verification job while keeping the credential paused and isolated until live auth, catalog, pricing, and bounded verification pass; then atomically re-enables ONLY verified models.",
///     "security": [{ "bearerAuth": [] }],
///     "parameters": [
///       { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["expected_revision"],
///             "properties": {
///               "expected_revision": { "type": "integer", "minimum": 1 },
///               "probe_budget_currency": { "type": "string", "enum": ["USD", "CNY"], "default": "USD" },
///               "probe_budget_cap_nanos": { "type": ["integer", "null"], "minimum": 0 },
///               "auto_publish_standard_price": { "type": "boolean" },
///               "retail_publication_consent": { "type": "boolean" },
///               "auto_publish_retail_margin_bps": { "type": ["integer", "null"], "minimum": 0, "maximum": 9999 },
///               "idempotency_key": { "type": ["string", "null"], "format": "uuid" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "202": {
///         "description": "Durable re-verification job accepted; credential remains paused until verified",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["status", "vendor", "job"],
///                   "properties": {
///                     "status": { "type": "string", "enum": ["verifying"] },
///                     "vendor": { "type": "object", "additionalProperties": true },
///                     "job": { "type": "object", "additionalProperties": true }
///                   },
///                   "additionalProperties": true
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": { "description": "Authentication required" },
///       "403": { "description": "Platform administration required" },
///       "404": { "description": "Credential not found" },
///       "409": { "description": "Stale expected_revision or retired credential" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn resume_credential(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<PauseResumeInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let authorization = state.authorize_platform_headers(&headers).await?;
    let actor = resolve_actor(&authorization);
    let margin_bps = input.auto_publish_retail_margin_bps.unwrap_or(0);
    if !(0..10_000).contains(&margin_bps) {
        return Err(ApiError::invalid_request(
            "Target retail margin basis points must be between 0 and 9999",
        ));
    }
    if input.auto_publish_standard_price && !input.retail_publication_consent {
        return Err(ApiError::invalid_request(
            "Publishing standard selling prices requires explicit operator consent to the publication scope and basis.",
        ));
    }
    if let Some((rem, until)) = state
        .store
        .active_upstream_retry_after_wait(id, None)
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::upstream_retry_after_active(
            u32::try_from(rem).unwrap_or(1),
            &until,
        ));
    }
    let served_models = state
        .store
        .vendor_served_models(id)
        .await
        .map_err(ApiError::from_store)?;
    let enabled_served: Vec<_> = served_models.into_iter().filter(|m| m.enabled).collect();
    if !enabled_served.is_empty() {
        let mut min_wait: Option<(i32, String)> = None;
        let mut all_blocked = true;
        for m in &enabled_served {
            if let Some(wait) = state
                .store
                .active_upstream_retry_after_wait(id, Some(&m.alias))
                .await
                .map_err(ApiError::from_store)?
            {
                if min_wait.as_ref().is_none_or(|prev| wait.0 < prev.0) {
                    min_wait = Some(wait);
                }
            } else {
                all_blocked = false;
                break;
            }
        }
        if all_blocked && let Some((rem, until)) = min_wait {
            return Err(ApiError::upstream_retry_after_active(
                u32::try_from(rem).unwrap_or(1),
                &until,
            ));
        }
    }

    let probe_cap = effective_probe_cap_nanos(true, input.probe_budget_cap_nanos);
    let retail_policy = publication_policy(input.auto_publish_standard_price, margin_bps);
    // Resuming never imports the rest of the upstream catalog.
    let mut retail_policy = retail_policy;
    retail_policy["configured_only"] = json!(true);
    retail_policy["resume"] = json!(true);
    let (vendor, job) = state
        .store
        .start_resume_reverify_job(niu_storage::StartCredentialVerificationInput {
            vendor_id: id,
            job_id: Uuid::new_v4(),
            expected_vendor_revision: input.expected_revision,
            probe_budget_authorized: true,
            probe_budget_cap_nanos: probe_cap,
            probe_budget_currency: input.probe_budget_currency.code(),
            probe_payer: "platform",
            auto_publish_standard_price: input.auto_publish_standard_price,
            retail_publication_consent: input.retail_publication_consent,
            auto_publish_retail_margin_bps: margin_bps,
            retail_publication_policy: &retail_policy,
            idempotency_key: input
                .idempotency_key
                .or_else(|| header_idempotency_uuid(&headers))
                .unwrap_or_else(Uuid::new_v4),
            actor,
        })
        .await
        .map_err(ApiError::from_store)?;

    let bg_state = state.clone();
    let job_id = job.id;
    tokio::spawn(async move {
        execute_onboarding_job(&bg_state, job_id).await;
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "data": {
                "status": "verifying",
                "id": vendor.id,
                "enabled": vendor.enabled,
                "revision": vendor.revision,
                "vendor": vendor,
                "job": job,
            }
        })),
    ))
}

fn publication_policy(publish: bool, margin_bps: i32) -> Value {
    if publish {
        json!({
            "mode": if margin_bps == 0 { "pass_through_at_cost" } else { "approved_margin_bps" },
            "margin_bps": margin_bps,
            "same_currency_only": true,
            "verified_models_only": true,
            "skip_existing_prices": true,
            "block_below_cost_conflicts": true,
            "no_all_customer_grant": true,
            "consent_recorded": true,
        })
    } else {
        json!({
            "mode": "manual_pending",
            "consent_recorded": false,
        })
    }
}

/// One explicitly authorized model on the exact revision that was priced.
/// The saved agreement ID also fences retries of the original save.
pub(crate) async fn trigger_reverify_for_agreement(
    state: &AppState,
    record: &niu_storage::ProcurementAgreementRecord,
    actor: niu_storage::OperatorAuditActor,
    publish_at_cost: bool,
) -> Vec<Value> {
    let (Some(vid), Some(rev)) = (record.vendor_id, record.vendor_revision) else {
        return vec![];
    };
    let model_aliases = &record.model_aliases;
    let mut retail_policy = publication_policy(publish_at_cost, 0);
    retail_policy["configured_only"] = json!(true);
    if !model_aliases.is_empty() {
        retail_policy["model_aliases"] = json!(model_aliases);
    }
    let mut started = Vec::new();

    let job_id = Uuid::new_v4();
    if let Ok(job) = state
        .store
        .start_credential_verification_job(niu_storage::StartCredentialVerificationInput {
            vendor_id: vid,
            job_id,
            expected_vendor_revision: rev,
            probe_budget_authorized: true,
            probe_budget_cap_nanos: DEFAULT_PROBE_BUDGET_CAP_NANOS,
            probe_budget_currency: &record.currency,
            probe_payer: "platform",
            auto_publish_standard_price: publish_at_cost,
            retail_publication_consent: publish_at_cost,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &retail_policy,
            idempotency_key: record.id,
            actor,
        })
        .await
    {
        started.push(json!({
            "job_id": job.id,
            "vendor_id": vid,
            "status": job.status,
        }));
        let bg_state = state.clone();
        let spawn_id = job.id;
        tokio::spawn(async move {
            execute_onboarding_job(&bg_state, spawn_id).await;
        });
    }
    started
}

#[derive(Clone)]
struct DiscoveredCatalogEntry {
    upstream_id: String,
    context_length: Option<u64>,
    max_output_tokens: Option<u64>,
    supports_generate: bool,
    supports_embeddings: bool,
}

fn discovered_model_capabilities(
    adapter: &str,
    effective_adapter_id: Option<&str>,
    entry: &DiscoveredCatalogEntry,
) -> Value {
    let mut catalog = json!({});
    if let Some(ctx) = entry.context_length.filter(|v| *v > 0) {
        catalog["context_length"] = json!(ctx);
    }
    if let Some(max_out) = entry.max_output_tokens.filter(|v| *v > 0) {
        catalog["max_completion_tokens"] = json!(max_out);
    }
    let mut caps = super::api::imported_model_capabilities(adapter, &entry.upstream_id, &catalog);
    if let Some(obj) = caps.as_object_mut() {
        if adapter == "gemini" && entry.supports_generate {
            obj.insert("supports_generate_content".to_owned(), json!(true));
            obj.insert(
                "supports_generate_content_streaming".to_owned(),
                json!(true),
            );
            // Leave tool and structured-output flags omitted so make_model
            // applies native Gemini defaults while preserving explicit false
            // overrides saved later by an operator.
            obj.remove("supports_tool_calls");
            obj.remove("supports_streaming_tool_calls");
            obj.remove("supports_structured_output");
        }
        if entry.supports_embeddings {
            obj.insert("supports_embeddings".to_owned(), json!(true));
            obj.insert("supports_embedding_dimensions".to_owned(), json!(true));
            obj.insert("supports_embedding_base64".to_owned(), json!(true));
        }
        if effective_adapter_id == Some("typesafe") {
            obj.insert("supports_decisions".to_owned(), json!(true));
        }
    }
    caps
}

#[derive(Debug)]
#[allow(dead_code)]
enum UpstreamCheckFailure {
    Auth(u16, String),
    Region451(String),
    Quota(u16, String),
    Timeout(String),
    Network(String),
}

impl UpstreamCheckFailure {
    fn category(&self) -> &'static str {
        match self {
            Self::Auth(_, _) => "auth",
            Self::Region451(_) => "region_451",
            Self::Quota(_, _) => "quota",
            Self::Timeout(_) => "timeout",
            Self::Network(_) => "network",
        }
    }
    fn code(&self) -> &'static str {
        match self {
            Self::Auth(_, _) => "upstream_auth_rejected",
            Self::Region451(_) => "upstream_region_restricted_451",
            Self::Quota(_, _) => "upstream_quota_exceeded",
            Self::Timeout(_) => "upstream_timeout",
            Self::Network(_) => "upstream_unreachable",
        }
    }
    fn verification_status(&self) -> &'static str {
        match self {
            Self::Auth(_, _) => "auth_failed",
            Self::Region451(_) => "region_restricted_451",
            Self::Quota(_, _) => "quota_exceeded",
            Self::Timeout(_) | Self::Network(_) => "unreachable",
        }
    }
    fn message(&self) -> &str {
        match self {
            Self::Auth(_, m)
            | Self::Region451(m)
            | Self::Quota(_, m)
            | Self::Timeout(m)
            | Self::Network(m) => m,
        }
    }
}

fn parse_catalog_page(
    adapter: &str,
    api_base: &str,
    doc: &Value,
    seen_ids: &mut BTreeSet<String>,
) -> Result<Vec<DiscoveredCatalogEntry>, UpstreamCheckFailure> {
    let typesafe = is_typesafe_endpoint(api_base, "");
    let (items, uses_models_name) = if adapter == "gemini" {
        (doc.get("models").and_then(Value::as_array), true)
    } else if typesafe {
        if let Some(models) = doc.get("models").and_then(Value::as_array) {
            (Some(models), true)
        } else {
            (doc.get("data").and_then(Value::as_array), false)
        }
    } else {
        (doc.get("data").and_then(Value::as_array), false)
    };
    let Some(items) = items else {
        return Err(UpstreamCheckFailure::Network(
            "Provider model list schema was unexpected".into(),
        ));
    };

    let mut page_entries = Vec::new();
    for item in items {
        let raw_id = if adapter == "gemini" {
            item.get("name")
                .and_then(Value::as_str)
                .map(|n| n.strip_prefix("models/").unwrap_or(n))
        } else if uses_models_name {
            item.get("name")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
        } else {
            item.get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
        };
        let Some(id_str) = raw_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 200)
        else {
            continue;
        };
        if !seen_ids.insert(id_str.to_owned()) {
            continue;
        }
        let (supports_generate, supports_embeddings) = if adapter == "gemini" {
            let methods: Vec<&str> = item
                .get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let supports_gen = methods.contains(&"generateContent");
            let emb = methods
                .iter()
                .any(|m| *m == "embedContent" || *m == "batchEmbedContents");
            (supports_gen, emb && !supports_gen)
        } else {
            let lower = id_str.to_ascii_lowercase();
            let emb = lower.contains("embed");
            (!emb, emb)
        };
        page_entries.push(DiscoveredCatalogEntry {
            upstream_id: id_str.to_owned(),
            context_length: item
                .get("inputTokenLimit")
                .or_else(|| item.get("context_length"))
                .or_else(|| item.get("per_request_context"))
                .and_then(Value::as_u64),
            max_output_tokens: item
                .get("outputTokenLimit")
                .or_else(|| item.pointer("/top_provider/max_completion_tokens"))
                .and_then(Value::as_u64),
            supports_generate,
            supports_embeddings,
        });
    }
    Ok(page_entries)
}

/// Paginated, bounded read-only upstream model catalog fetch (`GET /models`).
/// Never charges the upstream account and never treats an interrupted cursor as deletion.
async fn fetch_paginated_catalog(
    state: &AppState,
    adapter: &str,
    api_base: &str,
    api_key: &str,
) -> Result<(Vec<DiscoveredCatalogEntry>, bool), UpstreamCheckFailure> {
    let base = api_base.trim_end_matches('/');
    let endpoint = format!("{base}/models");
    let client =
        crate::upstream::configured_client_for_endpoint(state, &endpoint, Duration::from_secs(12))
            .await
            .map_err(|_| {
                UpstreamCheckFailure::Network("Provider endpoint could not be reached".into())
            })?;

    let mut entries: Vec<DiscoveredCatalogEntry> = Vec::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    let mut next_token: Option<String> = None;
    let mut complete = false;

    for _page in 0..MAX_CATALOG_PAGES {
        let mut req = client
            .get(&endpoint)
            .header(axum::http::header::ACCEPT, "application/json");
        if adapter == "gemini" {
            req = req
                .header("x-goog-api-key", api_key)
                .query(&[("pageSize", "1000")]);
            if let Some(tok) = next_token.as_deref() {
                req = req.query(&[("pageToken", tok)]);
            }
        } else if adapter == "anthropic" {
            req = req
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01")
                .query(&[("limit", "1000")]);
            if let Some(tok) = next_token.as_deref() {
                req = req.query(&[("after_id", tok)]);
            }
        } else {
            req = req.bearer_auth(api_key);
        }

        let mut resp = req.send().await.map_err(|err| {
            if err.is_timeout() {
                UpstreamCheckFailure::Timeout("Model discovery timed out".into())
            } else {
                UpstreamCheckFailure::Network("Could not connect to Provider model endpoint".into())
            }
        })?;
        let status = resp.status();
        let code = status.as_u16();
        if !status.is_success() {
            return Err(match code {
                401 | 403 => UpstreamCheckFailure::Auth(
                    code,
                    format!("Upstream rejected API key (HTTP {code})"),
                ),
                451 => UpstreamCheckFailure::Region451(
                    "Upstream region restriction (HTTP 451); API key was not rejected as invalid"
                        .into(),
                ),
                429 => UpstreamCheckFailure::Quota(
                    code,
                    "Upstream rate-limited discovery (HTTP 429)".into(),
                ),
                _ => UpstreamCheckFailure::Network(format!(
                    "Upstream model list returned HTTP {code}"
                )),
            });
        }

        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|_| {
            UpstreamCheckFailure::Network("Interrupted while reading Provider model list".into())
        })? {
            if bytes.len().saturating_add(chunk.len()) > MAX_CATALOG_PAGE_BYTES {
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        let doc: Value = serde_json::from_slice(&bytes).map_err(|_| {
            UpstreamCheckFailure::Network("Provider returned unreadable model list JSON".into())
        })?;

        let page_entries = parse_catalog_page(adapter, api_base, &doc, &mut seen_ids)?;
        entries.extend(page_entries);

        if adapter == "gemini" {
            let next = doc
                .get("nextPageToken")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if next.is_none() {
                complete = true;
                break;
            }
            next_token = next;
        } else if adapter == "anthropic" {
            if doc.get("has_more").and_then(Value::as_bool) != Some(true) {
                complete = true;
                break;
            }
            next_token = doc
                .get("last_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if next_token.is_none() {
                complete = true;
                break;
            }
        } else {
            complete = true;
            break;
        }
    }

    Ok((entries, complete))
}

#[path = "public_rates.rs"]
mod public_rates;

// Protocol compatibility alone never establishes who bills the account.
fn official_service(host: &str) -> Option<&'static str> {
    match host {
        "generativelanguage.googleapis.com" => Some("google"),
        "api.deepseek.com" => Some("deepseek"),
        "api.qnaigc.com" => Some("qiniu"),
        "api.typesafe.ai" => Some("typesafe"),
        _ => None,
    }
}

fn published_text_rates(
    entry: Option<&Value>,
    reviewed: Option<&Value>,
) -> Option<VerifiedProbeRates> {
    entry
        .and_then(|p| {
            if p["source_rules"]["source"] == public_rates::QINIU_SOURCE {
                public_rates::parse(p, 1000)
            } else {
                VerifiedProbeRates::from_official_price_entry(p)
            }
        })
        .or_else(|| reviewed.and_then(|p| public_rates::parse(p, 1_000_000)))
}

// Only enrich an explicit administrator catalog read. A price-source failure
// must not block discovery or turn an unmatched model into a free model.
pub(super) async fn preview_public_rates(
    state: &AppState,
    base: &str,
    result: &mut Value,
    qiniu_html: Option<&str>,
) {
    let host = public_rates::host(base);
    if !public_rates::direct(&host) {
        return;
    }
    let official = async {
        if host == "api.qnaigc.com" {
            qiniu_html.and_then(public_rates::qiniu_document)
        } else if let Some(service) = official_service(&host) {
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                crate::providers::adapters::pricing(state, service),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .filter(|p| p.basis == "official_list")
            .and_then(|p| serde_json::to_value(p).ok())
        } else {
            None
        }
    };
    // One public request, without model IDs or the administrator's provider key.
    let reference = async {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            crate::providers::adapters::pricing(state, "openrouter"),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|p| serde_json::to_value(p).ok())
    };
    let (doc, router) = tokio::join!(official, reference);
    let Some(rows) = result["data"].as_array_mut() else {
        return;
    };
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        let entry = doc
            .as_ref()
            .and_then(|d| find_official_model_price_json(d, id));
        let reviewed = doc
            .is_none()
            .then(|| public_rates::reviewed(&host, id))
            .flatten();
        let published = published_text_rates(entry.as_ref(), reviewed.as_ref());
        if let Some(reference) = router
            .as_ref()
            .and_then(|d| public_rates::reference(d, id))
            .and_then(|p| public_rates::parse(&p, 1))
        {
            row["openrouter_text_price"] =
                text_preview(&reference, "https://openrouter.ai/api/v1/models");
        }
        let Some(r) = published else {
            continue;
        };
        let source = reviewed
            .as_ref()
            .map(|p| &p["source_rules"]["source"])
            .or_else(|| doc.as_ref().map(|p| &p["source"]));
        let Some(source) = source.and_then(Value::as_str) else {
            continue;
        };
        row["public_text_price"] = text_preview(&r, source);
    }
}

fn text_preview(r: &VerifiedProbeRates, source: &str) -> Value {
    let mut bands = vec![json!({
        "minimum_input_tokens":"0",
        "prompt_rate":r.prompt_rate_per_1m_nanos.to_string(),
        "completion_rate":r.completion_rate_per_1m_nanos.to_string(),
        "cached_prompt_rate":r.cached_prompt_rate_per_1m_nanos.map(|v|v.to_string()),
        "cache_write_prompt_rate":r.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"].as_i64().map(|v|v.to_string()),
        "reasoning_completion_rate":r.rate_snapshot["reasoning_completion_rate_per_1m_nanos"].as_i64().map(|v|v.to_string()),
    })];
    bands.extend(r.context_tiers.iter().map(|t| json!(t)));
    json!({
        "source":source,"currency":r.currency,"bands":bands,
        "effective_until_epoch": r.effective_until_epoch,
        "write_ceiling":r.rate_snapshot["source_rules"]["write_ceiling"] == true,
    })
}

/// Exact official model-price lookup:
/// Matches ONLY when the official pricing document EXPLICITLY declares the exact
/// upstream model ID (`entry["model"]` or `entry["source_rules"]["explicit_model_ids"]`,
/// stripping only Google's `models/` resource path prefix).
/// NEVER inherits GA/official pricing onto `-preview`, `-latest`, `-exp`, or
/// undeclared snapshot suffixes.
fn find_official_model_price_json(pricing_value: &Value, upstream_id: &str) -> Option<Value> {
    let prices = pricing_value.get("prices")?.as_array()?;
    let normalized = upstream_id
        .trim()
        .strip_prefix("models/")
        .unwrap_or(upstream_id.trim())
        .to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    prices
        .iter()
        .find(|entry| {
            let direct = entry
                .get("model")
                .and_then(Value::as_str)
                .is_some_and(|m| m.eq_ignore_ascii_case(&normalized));
            if direct {
                return true;
            }
            entry
                .pointer("/source_rules/explicit_model_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .any(|id| id.eq_ignore_ascii_case(&normalized))
                })
        })
        .cloned()
}

/// Exact integer conversion of a non-negative decimal currency amount (e.g. `"0.10"`,
/// `"0.042"`, `"1.25"`, `"0"`) priced per `per_units` tokens into integer currency
/// nanounits per 1,000,000 tokens (ZERO floating-point math!).
fn decimal_amount_to_nanos_per_1m(amount: &str, per_units: u64) -> Option<i64> {
    let trimmed = amount.trim();
    if trimmed.is_empty() || per_units == 0 {
        return None;
    }
    let (whole_str, frac_str) = match trimmed.split_once('.') {
        Some((w, f)) => (w, f),
        None => (trimmed, ""),
    };
    if whole_str.is_empty()
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
        || !frac_str.bytes().all(|b| b.is_ascii_digit())
        || frac_str.len() > 18
    {
        return None;
    }
    // Scale first: a sub-nano per-token rate can be exact per million.
    let scale = 10i128.checked_pow(frac_str.len() as u32)?;
    let fraction = if frac_str.is_empty() {
        0
    } else {
        frac_str.parse::<i128>().ok()?
    };
    let amount = whole_str
        .parse::<i128>()
        .ok()?
        .checked_mul(scale)?
        .checked_add(fraction)?;
    let numerator = amount.checked_mul(1_000_000_000_000_000)?;
    let denominator = scale.checked_mul(i128::from(per_units))?;
    if numerator % denominator != 0 {
        return None;
    }
    i64::try_from(numerator / denominator).ok()
}

pub(crate) fn parse_iso_utc_date_to_epoch(iso: &str) -> Option<i64> {
    let date_part = iso.trim().get(..10)?;
    let mut parts = date_part.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > last {
        return None;
    }
    // Howard Hinnant days-from-civil algorithm (UTC midnight).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m_adj = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * m_adj + 2) / 5 + (day as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    days.checked_mul(86_400)
}

#[derive(Clone, Debug)]
pub(crate) struct VerifiedProbeRates {
    pub(crate) currency: String,
    pub(crate) unit: String,
    pub(crate) model_kind: String,
    pub(crate) prompt_rate_per_1m_nanos: i64,
    pub(crate) completion_rate_per_1m_nanos: i64,
    pub(crate) cached_prompt_rate_per_1m_nanos: Option<i64>,
    pub(crate) context_tiers: Vec<niu_storage::ContextPriceTier>,
    pub(crate) effective_from_epoch: Option<i64>,
    pub(crate) effective_until_epoch: Option<i64>,
    pub(crate) rate_snapshot: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExtractedProbeUsage {
    prompt_tokens: i64,
    cached_input_tokens: i64,
    completion_tokens: i64,
    reasoning_tokens: i64,
    raw_usage: Value,
}

/// Determine whether the upstream protocol & model enforce a verifiable hard
/// upper bound on BOTH visible output and thinking/reasoning tokens, with a
/// verifiable token unit and budget-matching currency.
/// Returns `None` for models with mandatory/uncapped reasoning tokens, non-token
/// pricing, non-chat models, or currency mismatch.
pub(crate) fn verifiable_probe_hard_cap(
    adapter: &str,
    api_base: &str,
    upstream_model: &str,
    rates: &VerifiedProbeRates,
    budget_currency: &str,
) -> Option<ProbeHardCap> {
    if rates.unit != "token" {
        return None;
    }
    // A paid dispatch requires a matching single-run denomination. Free contracts are
    // currency-neutral because their exact upper bound is 0 nanos.
    let is_zero_cost = rates.request_fee() == 0
        && rates.prompt_rate_per_1m_nanos == 0
        && rates.completion_rate_per_1m_nanos == 0
        && rates.context_tiers.is_empty()
        && rates.cached_prompt_rate_per_1m_nanos.unwrap_or(0) == 0
        && rates.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"]
            .as_i64()
            .unwrap_or(0)
            == 0
        && rates.rate_snapshot["reasoning_completion_rate_per_1m_nanos"]
            .as_i64()
            .unwrap_or(0)
            == 0;
    if !is_zero_cost && rates.currency != budget_currency {
        return None;
    }
    if !matches!(rates.model_kind.as_str(), "generate_text" | "") {
        return None;
    }
    let lower = upstream_model
        .trim()
        .strip_prefix("models/")
        .unwrap_or(upstream_model.trim())
        .to_ascii_lowercase();

    // Pure non-chat / non-text-generation models must never be text-probed.
    for non_chat in [
        "embedding",
        "-tts",
        "lyria",
        "imagen",
        "veo-",
        "genie",
        "transcribe",
        "native-audio",
        "-live",
        "decision",
        "robotics",
    ] {
        if lower.contains(non_chat) {
            return None;
        }
    }

    // Multimodal chat-image models (e.g. gemini-2.5-flash-image, gemini-3.1-flash-lite-image,
    // gemini-nano-banana-3, openai/gpt-5.4-image-2) support bounded text-only recovery probes
    // when the request explicitly pins text-only output modality (`responseModalities: ["TEXT"]`
    // or `modalities: ["text"]`), preventing accidental image generation charges while avoiding
    // permanent isolation deadlocks.
    let is_chat_image = lower.contains("-image") || lower.contains("nano-banana");

    if (adapter == "openai" || adapter == "typesafe")
        && is_typesafe_endpoint(api_base, upstream_model)
    {
        // SystemOne fixed 2-sentence payload + explicitly free output (`completion == 0`).
        if rates.completion_rate_per_1m_nanos == 0 {
            return Some(ProbeHardCap {
                max_prompt_tokens: 64,
                max_output_tokens: 16,
                max_thinking_tokens: 0,
                gemini_disable_thinking: false,
                text_only_modality: false,
            });
        }
        return None;
    }

    match adapter {
        "openai"
            if public_rates::host(api_base) == "api.openai.com"
                && (native_reasoning(&lower) || is_chat_image) =>
        {
            // The chat completion limit covers visible and reasoning tokens together.
            Some(ProbeHardCap {
                max_prompt_tokens: 64,
                max_output_tokens: if is_chat_image || lower.starts_with("gpt-5.4") {
                    16
                } else {
                    96
                },
                max_thinking_tokens: 0,
                gemini_disable_thinking: false,
                text_only_modality: is_chat_image,
            })
        }
        "anthropic" => {
            // Anthropic extended thinking is opt-in and NOT enabled on probes -> hard `max_tokens: 8`.
            Some(ProbeHardCap {
                max_prompt_tokens: 64,
                max_output_tokens: 8,
                max_thinking_tokens: 0,
                gemini_disable_thinking: false,
                text_only_modality: false,
            })
        }
        "gemini" => {
            let native = public_rates::host(api_base) == "generativelanguage.googleapis.com";
            if is_chat_image {
                let max_output_tokens = if lower.starts_with("gemini-2.5-flash") {
                    16
                } else if native
                    && (lower.starts_with("gemini-3")
                        || lower.starts_with("gemini-4")
                        || lower.contains("nano-banana"))
                {
                    96
                } else {
                    return None;
                };
                return Some(ProbeHardCap {
                    max_prompt_tokens: 64,
                    max_output_tokens,
                    max_thinking_tokens: 0,
                    gemini_disable_thinking: false,
                    text_only_modality: true,
                });
            }
            let flash = lower.starts_with("gemini-2.5-flash") && !lower.contains("thinking");
            // The native output budget includes thought tokens. Thinking
            // controls tune generation but are never used as the spending limit.
            let max_output_tokens =
                if flash || lower.starts_with("gemini-2.0-") || lower.starts_with("gemini-1.5-") {
                    8
                } else if native && lower.starts_with("gemini-2.5-pro") {
                    160
                } else if native && (lower.starts_with("gemini-3") || lower.starts_with("gemini-4"))
                {
                    96
                } else {
                    return None;
                };
            Some(ProbeHardCap {
                max_prompt_tokens: 64,
                max_output_tokens,
                max_thinking_tokens: 0,
                gemini_disable_thinking: flash,
                text_only_modality: false,
            })
        }
        _ => {
            if is_chat_image {
                let max_output_tokens = if lower.contains("gemini-2.5-flash") {
                    16
                } else {
                    96
                };
                return Some(ProbeHardCap {
                    max_prompt_tokens: TEMPLATED_PROBE_INPUT_TOKENS,
                    max_output_tokens,
                    max_thinking_tokens: 0,
                    gemini_disable_thinking: false,
                    text_only_modality: true,
                });
            }
            // OpenAI-compatible endpoints: skip reasoning models whose reasoning tokens
            // are not strictly bounded by `max_tokens` across third-party gateways.
            let is_reasoning_model = lower.starts_with("o1")
                || lower.starts_with("o3")
                || lower.starts_with("o4")
                || lower.starts_with("gpt-5")
                || lower.contains("reasoner")
                || lower.contains("-r1")
                || lower.contains("thinking")
                || lower.contains("qwq");
            if is_reasoning_model && !is_zero_cost {
                return None;
            }
            Some(ProbeHardCap {
                max_prompt_tokens: TEMPLATED_PROBE_INPUT_TOKENS,
                max_output_tokens: if openrouter_qwen(adapter, api_base, &lower) {
                    32
                } else {
                    8
                },
                max_thinking_tokens: 0,
                gemini_disable_thinking: false,
                text_only_modality: false,
            })
        }
    }
}

impl VerifiedProbeRates {
    fn from_official_price_entry(entry: &Value) -> Option<Self> {
        let model_kind = entry
            .pointer("/source_rules/model_kind")
            .and_then(Value::as_str)
            .unwrap_or("generate_text")
            .to_owned();
        if model_kind != "generate_text" {
            return None;
        }
        let rates = entry.get("rates")?.as_array()?;
        let mut currency: Option<String> = None;
        let mut base_prompt: Option<i64> = None;
        let mut base_completion: Option<i64> = None;
        let mut base_cached: Option<i64> = None;
        let mut cache_write = None;
        let mut reasoning = None;
        let mut base_audio: Option<i64> = None;
        let mut base_cached_audio: Option<i64> = None;
        let mut over200k_prompt: Option<i64> = None;
        let mut over200k_completion: Option<i64> = None;
        let mut over200k_cached: Option<i64> = None;
        let mut over200k_audio: Option<i64> = None;
        let mut over200k_cached_audio: Option<i64> = None;
        let mut used_conservative_peak = false;

        for rate in rates {
            let meter = rate.get("meter").and_then(Value::as_str)?;
            let cond = rate.get("condition").and_then(Value::as_str);
            let unit = rate.get("unit").and_then(Value::as_str).unwrap_or("token");
            if unit != "token" && unit != "tokens" {
                continue;
            }
            // Only standard synchronous paid-tier rates (NEVER paid_batch, paid_flex,
            // paid_priority, paid_contributor, or free tier!).
            let is_base = matches!(
                cond,
                None | Some("paid_standard") | Some("paid_standard_le_200k") | Some("peak")
            );
            let is_over200k = cond == Some("paid_standard_over_200k");
            if !is_base && !is_over200k {
                continue;
            }
            if cond == Some("peak") {
                used_conservative_peak = true;
            }
            let cur = rate.get("currency").and_then(Value::as_str)?.trim();
            if cur.len() != 3 || !cur.bytes().all(|b| b.is_ascii_uppercase()) {
                return None;
            }
            if let Some(existing) = &currency {
                if existing != cur {
                    return None;
                }
            } else {
                currency = Some(cur.to_owned());
            }
            let per_units = rate
                .get("per_units")
                .and_then(Value::as_u64)
                .unwrap_or(1_000_000);
            let amount_str = rate.get("amount").and_then(Value::as_str)?;
            let nanos = decimal_amount_to_nanos_per_1m(amount_str, per_units)?;
            if nanos < 0 {
                return None;
            }
            match (is_over200k, meter) {
                (false, "input_tokens") => base_prompt = Some(nanos),
                (false, "output_tokens") => base_completion = Some(nanos),
                (false, "cached_input_tokens") => base_cached = Some(nanos),
                (false, "cache_write_input_tokens") => cache_write = Some(nanos),
                (false, "reasoning_output_tokens") => reasoning = Some(nanos),
                (false, "audio_input_tokens") => base_audio = Some(nanos),
                (false, "cached_audio_input_tokens") => base_cached_audio = Some(nanos),
                (true, "input_tokens") => over200k_prompt = Some(nanos),
                (true, "output_tokens") => over200k_completion = Some(nanos),
                (true, "cached_input_tokens") => over200k_cached = Some(nanos),
                (true, "audio_input_tokens") => over200k_audio = Some(nanos),
                (true, "cached_audio_input_tokens") => over200k_cached_audio = Some(nanos),
                _ => {}
            }
        }

        let currency = currency?;
        let prompt_rate_per_1m_nanos = base_prompt?;
        let completion_rate_per_1m_nanos = base_completion?;
        let mut context_tiers = Vec::new();
        if let (Some(p200), Some(c200)) = (over200k_prompt, over200k_completion) {
            context_tiers.push(niu_storage::ContextPriceTier {
                minimum_input_tokens: "200001".to_owned(),
                prompt_rate: p200.to_string(),
                completion_rate: c200.to_string(),
                cached_prompt_rate: over200k_cached.map(|v| v.to_string()),
                cache_write_prompt_rate: None,
                reasoning_completion_rate: None,
            });
        }
        let mut source_rules = entry
            .get("source_rules")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let effective_until_epoch = source_rules
            .get("next_rate_change_at")
            .and_then(Value::as_str)
            .and_then(parse_iso_utc_date_to_epoch);
        let image_video_shares_text = source_rules
            .get("image_video_shares_text_rate")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if used_conservative_peak && let Some(obj) = source_rules.as_object_mut() {
            obj.entry("holiday_calendar_absent_uses_peak_upper_bound".to_owned())
                .or_insert(json!(true));
        }
        let rate_snapshot = json!({
            "basis": "verified_official",
            "currency": currency,
            "prompt_rate_per_1m_nanos": prompt_rate_per_1m_nanos,
            "completion_rate_per_1m_nanos": completion_rate_per_1m_nanos,
            "cached_prompt_rate_per_1m_nanos": base_cached,
            "cache_write_prompt_rate_per_1m_nanos": cache_write,
            "reasoning_completion_rate_per_1m_nanos": reasoning,
            "context_tiers": context_tiers,
            "effective_until_epoch": effective_until_epoch,
            "modality_rates": {
                "audio_input_tokens": base_audio,
                "cached_audio_input_tokens": base_cached_audio,
                "over200k_audio_input_tokens": over200k_audio,
                "over200k_cached_audio_input_tokens": over200k_cached_audio,
                "image_video_shares_text_rate": image_video_shares_text,
            },
            "source_rules": source_rules,
            "unsupported_dimensions": entry.get("unsupported_dimensions").cloned().unwrap_or_else(|| json!([])),
        });
        Some(Self {
            currency,
            unit: "token".to_owned(),
            model_kind,
            prompt_rate_per_1m_nanos,
            completion_rate_per_1m_nanos,
            cached_prompt_rate_per_1m_nanos: base_cached,
            context_tiers,
            effective_from_epoch: None,
            effective_until_epoch,
            rate_snapshot,
        })
    }

    fn from_existing_contract(c: &niu_storage::ExistingVendorContractRate) -> Self {
        let rate_snapshot = json!({
            "basis": "verified_contract",
            "offer_id": c.offer_id,
            "purchase_request_fee_nanos": c.purchase_request_fee_nanos,
            "rate_revision": c.rate_revision,
            "cache_write_prompt_rate_per_1m_nanos":c.cache_write_rate,
            "reasoning_completion_rate_per_1m_nanos":c.reasoning_rate,
            "currency": c.currency,
            "prompt_rate_per_1m_nanos": c.prompt_rate_nanos,
            "completion_rate_per_1m_nanos": c.completion_rate_nanos,
            "cached_prompt_rate_per_1m_nanos": c.cached_prompt_rate_nanos,
            "context_tiers": c.context_tiers,
        });
        Self {
            currency: c.currency.clone(),
            unit: "token".to_owned(),
            model_kind: "generate_text".to_owned(),
            prompt_rate_per_1m_nanos: c.prompt_rate_nanos,
            completion_rate_per_1m_nanos: c.completion_rate_nanos,
            cached_prompt_rate_per_1m_nanos: c.cached_prompt_rate_nanos,
            context_tiers: c.context_tiers.clone(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            rate_snapshot,
        }
    }

    /// Build verified probe rates from an active approved `procurement_agreements`
    /// record (direct net per-1M rates, free allowance, or verified official-basis
    /// multiplier applied onto `official_base`).
    fn from_procurement_agreement(
        ag: &niu_storage::ResolvedProcurementAgreementRates,
        official_base: Option<&VerifiedProbeRates>,
    ) -> Option<Self> {
        if let (Some(p), Some(c)) = (ag.prompt_rate_per_1m_nanos, ag.completion_rate_per_1m_nanos) {
            let evidence = ag
                .terms
                .iter()
                .find(|t| t.metadata.get("settlement_quote").is_some());
            let context_tiers: Vec<niu_storage::ContextPriceTier> = match evidence {
                Some(term) => {
                    serde_json::from_value(term.metadata["settlement_tiers"].clone()).ok()?
                }
                None => vec![],
            };
            let mut rate_snapshot = json!({
                "basis": "verified_contract",
                "agreement_id": ag.agreement_id,
                "agreement_revision": ag.agreement_revision,
                "currency": ag.currency,
                "prompt_rate_per_1m_nanos": p,
                "completion_rate_per_1m_nanos": c,
                "cached_prompt_rate_per_1m_nanos": ag.cached_prompt_rate_per_1m_nanos,
                "cache_write_prompt_rate_per_1m_nanos":ag.direct_meter_rate("cache_write_tokens"),
                "reasoning_completion_rate_per_1m_nanos":ag.direct_meter_rate("reasoning_tokens"),
                "effective_from_epoch": ag.effective_from_epoch,
                "effective_until_epoch": ag.effective_until_epoch,
            });
            if let Some(term) = evidence {
                rate_snapshot["settlement_quote"] = term.metadata["settlement_quote"].clone();
                rate_snapshot["purchase_request_fee_nanos"] =
                    term.metadata["purchase_request_fee_nanos"].clone();
                rate_snapshot["context_tiers"] = json!(context_tiers);
            }
            return Some(Self {
                currency: ag.currency.clone(),
                unit: "token".to_owned(),
                model_kind: "generate_text".to_owned(),
                prompt_rate_per_1m_nanos: p,
                completion_rate_per_1m_nanos: c,
                cached_prompt_rate_per_1m_nanos: ag.cached_prompt_rate_per_1m_nanos,
                context_tiers,
                effective_from_epoch: ag.effective_from_epoch,
                effective_until_epoch: ag.effective_until_epoch,
                rate_snapshot,
            });
        }
        // Official-basis multiplier agreement requires a verified official base in the same currency.
        let base = official_base?;
        if ag.basis_kind != "official_list" || base.currency != ag.currency {
            return None;
        }
        let mult_for = |dim: &str| -> (i64, i64) {
            for t in &ag.terms {
                if t.term_kind == "dimension_override"
                    && t.applies_to_dimension.as_deref() == Some(dim)
                    && let (Some(n), Some(d)) = (t.multiplier_num, t.multiplier_den)
                    && d > 0
                {
                    return (n, d);
                }
            }
            for t in &ag.terms {
                if matches!(
                    t.term_kind.as_str(),
                    "multiplier" | "free_allowance" | "tiered_cap"
                ) && t.applies_to_dimension.is_none()
                    && let (Some(n), Some(d)) = (t.multiplier_num, t.multiplier_den)
                    && d > 0
                {
                    return (n, d);
                }
            }
            (10_000, 10_000)
        };
        let (pn, pd) = mult_for("input_tokens");
        let (cn, cd) = mult_for("output_tokens");
        let (kn, kd) = mult_for("cached_input_tokens");
        let p = niu_storage::apply_exact_rational_nanos(base.prompt_rate_per_1m_nanos, pn, pd)?;
        let c = niu_storage::apply_exact_rational_nanos(base.completion_rate_per_1m_nanos, cn, cd)?;
        let k = base
            .cached_prompt_rate_per_1m_nanos
            .and_then(|v| niu_storage::apply_exact_rational_nanos(v, kn, kd));
        let eff_until = match (ag.effective_until_epoch, base.effective_until_epoch) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let mut tiers = base.context_tiers.clone();
        let scale = |rate: &str, (n, d): (i64, i64)| {
            niu_storage::apply_exact_rational_nanos(rate.parse().ok()?, n, d).map(|v| v.to_string())
        };
        for tier in &mut tiers {
            tier.prompt_rate = scale(&tier.prompt_rate, (pn, pd))?;
            tier.completion_rate = scale(&tier.completion_rate, (cn, cd))?;
            for (slot, factor) in [
                (&mut tier.cached_prompt_rate, (kn, kd)),
                (
                    &mut tier.cache_write_prompt_rate,
                    mult_for("cache_write_tokens"),
                ),
                (
                    &mut tier.reasoning_completion_rate,
                    mult_for("reasoning_tokens"),
                ),
            ] {
                if let Some(value) = slot {
                    *value = scale(value, factor)?;
                }
            }
        }
        let mut snap = base.rate_snapshot.clone();
        snap["context_tiers"] = json!(tiers);
        for (field, meter) in [
            ("cache_write_prompt_rate_per_1m_nanos", "cache_write_tokens"),
            ("reasoning_completion_rate_per_1m_nanos", "reasoning_tokens"),
        ] {
            if let Some(rate) = snap[field].as_i64() {
                let (n, d) = mult_for(meter);
                snap[field] = json!(niu_storage::apply_exact_rational_nanos(rate, n, d)?);
            }
        }
        if let Some(obj) = snap.as_object_mut() {
            obj.insert("basis".to_owned(), json!("verified_contract"));
            obj.insert("agreement_id".to_owned(), json!(ag.agreement_id));
            obj.insert(
                "agreement_revision".to_owned(),
                json!(ag.agreement_revision),
            );
            obj.insert("prompt_rate_per_1m_nanos".to_owned(), json!(p));
            obj.insert("completion_rate_per_1m_nanos".to_owned(), json!(c));
            obj.insert("cached_prompt_rate_per_1m_nanos".to_owned(), json!(k));
            obj.insert("effective_until_epoch".to_owned(), json!(eff_until));
        }
        Some(Self {
            currency: ag.currency.clone(),
            unit: base.unit.clone(),
            model_kind: base.model_kind.clone(),
            prompt_rate_per_1m_nanos: p,
            completion_rate_per_1m_nanos: c,
            cached_prompt_rate_per_1m_nanos: k,
            context_tiers: tiers,
            effective_from_epoch: ag.effective_from_epoch,
            effective_until_epoch: eff_until,
            rate_snapshot: snap,
        })
    }

    pub(crate) fn from_verified_protocol_pricing(
        pricing: &niu_storage::VerifiedProtocolProbePricing,
    ) -> Self {
        Self {
            currency: pricing.currency.clone(),
            unit: "token".to_owned(),
            model_kind: "generate_text".to_owned(),
            prompt_rate_per_1m_nanos: pricing.prompt_rate,
            completion_rate_per_1m_nanos: pricing.completion_rate,
            cached_prompt_rate_per_1m_nanos: pricing.cached_prompt_rate,
            context_tiers: pricing.context_tiers.clone(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            rate_snapshot: json!({
                "source": pricing.source,
                "context_tiers":pricing.context_tiers,
                "offer_revision":pricing.offer_revision,
                "purchase_request_fee_nanos":pricing.purchase_request_fee_nanos,
                "currency": pricing.currency,
                "prompt_rate": pricing.prompt_rate,
                "completion_rate": pricing.completion_rate,
                "cached_prompt_rate": pricing.cached_prompt_rate,
                "cache_write_prompt_rate_per_1m_nanos": pricing.cache_write_prompt_rate,
                "reasoning_completion_rate_per_1m_nanos": pricing.reasoning_completion_rate,
            }),
        }
    }

    fn request_fee(&self) -> i64 {
        self.rate_snapshot["purchase_request_fee_nanos"]
            .as_i64()
            .unwrap_or_default()
    }

    pub(super) fn probe_snapshot(&self, cap: &ProbeHardCap) -> Value {
        let mut snapshot = self.rate_snapshot.clone();
        snapshot["bound_input_tokens"] = json!(cap.max_prompt_tokens);
        snapshot["bound_output_tokens"] = json!(cap.max_output_tokens);
        snapshot["bound_thinking_tokens"] = json!(cap.max_thinking_tokens);
        snapshot
    }

    /// Cost of the reserved token envelope at the highest applicable rates.
    pub(crate) fn conservative_probe_bound_nanos(&self, cap: &ProbeHardCap) -> Option<i64> {
        let mut max_prompt = self
            .prompt_rate_per_1m_nanos
            .max(self.cached_prompt_rate_per_1m_nanos.unwrap_or(0))
            .max(
                self.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"]
                    .as_i64()
                    .unwrap_or(0),
            );
        let mut max_completion = self.completion_rate_per_1m_nanos.max(
            self.rate_snapshot["reasoning_completion_rate_per_1m_nanos"]
                .as_i64()
                .unwrap_or(0),
        );
        for tier in &self.context_tiers {
            if tier.minimum_input_tokens.parse::<i64>().ok()? > cap.max_prompt_tokens {
                continue;
            }
            let parsed = tier.rates().ok()?;
            max_prompt = max_prompt
                .max(parsed.ordinary.prompt)
                .max(parsed.cached_prompt.unwrap_or(0))
                .max(parsed.cache_write_prompt.unwrap_or(0));
            max_completion = max_completion
                .max(parsed.ordinary.completion)
                .max(parsed.reasoning_completion.unwrap_or(0));
        }
        let total_output_bound = cap.max_output_tokens.checked_add(cap.max_thinking_tokens)?;
        let num = i128::from(cap.max_prompt_tokens)
            .checked_mul(i128::from(max_prompt))?
            .checked_add(i128::from(total_output_bound).checked_mul(i128::from(max_completion))?)?;
        let bound = num.checked_add(999_999)? / 1_000_000;
        i64::try_from(bound).ok()?.checked_add(self.request_fee())
    }

    /// Exact actual post-usage probe cost in currency nanounits computed from
    /// provider-reported token usage and verified applicable rates.
    pub(super) fn protocol_cost(
        &self,
        prompt_tokens: i64,
        completion_tokens: i64,
        cached_input_tokens: i64,
        reasoning_tokens: i64,
        raw_usage: &Value,
    ) -> Option<i64> {
        self.actual_cost_nanos(&ExtractedProbeUsage {
            prompt_tokens,
            completion_tokens,
            cached_input_tokens,
            reasoning_tokens,
            raw_usage: raw_usage.clone(),
        })
    }

    fn actual_cost_nanos(&self, usage: &ExtractedProbeUsage) -> Option<i64> {
        if usage.prompt_tokens < 0
            || usage.cached_input_tokens < 0
            || usage.completion_tokens < 0
            || usage.cached_input_tokens > usage.prompt_tokens
        {
            return None;
        }
        let tier =
            niu_storage::select_context_tier(&self.context_tiers, usage.prompt_tokens).ok()?;
        let (prompt, completion, cached, written, reasoning) = match tier {
            Some(t) => (
                t.ordinary.prompt,
                t.ordinary.completion,
                t.cached_prompt,
                t.cache_write_prompt,
                t.reasoning_completion,
            ),
            None => (
                self.prompt_rate_per_1m_nanos,
                self.completion_rate_per_1m_nanos,
                self.cached_prompt_rate_per_1m_nanos,
                self.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"].as_i64(),
                self.rate_snapshot["reasoning_completion_rate_per_1m_nanos"].as_i64(),
            ),
        };
        let writes = [
            "/cache_creation_input_tokens",
            "/cacheWriteTokenCount",
            "/prompt_tokens_details/cache_write_tokens",
        ]
        .iter()
        .find_map(|path| usage.raw_usage.pointer(path).filter(|v| !v.is_null()))
        .map_or(Some(0), Value::as_i64)?;
        let standard_input = usage
            .prompt_tokens
            .checked_sub(usage.cached_input_tokens)?
            .checked_sub(writes)?;
        let standard_output = usage
            .completion_tokens
            .checked_sub(usage.reasoning_tokens)?;
        let num = [
            (standard_input, prompt),
            (standard_output, completion),
            (usage.cached_input_tokens, cached.unwrap_or(prompt)),
            (writes, written.unwrap_or(prompt)),
            (usage.reasoning_tokens, reasoning.unwrap_or(completion)),
        ]
        .into_iter()
        .try_fold(0_i128, |sum, (tokens, rate)| {
            if tokens < 0 || rate < 0 {
                return None;
            }
            sum.checked_add(i128::from(tokens) * i128::from(rate))
        })?;
        let nanos = num.checked_add(999_999)? / 1_000_000;
        i64::try_from(nanos).ok()?.checked_add(self.request_fee())
    }
}

// A successful answer only qualifies a rate schedule when its required
// usage subsets are observable by the billing parser. Absent is not zero.
fn missing_price_meters(
    adapter: &str,
    usage: &Value,
    rates: &VerifiedProbeRates,
) -> Vec<&'static str> {
    let (read, write, reasoning) = match adapter {
        "anthropic" => (
            usage["cache_read_input_tokens"].as_u64().is_some(),
            usage["cache_creation_input_tokens"].as_u64().is_some(),
            false,
        ),
        "gemini" => (
            usage["cachedContentTokenCount"].as_u64().is_some(),
            usage["cacheWriteTokenCount"].as_u64().is_some(),
            usage["thoughtsTokenCount"].as_u64().is_some(),
        ),
        _ => {
            let reported = usage["prompt_tokens"]
                .as_u64()
                .zip(usage["completion_tokens"].as_u64())
                .and_then(|totals| {
                    niu_storage::RequestTokenCategories::from_openai_usage(usage, totals)
                });
            (
                usage["prompt_cache_hit_tokens"].as_u64().is_some()
                    || reported.is_some_and(|v| v.cached_input_tokens.is_some()),
                reported.is_some_and(|v| v.cache_write_input_tokens.is_some()),
                reported.is_some_and(|v| v.reasoning_output_tokens.is_some()),
            )
        }
    };
    // These short text probes never request cache creation or a cached
    // context. Omitted optional counters are not evidence of an unsupported
    // operation. Keep the raw usage intact; never infer data for customer calls.
    let short = |key: &str| usage[key].as_u64().is_some_and(|n| (1..=64).contains(&n));
    let optional = |key: &str| usage.get(key).is_none();
    let omitted_read = match adapter {
        "gemini" => short("promptTokenCount") && optional("cachedContentTokenCount"),
        "anthropic" => short("input_tokens") && optional("cache_read_input_tokens"),
        _ => {
            short("prompt_tokens")
                && optional("prompt_cache_hit_tokens")
                && usage
                    .get("prompt_tokens_details")
                    .is_none_or(|v| v.is_object() && v.get("cached_tokens").is_none())
        }
    };
    let omitted_write = match adapter {
        "anthropic" => short("input_tokens") && optional("cache_creation_input_tokens"),
        "gemini" => short("promptTokenCount") && optional("cacheWriteTokenCount"),
        _ => {
            short("prompt_tokens")
                && usage
                    .get("prompt_tokens_details")
                    .is_none_or(|v| v.is_object() && v.get("cache_write_tokens").is_none())
        }
    };
    let mut missing = Vec::new();
    if !read
        && !omitted_read
        && (rates.cached_prompt_rate_per_1m_nanos.is_some()
            || rates
                .context_tiers
                .iter()
                .any(|t| t.cached_prompt_rate.is_some()))
    {
        missing.push("cached_prompt_rate");
    }
    if !write
        && !omitted_write
        && (rates.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"].is_i64()
            || rates
                .context_tiers
                .iter()
                .any(|t| t.cache_write_prompt_rate.is_some()))
    {
        missing.push("cache_write_prompt_rate");
    }
    if !reasoning
        && (rates.rate_snapshot["reasoning_completion_rate_per_1m_nanos"].is_i64()
            || rates
                .context_tiers
                .iter()
                .any(|t| t.reasoning_completion_rate.is_some()))
    {
        missing.push("reasoning_completion_rate");
    }
    missing
}

fn extract_probe_usage(adapter: &str, parsed: &Value) -> Option<ExtractedProbeUsage> {
    let counter = |v: Option<&Value>| v.map_or(Some(0), Value::as_i64).filter(|n| *n >= 0);
    match adapter {
        "gemini" => {
            let meta = parsed.get("usageMetadata")?.as_object()?;
            let prompt = meta.get("promptTokenCount")?.as_i64()?;
            let cached = counter(meta.get("cachedContentTokenCount"))?;
            let candidates = counter(meta.get("candidatesTokenCount"))?;
            let thoughts = counter(meta.get("thoughtsTokenCount"))?;
            if meta.get("candidatesTokenCount").is_none()
                && meta.get("thoughtsTokenCount").is_none()
                && meta.get("totalTokenCount").is_none()
            {
                return None;
            }
            let completion = candidates.checked_add(thoughts)?;
            if prompt < 0 || cached < 0 || completion < 0 || cached > prompt {
                return None;
            }
            Some(ExtractedProbeUsage {
                prompt_tokens: prompt,
                cached_input_tokens: cached,
                completion_tokens: completion,
                reasoning_tokens: thoughts,
                raw_usage: Value::Object(meta.clone()),
            })
        }
        "anthropic" => {
            let usage = parsed.get("usage")?.as_object()?;
            let input = usage.get("input_tokens")?.as_i64()?;
            let cache_read = counter(usage.get("cache_read_input_tokens"))?;
            let cache_write = counter(usage.get("cache_creation_input_tokens"))?;
            let output = usage.get("output_tokens")?.as_i64()?;
            let total_prompt = input.checked_add(cache_read)?.checked_add(cache_write)?;
            if input < 0 || cache_read < 0 || cache_write < 0 || output < 0 {
                return None;
            }
            Some(ExtractedProbeUsage {
                prompt_tokens: total_prompt,
                cached_input_tokens: cache_read,
                completion_tokens: output,
                reasoning_tokens: 0,
                raw_usage: Value::Object(usage.clone()),
            })
        }
        _ => {
            let usage = parsed.get("usage")?.as_object()?;
            let prompt = usage.get("prompt_tokens")?.as_i64()?;
            let completion = usage.get("completion_tokens")?.as_i64()?;
            let nested = |name: &str, key: &str| match usage.get(name) {
                None => Some(0),
                Some(v) => counter(v.as_object()?.get(key)),
            };
            let cached = if usage.get("prompt_cache_hit_tokens").is_some() {
                counter(usage.get("prompt_cache_hit_tokens"))?
            } else {
                nested("prompt_tokens_details", "cached_tokens")?
            };
            let reasoning = nested("completion_tokens_details", "reasoning_tokens")?;
            if prompt < 0 || completion < 0 || cached < 0 || cached > prompt || reasoning < 0 {
                return None;
            }
            Some(ExtractedProbeUsage {
                prompt_tokens: prompt,
                cached_input_tokens: cached,
                completion_tokens: completion,
                reasoning_tokens: reasoning,
                raw_usage: Value::Object(usage.clone()),
            })
        }
    }
}

pub(super) fn visible_text(part: &Value) -> bool {
    part.get("thought").and_then(Value::as_bool) != Some(true)
        && !matches!(
            part["type"].as_str(),
            Some("thinking" | "reasoning" | "thinking_delta")
        )
        && part
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
}

fn non_empty_reasoning_value(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(items)) => items.iter().any(|item| match item {
            Value::String(s) => !s.trim().is_empty(),
            Value::Object(map) => ["text", "summary", "reasoning", "thinking"]
                .iter()
                .any(|k| {
                    map.get(*k)
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty())
                }),
            _ => false,
        }),
        _ => false,
    }
}

/// Verify that a 2xx probe response actually returned non-empty protocol-specific
/// generation output (visible text, tool calls, or reasoning tokens emitted by
/// reasoning models under tight probe token caps). Empty candidates/choices/parts
/// never verify.
fn has_valid_method_evidence(adapter: &str, parsed: &Value) -> bool {
    match adapter {
        "gemini" => parsed
            .get("candidates")
            .and_then(Value::as_array)
            .is_some_and(|cands| {
                cands.iter().any(|cand| {
                    cand.pointer("/content/parts")
                        .and_then(Value::as_array)
                        .is_some_and(|parts| {
                            parts.iter().any(|part| {
                                visible_text(part)
                                    || (part.get("thought").and_then(Value::as_bool) == Some(true)
                                        && part
                                            .get("text")
                                            .and_then(Value::as_str)
                                            .is_some_and(|text| !text.trim().is_empty()))
                                    || part.get("functionCall").is_some_and(Value::is_object)
                            })
                        })
                })
            }),
        "anthropic" => parsed
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|b| {
                    visible_text(b)
                        || (b.get("type").and_then(Value::as_str) == Some("thinking")
                            && b.get("thinking")
                                .and_then(Value::as_str)
                                .is_some_and(|s| !s.trim().is_empty()))
                        || b.get("type").and_then(Value::as_str) == Some("tool_use")
                })
            }),
        _ => parsed
            .get("choices")
            .and_then(Value::as_array)
            .is_some_and(|choices| {
                choices.iter().any(|ch| {
                    let msg = ch.get("message");
                    let has_text = msg
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.trim().is_empty());
                    let has_parts = msg
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_array)
                        .is_some_and(|arr| arr.iter().any(visible_text));
                    let has_tools = msg
                        .and_then(|m| m.get("tool_calls"))
                        .and_then(Value::as_array)
                        .is_some_and(|arr| !arr.is_empty());
                    let has_reasoning = msg.is_some_and(|m| {
                        non_empty_reasoning_value(m.get("reasoning"))
                            || non_empty_reasoning_value(m.get("reasoning_content"))
                            || non_empty_reasoning_value(m.get("reasoning_details"))
                    });
                    has_text || has_parts || has_tools || has_reasoning
                })
            }),
    }
}

// A model response may resolve a floating name to a revision. This rule never
// participates in price lookup or alias assignment.
fn snapshot_suffix(s: &str) -> bool {
    if s.len() == 3 {
        return s.bytes().all(|b| b.is_ascii_digit());
    }
    let date = match s.len() {
        8 if s.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..])
        }
        10 if s.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        }) =>
        {
            s.to_owned()
        }
        _ => return false,
    };
    parse_iso_utc_date_to_epoch(&date).is_some()
}

/// A pinned ID must match exactly. Do not accept a different model variant.
pub(super) fn response_model_matches_probed(
    upstream_model: &str,
    response_model: Option<&str>,
) -> bool {
    let Some(reported_raw) = response_model.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let expected = upstream_model
        .trim()
        .strip_prefix("models/")
        .unwrap_or(upstream_model.trim())
        .to_ascii_lowercase();
    let reported = reported_raw
        .strip_prefix("models/")
        .unwrap_or(reported_raw)
        .to_ascii_lowercase();
    if expected.is_empty() {
        return false;
    }
    if reported == expected {
        return true;
    }
    let pinned = expected
        .match_indices('-')
        .any(|(i, _)| snapshot_suffix(&expected[i + 1..]));
    !pinned
        && reported
            .strip_prefix(&expected)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(snapshot_suffix)
}

pub(crate) struct ProbeOutcome {
    pub(crate) ledger_state: &'static str,
    pub(crate) readiness_status: &'static str,
    pub(crate) response_model: Option<String>,
    pub(crate) usage: Option<Value>,
    pub(crate) http_status: Option<i32>,
    pub(crate) retry_after_seconds: Option<u32>,
    pub(crate) regional_rejection: bool,
    pub(crate) actual_cost_nanos: Option<i64>,
    pub(crate) prompt_tokens: Option<i64>,
    pub(crate) cached_input_tokens: Option<i64>,
    pub(crate) completion_tokens: Option<i64>,
    pub(crate) reasoning_tokens: Option<i64>,
}

/// Pure, strictly-checked evaluator for HTTP 2xx probe bodies:
/// - Unparseable JSON or missing provider-reported usage -> `dispatched_uncertain` / `uncertain`
///   (`actual_cost_nanos: None`, keeps conservative reserve, NEVER verified, NEVER retried).
/// - Valid JSON + valid usage but empty content, missing method evidence, or mismatched
///   response model version -> `confirmed_unverified` / `capability_unconfirmed`
///   (`actual_cost_nanos: Some(actual)`, platform cost settled, NEVER verified, NEVER retried).
/// - Valid JSON + valid usage + non-empty protocol method evidence + matching model version
///   -> `confirmed_verified` / `verified` (`actual_cost_nanos: Some(actual)`).
pub(crate) fn evaluate_probe_2xx_response(
    adapter: &str,
    upstream_model: &str,
    status_code: u16,
    body_bytes: Option<&[u8]>,
    rates: &VerifiedProbeRates,
) -> ProbeOutcome {
    let Some(bytes) = body_bytes else {
        return ProbeOutcome {
            ledger_state: "dispatched_uncertain",
            readiness_status: "uncertain",
            response_model: None,
            usage: None,
            http_status: Some(i32::from(status_code)),
            retry_after_seconds: None,
            regional_rejection: false,
            actual_cost_nanos: None,
            prompt_tokens: None,
            cached_input_tokens: None,
            completion_tokens: None,
            reasoning_tokens: None,
        };
    };
    let Ok(parsed) = serde_json::from_slice::<Value>(bytes) else {
        return ProbeOutcome {
            ledger_state: "dispatched_uncertain",
            readiness_status: "uncertain",
            response_model: None,
            usage: None,
            http_status: Some(i32::from(status_code)),
            retry_after_seconds: None,
            regional_rejection: false,
            actual_cost_nanos: None,
            prompt_tokens: None,
            cached_input_tokens: None,
            completion_tokens: None,
            reasoning_tokens: None,
        };
    };
    let response_model = parsed
        .get("modelVersion")
        .or_else(|| parsed.get("model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let Some(usage) = extract_probe_usage(adapter, &parsed) else {
        return ProbeOutcome {
            ledger_state: "dispatched_uncertain",
            readiness_status: "uncertain",
            response_model,
            usage: None,
            http_status: Some(i32::from(status_code)),
            retry_after_seconds: None,
            regional_rejection: false,
            actual_cost_nanos: None,
            prompt_tokens: None,
            cached_input_tokens: None,
            completion_tokens: None,
            reasoning_tokens: None,
        };
    };
    let Some(actual_cost) = rates.actual_cost_nanos(&usage) else {
        return ProbeOutcome {
            ledger_state: "dispatched_uncertain",
            readiness_status: "uncertain",
            response_model,
            usage: Some(usage.raw_usage),
            http_status: Some(i32::from(status_code)),
            retry_after_seconds: None,
            regional_rejection: false,
            actual_cost_nanos: None,
            prompt_tokens: Some(usage.prompt_tokens),
            cached_input_tokens: Some(usage.cached_input_tokens),
            completion_tokens: Some(usage.completion_tokens),
            reasoning_tokens: Some(usage.reasoning_tokens),
        };
    };

    let method_ok = has_valid_method_evidence(adapter, &parsed);
    let version_ok = response_model_matches_probed(upstream_model, response_model.as_deref());
    let (ledger_state, readiness_status) = if method_ok && version_ok {
        ("confirmed_verified", "verified")
    } else {
        ("confirmed_unverified", "capability_unconfirmed")
    };

    ProbeOutcome {
        ledger_state,
        readiness_status,
        response_model,
        usage: Some(usage.raw_usage),
        http_status: Some(i32::from(status_code)),
        retry_after_seconds: None,
        regional_rejection: false,
        actual_cost_nanos: Some(actual_cost),
        prompt_tokens: Some(usage.prompt_tokens),
        cached_input_tokens: Some(usage.cached_input_tokens),
        completion_tokens: Some(usage.completion_tokens),
        reasoning_tokens: Some(usage.reasoning_tokens),
    }
}

fn is_typesafe_endpoint(api_base: &str, upstream_model: &str) -> bool {
    let base = api_base.to_ascii_lowercase();
    base.contains("typesafe.ai") || upstream_model.to_ascii_lowercase().starts_with("jev-")
}

fn build_systemone_probe_payload(upstream_model: &str) -> Value {
    json!({
        "model": upstream_model,
        "state": "Niu readiness check",
        "questions": {
            "is_ok": {
                "type": "noul",
                "instructions": "Is the state non-empty?"
            }
        }
    })
}

fn qwen3(model: &str) -> bool {
    model
        .rsplit('/')
        .next()
        .is_some_and(|name| name.to_ascii_lowercase().starts_with("qwen3"))
}

pub(super) fn probe_instruction(model: &str) -> &'static str {
    if qwen3(model) {
        "Reply with OK. /no_think"
    } else {
        "Reply with OK."
    }
}

pub(super) fn openrouter_qwen(adapter: &str, api_base: &str, model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    qwen3(&lower)
        && !lower.contains("thinking")
        && !lower.contains("instruct")
        && !lower.contains("coder")
        && (adapter == "openrouter" || public_rates::host(api_base) == "openrouter.ai")
}

fn chat_probe_body(adapter: &str, api_base: &str, model: &str, cap: &ProbeHardCap) -> Value {
    let disable_reasoning = !cap.text_only_modality && openrouter_qwen(adapter, api_base, model);
    let prompt = probe_instruction(model);
    let mut body = json!({
        "model": model,
        "max_tokens": cap.max_output_tokens,
        "messages": [{"role": "user", "content": prompt}]
    });
    if cap.text_only_modality {
        body["modalities"] = json!(["text"]);
    } else if disable_reasoning {
        // Some endpoints honor only the template suffix, others only the API field.
        // Neither is the spending limit. Keep the explicit output cap as well.
        body["reasoning"] = json!({"enabled": false});
    }
    body
}

impl ProbeHardCap {
    pub(super) fn covers(
        &self,
        prompt: Option<i64>,
        completion: Option<i64>,
        actual: Option<i64>,
        reserved: i64,
    ) -> bool {
        prompt.is_some_and(|n| (0..=self.max_prompt_tokens).contains(&n))
            && completion.is_some_and(|n| {
                (0..=self
                    .max_output_tokens
                    .saturating_add(self.max_thinking_tokens))
                    .contains(&n)
            })
            && actual.is_some_and(|n| (0..=reserved).contains(&n))
    }

    fn check_evidence(&self, mut result: ProbeOutcome, rates: &VerifiedProbeRates) -> ProbeOutcome {
        // An upstream overrun is a real expense, but cannot authorize a route.
        if result.ledger_state == "confirmed_verified"
            && !rates
                .conservative_probe_bound_nanos(self)
                .is_some_and(|bound| {
                    self.covers(
                        result.prompt_tokens,
                        result.completion_tokens,
                        result.actual_cost_nanos,
                        bound,
                    )
                })
        {
            result.ledger_state = "confirmed_unverified";
            result.readiness_status = "capability_unconfirmed";
        }
        result
    }
}

/// Probe responses are internal evidence. Never buffer an unbounded body to
/// check its size after the fact. A partial response cannot settle the reserve.
pub(super) async fn read_probe_body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    const MAX_BYTES: usize = 256 * 1024;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_single_bounded_probe(
    state: &AppState,
    expense_id: Uuid,
    adapter: &str,
    api_base: &str,
    api_key: &str,
    upstream_model: &str,
    rates: &VerifiedProbeRates,
    cap: &ProbeHardCap,
) -> ProbeOutcome {
    let base = api_base.trim_end_matches('/');
    let systemone = (adapter == "openai" || adapter == "typesafe")
        && is_typesafe_endpoint(api_base, upstream_model);
    let endpoint = if systemone {
        format!("{base}/systemone")
    } else {
        match adapter {
            "anthropic" => format!("{base}/messages"),
            "gemini" => format!("{base}/models/{upstream_model}:generateContent"),
            _ => format!("{base}/chat/completions"),
        }
    };
    let Ok(client) =
        crate::upstream::configured_client_for_endpoint(state, &endpoint, Duration::from_secs(12))
            .await
    else {
        return ProbeOutcome {
            ledger_state: "confirmed_not_executed",
            readiness_status: "failed_other",
            response_model: None,
            usage: None,
            http_status: None,
            retry_after_seconds: None,
            regional_rejection: false,
            actual_cost_nanos: Some(0),
            prompt_tokens: None,
            cached_input_tokens: None,
            completion_tokens: None,
            reasoning_tokens: None,
        };
    };
    let req = if systemone {
        client
            .post(&endpoint)
            .bearer_auth(api_key)
            .json(&build_systemone_probe_payload(upstream_model))
    } else {
        match adapter {
            "anthropic" => client
                .post(&endpoint)
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": upstream_model,
                    "max_tokens": cap.max_output_tokens,
                    "messages": [{"role": "user", "content": "Reply with OK."}]
                })),
            "gemini" => {
                let mut gen_cfg = json!({
                    "candidateCount":1, "maxOutputTokens": cap.max_output_tokens
                });
                if cap.text_only_modality {
                    gen_cfg["responseModalities"] = json!(["TEXT"]);
                } else if cap.gemini_disable_thinking {
                    gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
                } else if cap.max_output_tokens > 8 {
                    gen_cfg["thinkingConfig"] = if upstream_model.contains("2.5-pro") {
                        json!({"thinkingBudget":128})
                    } else {
                        json!({"thinkingLevel":"LOW"})
                    };
                }
                client
                    .post(&endpoint)
                    .header("x-goog-api-key", api_key)
                    .json(&json!({
                        "contents": [{"role": "user", "parts": [{"text": "Reply with OK."}]}],
                        "generationConfig": gen_cfg
                    }))
            }
            "openai"
                if public_rates::host(api_base) == "api.openai.com"
                    && (native_reasoning(&upstream_model.to_ascii_lowercase())
                        || cap.text_only_modality) =>
            {
                let mut body = json!({
                    "model": upstream_model,
                    "max_completion_tokens": cap.max_output_tokens,
                    "messages": [{"role": "user", "content": "Reply with OK."}]
                });
                if cap.text_only_modality {
                    body["modalities"] = json!(["text"]);
                } else {
                    body["reasoning_effort"] = json!(if upstream_model.starts_with("gpt-5.4") {
                        "none"
                    } else {
                        "low"
                    });
                }
                client.post(&endpoint).bearer_auth(api_key).json(&body)
            }
            _ => client
                .post(&endpoint)
                .bearer_auth(api_key)
                .json(&chat_probe_body(adapter, api_base, upstream_model, cap)),
        }
    };
    let resp = match req
        .header("X-Client-Request-Id", expense_id.to_string())
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            // Connection-refused never executed; post-send timeout stays dispatched_uncertain
            // with actual_cost_nanos = None (reconciliation_required, never blindly retried).
            let is_connect = err.is_connect();
            return ProbeOutcome {
                ledger_state: if is_connect {
                    "confirmed_not_executed"
                } else {
                    "dispatched_uncertain"
                },
                readiness_status: if err.is_timeout() {
                    "failed_timeout"
                } else if is_connect {
                    "failed_other"
                } else {
                    "uncertain"
                },
                response_model: None,
                usage: None,
                http_status: None,
                retry_after_seconds: None,
                regional_rejection: false,
                actual_cost_nanos: if is_connect { Some(0) } else { None },
                prompt_tokens: None,
                cached_input_tokens: None,
                completion_tokens: None,
                reasoning_tokens: None,
            };
        }
    };
    let resp_status = resp.status();
    let status_code = resp_status.as_u16();
    if !resp_status.is_success() {
        let retry_after_seconds = crate::web::parse_retry_after_seconds(resp.headers());
        let err_body = crate::provider_rejections::bounded_body(resp).await;
        let regional_rejection = crate::web::is_regional_rejection(resp_status, &err_body);
        let deterministic_unexecuted = matches!(
            status_code,
            400 | 401 | 402 | 403 | 404 | 405 | 422 | 429 | 451 | 502 | 503 | 529
        );
        let readiness_status = if regional_rejection {
            "failed_region_451"
        } else {
            match status_code {
                401 | 403 => "failed_auth",
                451 => "failed_region_451",
                429 => "failed_quota",
                408 | 504 => "failed_timeout",
                _ => "failed_other",
            }
        };
        return ProbeOutcome {
            ledger_state: if deterministic_unexecuted {
                "confirmed_not_executed"
            } else {
                "dispatched_uncertain"
            },
            readiness_status,
            response_model: None,
            usage: None,
            http_status: Some(i32::from(status_code)),
            retry_after_seconds,
            regional_rejection,
            actual_cost_nanos: if deterministic_unexecuted {
                Some(0)
            } else {
                None
            },
            prompt_tokens: None,
            cached_input_tokens: None,
            completion_tokens: None,
            reasoning_tokens: None,
        };
    }
    let body_bytes = read_probe_body(resp).await;
    let outcome = if systemone {
        let parsed = body_bytes
            .as_deref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok());
        let Some(parsed) = parsed else {
            return ProbeOutcome {
                ledger_state: "dispatched_uncertain",
                readiness_status: "uncertain",
                response_model: None,
                usage: None,
                http_status: Some(i32::from(status_code)),
                retry_after_seconds: None,
                regional_rejection: false,
                actual_cost_nanos: None,
                prompt_tokens: None,
                cached_input_tokens: None,
                completion_tokens: None,
                reasoning_tokens: None,
            };
        };
        match crate::providers::adapters::typesafe::verify_systemone_response(
            status_code,
            &parsed,
            &[("is_ok", "noul")],
        ) {
            crate::providers::adapters::typesafe::SystemOneProbeVerdict::Verified {
                response_model,
                prompt_tokens,
                completion_tokens,
            } => {
                let usage = ExtractedProbeUsage {
                    prompt_tokens,
                    cached_input_tokens: 0,
                    completion_tokens,
                    reasoning_tokens: 0,
                    raw_usage: parsed.get("usage").cloned().unwrap_or_else(|| json!({})),
                };
                let actual = rates.actual_cost_nanos(&usage);
                let version_ok =
                    response_model_matches_probed(upstream_model, Some(&response_model));
                ProbeOutcome {
                    ledger_state: if actual.is_none() {
                        "dispatched_uncertain"
                    } else if version_ok {
                        "confirmed_verified"
                    } else {
                        "confirmed_unverified"
                    },
                    readiness_status: if actual.is_none() {
                        "uncertain"
                    } else if version_ok {
                        "verified"
                    } else {
                        "capability_unconfirmed"
                    },
                    response_model: Some(response_model),
                    usage: Some(usage.raw_usage),
                    http_status: Some(i32::from(status_code)),
                    retry_after_seconds: None,
                    regional_rejection: false,
                    actual_cost_nanos: actual,
                    prompt_tokens: Some(prompt_tokens),
                    cached_input_tokens: Some(0),
                    completion_tokens: Some(completion_tokens),
                    reasoning_tokens: Some(0),
                }
            }
            crate::providers::adapters::typesafe::SystemOneProbeVerdict::RegionBlocked451 => {
                ProbeOutcome {
                    ledger_state: "confirmed_not_executed",
                    readiness_status: "failed_region_451",
                    response_model: None,
                    usage: None,
                    http_status: Some(451),
                    retry_after_seconds: None,
                    regional_rejection: true,
                    actual_cost_nanos: Some(0),
                    prompt_tokens: None,
                    cached_input_tokens: None,
                    completion_tokens: None,
                    reasoning_tokens: None,
                }
            }
            crate::providers::adapters::typesafe::SystemOneProbeVerdict::CapabilityUnconfirmed {
                prompt_tokens,
                completion_tokens,
                ..
            } => {
                let usage = ExtractedProbeUsage {
                    prompt_tokens,
                    cached_input_tokens: 0,
                    completion_tokens,
                    reasoning_tokens: 0,
                    raw_usage: parsed.get("usage").cloned().unwrap_or_else(|| json!({})),
                };
                let actual = rates.actual_cost_nanos(&usage);
                ProbeOutcome {
                    ledger_state: if actual.is_some() {
                        "confirmed_unverified"
                    } else {
                        "dispatched_uncertain"
                    },
                    readiness_status: if actual.is_some() {
                        "capability_unconfirmed"
                    } else {
                        "uncertain"
                    },
                    response_model: parsed
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    usage: Some(usage.raw_usage),
                    http_status: Some(i32::from(status_code)),
                    retry_after_seconds: None,
                    regional_rejection: false,
                    actual_cost_nanos: actual,
                    prompt_tokens: Some(prompt_tokens),
                    cached_input_tokens: Some(0),
                    completion_tokens: Some(completion_tokens),
                    reasoning_tokens: Some(0),
                }
            }
            crate::providers::adapters::typesafe::SystemOneProbeVerdict::Uncertain { .. } => {
                ProbeOutcome {
                    ledger_state: "dispatched_uncertain",
                    readiness_status: "uncertain",
                    response_model: None,
                    usage: None,
                    http_status: Some(i32::from(status_code)),
                    retry_after_seconds: None,
                    regional_rejection: false,
                    actual_cost_nanos: None,
                    prompt_tokens: None,
                    cached_input_tokens: None,
                    completion_tokens: None,
                    reasoning_tokens: None,
                }
            }
        }
    } else {
        evaluate_probe_2xx_response(
            adapter,
            upstream_model,
            status_code,
            body_bytes.as_deref(),
            rates,
        )
    };
    cap.check_evidence(outcome, rates)
}

fn agreement_target(
    ids: &Value,
    served: &[niu_storage::VendorModelView],
) -> Option<niu_storage::VendorModelView> {
    let [id] = ids.as_array()?.as_slice() else {
        return None;
    };
    let id = id.as_str()?;
    // A raw upstream ID can also be a different model's alias. Reject ambiguous input.
    let mut matches = served
        .iter()
        .filter(|m| m.alias == id || m.upstream_model == id);
    let target = matches.next()?;
    matches.next().is_none().then(|| target.clone())
}

/// Strictly lease-fenced worker execution for both `connect` and `rotate_candidate`
/// jobs. Every DB write passes `(lease_owner, claim_generation)` and aborts immediately
/// if fenced/superseded; every paid probe reserves through `vendor_onboarding_job_probes`
/// before HTTP dispatch so reclaimed jobs NEVER duplicate paid probes.
pub async fn execute_onboarding_job(state: &AppState, job_id: Uuid) {
    let lease_owner = format!("gw-{}", Uuid::new_v4().simple());
    let Ok(Some((job, candidate_ct, _candidate_hmac))) = state
        .store
        .claim_vendor_onboarding_job(job_id, &lease_owner, JOB_LEASE_SECONDS)
        .await
    else {
        return;
    };
    let claim_gen = job.claim_generation;

    let Ok(Some(vendor)) = state.store.vendor(job.vendor_id).await else {
        let _ = state
            .store
            .update_vendor_onboarding_job(
                job.id,
                &lease_owner,
                claim_gen,
                "failed",
                "done",
                0,
                0,
                0,
                0,
                0,
                Some("vendor_missing"),
                Some("unknown"),
                Some("Provider credential no longer exists."),
                None,
                None,
            )
            .await;
        return;
    };

    let Some(cipher) = state.vendor_cipher.as_ref() else {
        return;
    };

    let is_rotation = job.job_kind == "rotate_candidate";
    let target_revision = if is_rotation {
        match job.candidate_revision {
            Some(rev) if rev == vendor.revision + 1 => rev,
            _ => {
                let _ = state
                    .store
                    .update_vendor_onboarding_job(
                        job.id,
                        &lease_owner,
                        claim_gen,
                        "failed",
                        "done",
                        0,
                        0,
                        0,
                        0,
                        0,
                        Some("stale_revision"),
                        Some("unknown"),
                        Some("Active credential changed before candidate verification completed."),
                        None,
                        None,
                    )
                    .await;
                return;
            }
        }
    } else {
        vendor.revision
    };

    let api_key = if is_rotation {
        let Some(ct) = candidate_ct.as_deref() else {
            return;
        };
        match cipher.open_rotation_candidate(job.vendor_id, job.id, target_revision, ct) {
            Ok(secret) => secret,
            Err(_) => {
                let _ = state
                    .store
                    .update_vendor_onboarding_job(
                        job.id,
                        &lease_owner,
                        claim_gen,
                        "failed",
                        "done",
                        0,
                        0,
                        0,
                        0,
                        0,
                        Some("candidate_decrypt_failed"),
                        Some("unknown"),
                        Some("Could not decrypt staged candidate credential."),
                        None,
                        None,
                    )
                    .await;
                return;
            }
        }
    } else {
        let Ok(Some(ct)) = state
            .store
            .vendor_credential_ciphertext(job.vendor_id)
            .await
        else {
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "failed",
                    "auth_check",
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("credential_missing"),
                    Some("unknown"),
                    Some("Stored credential ciphertext is unavailable for verification."),
                    None,
                    None,
                )
                .await;
            return;
        };
        match cipher.open(job.vendor_id, &ct) {
            Ok(secret) => secret,
            Err(err) => {
                tracing::error!(
                    job_id = %job.id,
                    vendor_id = %job.vendor_id,
                    error = %err,
                    "failed to decrypt stored credential ciphertext for onboarding job"
                );
                let _ = state
                    .store
                    .update_vendor_onboarding_job(
                        job.id,
                        &lease_owner,
                        claim_gen,
                        "failed",
                        "auth_check",
                        0,
                        0,
                        0,
                        0,
                        0,
                        Some("credential_decrypt_failed"),
                        Some("unknown"),
                        Some("Could not decrypt stored credential for verification."),
                        None,
                        None,
                    )
                    .await;
                return;
            }
        }
    };

    // Phase 1 & 2: Free read-only auth check + paginated model catalog discovery.
    if state
        .store
        .update_vendor_onboarding_job(
            job.id,
            &lease_owner,
            claim_gen,
            "running",
            "catalog_discovery",
            0,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .is_err()
    {
        return; // Lease fenced/expired — stop immediately!
    }

    let (mut discovered, _catalog_complete) =
        match fetch_paginated_catalog(state, &vendor.adapter, &vendor.api_base, &api_key).await {
            Ok(pair) => pair,
            Err(failure) => {
                if !is_rotation {
                    let _ = state
                        .store
                        .update_vendor_verification_summary_fenced(
                            job.id,
                            &lease_owner,
                            claim_gen,
                            vendor.id,
                            vendor.revision,
                            failure.verification_status(),
                            Some(failure.message()),
                        )
                        .await;
                }
                let _ = state
                    .store
                    .update_vendor_onboarding_job(
                        job.id,
                        &lease_owner,
                        claim_gen,
                        "failed",
                        "done",
                        0,
                        0,
                        0,
                        0,
                        0,
                        Some(failure.code()),
                        Some(failure.category()),
                        Some(failure.message()),
                        None,
                        None,
                    )
                    .await;
                return;
            }
        };

    // Persist the selection with the leased job so a retry cannot expand the
    // authorized scope. A catalog change must fail closed before any import.
    let selected = job.retail_publication_policy.get("upstream_models");
    if let Some(ids) = selected {
        let wanted: BTreeSet<_> = ids
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        discovered.retain(|m| wanted.contains(m.upstream_id.as_str()));
        if wanted.is_empty()
            || discovered
                .iter()
                .map(|m| m.upstream_id.as_str())
                .collect::<BTreeSet<_>>()
                != wanted
        {
            let _ = state.store.update_vendor_onboarding_job(
                job.id, &lease_owner, claim_gen, "failed", "done", 0, 0, 0, 0, 0,
                Some("catalog_changed"), Some("unknown"),
                Some("The selected models are no longer in the catalog. Refresh and select again."),
                None, None,
            ).await;
            return;
        }
    }
    let scoped_aliases = job.retail_publication_policy.get("model_aliases");
    let configured_only =
        scoped_aliases.is_some() || job.retail_publication_policy["configured_only"] == true;
    // A single-model agreement is scoped to the paying key, even when
    // another key owns the shared mapping. Never import or mutate that
    // mapping just to check this credential.
    let mut priced_mapping = None;
    let mut due_prices = BTreeMap::new();
    if let Some(ids) = scoped_aliases {
        let served = state
            .store
            .vendor_pool_models(vendor.id)
            .await
            .unwrap_or_default();
        priced_mapping = agreement_target(ids, &served);
        discovered.retain(|m| {
            priced_mapping
                .as_ref()
                .is_some_and(|row| row.upstream_model == m.upstream_id)
        });
        if discovered.len() != 1 {
            let _ = state.store.update_vendor_onboarding_job(
                job.id, &lease_owner, claim_gen, "failed", "done", 0, 0, 0, 0, 0,
                Some("catalog_changed"), Some("unknown"),
                Some("The priced model is no longer uniquely mapped to this key. Refresh the catalog before verification."),
                None, None,
            ).await;
            return;
        }
    } else if configured_only
        && !job.probe_budget_authorized
        && job.retail_publication_policy["refresh_due"] == true
    {
        due_prices = state
            .store
            .due_credential_prices(job.id, &lease_owner, claim_gen, vendor.id, vendor.revision)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        discovered.retain(|m| due_prices.contains_key(&m.upstream_id));
        if discovered.is_empty() {
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "failed",
                    "done",
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("catalog_changed"),
                    Some("unknown"),
                    Some("No due prices matched this key's current catalog."),
                    None,
                    None,
                )
                .await;
            return;
        }
    } else if configured_only {
        let configured = state
            .store
            .vendor_served_models(vendor.id)
            .await
            .unwrap_or_default();
        discovered.retain(|m| {
            configured
                .iter()
                .any(|row| row.upstream_model == m.upstream_id)
        });
    }
    let pooled_check = priced_mapping
        .as_ref()
        .is_some_and(|row| row.vendor_id != vendor.id);
    let discovered_count = i32::try_from(discovered.len()).unwrap_or(i32::MAX);

    // Phase 3: Live official pricing evidence (never static fake prices).
    if state
        .store
        .update_vendor_onboarding_job(
            job.id,
            &lease_owner,
            claim_gen,
            "running",
            "pricing_evidence",
            discovered_count,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .is_err()
    {
        return;
    }

    let integration_id: Option<String> = if let Some(pid) = job.provider_id {
        state
            .store
            .provider_integration(pid)
            .await
            .ok()
            .flatten()
            .and_then(|pi| pi.integration_type)
    } else {
        None
    };
    let upstream_host = public_rates::host(&vendor.api_base);
    let effective_adapter_id = official_service(&upstream_host)
        .or(integration_id.as_deref())
        .or_else(|| {
            (vendor.adapter == "openrouter" || upstream_host == "openrouter.ai")
                .then_some("openrouter")
        });

    let official_pricing_doc: Option<Value> = match effective_adapter_id {
        Some("qiniu") if upstream_host == "api.qnaigc.com" => {
            let doc = if vendor.api_base.trim_end_matches('/') == "https://api.qnaigc.com/v1" {
                super::api::qiniu_public_document(state, std::time::Duration::from_secs(5))
                    .await
                    .as_deref()
                    .and_then(public_rates::qiniu_document)
            } else {
                None
            };
            if let Some(payload) = doc.as_ref()
                && let Some(digest) = payload["source_digest"].as_str()
            {
                let _ = state
                    .store
                    .upsert_official_pricing_snapshot(
                        "qiniu",
                        public_rates::QINIU_SOURCE,
                        digest,
                        2,
                        Some("CNY"),
                        "partial",
                        payload,
                    )
                    .await;
            }
            doc
        }

        Some(adapter_id) => match crate::providers::adapters::pricing(state, adapter_id).await {
            Ok(pricing) => {
                let doc = serde_json::to_value(&pricing).ok();
                if let (Some(digest), Some(payload)) =
                    (pricing.source_digest.as_deref(), doc.as_ref())
                {
                    let _ = state
                        .store
                        .upsert_official_pricing_snapshot(
                            adapter_id,
                            pricing.source,
                            digest,
                            pricing.normalization_version as i32,
                            pricing
                                .prices
                                .first()
                                .and_then(|p| p.rates.first())
                                .map(|r| r.currency),
                            pricing.status,
                            payload,
                        )
                        .await;
                }
                doc
            }
            Err(_) => None,
        },
        None => None,
    };

    // Official TypeSafe GET /v1/models lists moving aliases (e.g. `jev-latest`) while
    // accepting versioned model IDs (e.g. `jev-1.14.0`, `jev-1.13.0`) on POST /v1/systemone.
    // Never inherit prices onto moving aliases; instead surface explicitly-priced official
    // versioned IDs as probe candidates when the key passed GET /v1/models, and require each
    // versioned ID to pass its own live System One probe before becoming verified.
    if selected.is_none()
        && !configured_only
        && upstream_host == "api.typesafe.ai"
        && effective_adapter_id == Some("typesafe")
        && !discovered.is_empty()
        && let Some(prices) = official_pricing_doc
            .as_ref()
            .and_then(|v| v.get("prices").and_then(Value::as_array))
    {
        let mut seen: BTreeSet<String> = discovered
            .iter()
            .map(|e| e.upstream_id.to_ascii_lowercase())
            .collect();
        for price_entry in prices {
            if let Some(model_id) = price_entry.get("model").and_then(Value::as_str)
                && model_id.to_ascii_lowercase().starts_with("jev-")
                && model_id.chars().any(|c| c.is_ascii_digit())
                && seen.insert(model_id.to_ascii_lowercase())
            {
                discovered.push(DiscoveredCatalogEntry {
                    upstream_id: model_id.to_owned(),
                    context_length: Some(64_000),
                    max_output_tokens: None,
                    supports_generate: true,
                    supports_embeddings: false,
                });
            }
        }
    }

    let pricing_basis = official_pricing_doc
        .as_ref()
        .and_then(|v| v.get("basis").and_then(Value::as_str));
    let pricing_source_url = official_pricing_doc
        .as_ref()
        .and_then(|v| v.get("source").and_then(Value::as_str));
    let pricing_source_digest = official_pricing_doc
        .as_ref()
        .and_then(|v| v.get("source_digest").and_then(Value::as_str));
    let is_official_list = pricing_basis == Some("official_list")
        && effective_adapter_id.is_some_and(|id| Some(id) == official_service(&upstream_host));

    let prefix = effective_adapter_id.unwrap_or(vendor.adapter.as_str());
    let mut alias_by_upstream: BTreeMap<String, String> = due_prices;
    let mut canonical_by_upstream: BTreeMap<String, String> = BTreeMap::new();
    let existing_models = state
        .store
        .vendor_served_models(vendor.id)
        .await
        .unwrap_or_default();
    for m in &existing_models {
        alias_by_upstream.insert(m.upstream_model.clone(), m.alias.clone());
    }
    if let Some(mapping) = &priced_mapping {
        alias_by_upstream.insert(mapping.upstream_model.clone(), mapping.alias.clone());
    }
    for entry in &discovered {
        let canonical_alias = if entry.upstream_id.contains('/') {
            entry.upstream_id.clone()
        } else {
            format!("{prefix}/{}", entry.upstream_id)
        };
        canonical_by_upstream.insert(entry.upstream_id.clone(), canonical_alias.clone());
        if !alias_by_upstream.contains_key(&entry.upstream_id) {
            let route_alias = state
                .store
                .resolve_onboarding_route_alias(
                    vendor.id,
                    job.provider_id,
                    &canonical_alias,
                    &entry.upstream_id,
                )
                .await
                .unwrap_or(canonical_alias);
            alias_by_upstream.insert(entry.upstream_id.clone(), route_alias);
        }
    }

    if !is_rotation && !configured_only && !discovered.is_empty() {
        // Renew lease before importing discovered models.
        if !state
            .store
            .renew_vendor_onboarding_job_lease(job.id, &lease_owner, claim_gen, JOB_LEASE_SECONDS)
            .await
            .unwrap_or(false)
        {
            return;
        }
        let mut to_import: Vec<niu_storage::VendorModelInput> = Vec::new();
        for entry in &discovered {
            let alias = alias_by_upstream
                .get(&entry.upstream_id)
                .cloned()
                .unwrap_or_else(|| {
                    if entry.upstream_id.contains('/') {
                        entry.upstream_id.clone()
                    } else {
                        format!("{prefix}/{}", entry.upstream_id)
                    }
                });
            alias_by_upstream.insert(entry.upstream_id.clone(), alias.clone());
            let caps = discovered_model_capabilities(&vendor.adapter, effective_adapter_id, entry);
            if let Err(err) = super::models::make_model(
                &vendor.adapter,
                &vendor.api_base,
                &entry.upstream_id,
                caps.clone(),
                None,
            )
            .and_then(|compiled| super::models::validate_model(&alias, compiled))
            {
                tracing::warn!(
                    vendor_id = %vendor.id,
                    job_id = %job.id,
                    alias = %alias,
                    upstream_model = %entry.upstream_id,
                    error = ?err,
                    "skipping invalid discovered model candidate before import"
                );
                continue;
            }
            to_import.push(niu_storage::VendorModelInput {
                alias,
                upstream_model: entry.upstream_id.clone(),
                public_catalog: false,
                enabled: false,
                capabilities: caps,
                pricing: None,
                expected_revision: None,
            });
        }
        if !to_import.is_empty() {
            match state
                .store
                .import_vendor_models_with_aliases(vendor.id, vendor.revision, to_import)
                .await
            {
                Ok((_, aliases)) => alias_by_upstream.extend(aliases),
                Err(err) => {
                    tracing::warn!(
                        vendor_id = %vendor.id,
                        job_id = %job.id,
                        error = ?err,
                        "failed to persist discovered model candidates; aborting before bounded probe"
                    );
                    let msg = "Could not persist discovered model candidates; aborted before spending probe budget.";
                    let _ = state
                        .store
                        .update_vendor_verification_summary_fenced(
                            job.id,
                            &lease_owner,
                            claim_gen,
                            vendor.id,
                            vendor.revision,
                            "partial",
                            Some(msg),
                        )
                        .await;
                    let _ = state
                        .store
                        .update_vendor_onboarding_job(
                            job.id,
                            &lease_owner,
                            claim_gen,
                            "failed",
                            "done",
                            discovered_count,
                            0,
                            0,
                            0,
                            0,
                            Some("model_import_failed"),
                            Some("unknown"),
                            Some(msg),
                            None,
                            None,
                        )
                        .await;
                    return;
                }
            }
        }
    }
    // Phase 4: Lease-fenced, ledger-guarded bounded probes (reclaiming NEVER duplicates paid probes!).
    if state
        .store
        .update_vendor_onboarding_job(
            job.id,
            &lease_owner,
            claim_gen,
            "running",
            "bounded_probe",
            discovered_count,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .is_err()
    {
        return;
    }

    let existing_contracts = state
        .store
        .existing_vendor_contract_rates(vendor.id)
        .await
        .unwrap_or_default();
    let model_revisions: BTreeMap<String, i64> = state
        .store
        .vendor_served_models(vendor.id)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|m| (m.alias, m.revision))
        .collect();

    // Persist official pricing evidence onto `provider_price_evidence` once per job if linked.
    if let (Some(pid), Some(adapter_id), Some(doc)) = (
        job.provider_id,
        effective_adapter_id,
        official_pricing_doc.as_ref(),
    ) && let Ok(Some(pi)) = state.store.provider_integration(pid).await
        && pi.integration_type.as_deref() == Some(adapter_id)
    {
        let _ = state
            .store
            .save_provider_price_evidence(pid, adapter_id, pi.revision, doc.clone())
            .await;
    }

    let mut priced_count = 0i32;
    let mut verified_count = 0i32;
    let mut skipped_limit = None;
    let mut ready_count = 0i32;
    let mut missing_pricing_count = 0i32;

    let mut private_offers = BTreeSet::new();
    let mut verified_aliases: BTreeSet<String> = BTreeSet::new();
    let mut discovered_aliases: BTreeSet<String> = BTreeSet::new();
    let mut activated_any_route = false;
    let mut saw_auth_failure = false;
    let mut saw_region_451 = false;
    let mut saw_uncertain_probe = false;
    let mut saw_retail_currency_pending = false;
    let mut saw_manual_retail_pending = false;
    let mut saw_below_cost_retail = false;
    let mut saw_model_missing = false;
    let mut saw_existing_private_offer = false;

    let active_aliases: BTreeSet<String> = existing_models
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.alias.clone())
        .collect();

    let direct = public_rates::direct(&upstream_host);
    // One public read per discovery, independent of the customer's key.
    let router = if effective_adapter_id == Some("openrouter") {
        official_pricing_doc.clone()
    } else {
        crate::providers::adapters::pricing(state, "openrouter")
            .await
            .ok()
            .and_then(|p| serde_json::to_value(p).ok())
    };
    let mut ordered_entries = discovered.clone();
    ordered_entries.sort_by_key(|entry| {
        let alias = alias_by_upstream
            .get(&entry.upstream_id)
            .cloned()
            .unwrap_or_else(|| format!("{prefix}/{}", entry.upstream_id));
        let is_active = active_aliases.contains(&alias);
        let is_flash = entry.upstream_id.contains("flash");
        (
            !is_active,
            !entry.supports_generate,
            !is_flash,
            entry.upstream_id.clone(),
        )
    });

    let is_paused_resume = !is_rotation
        && job.job_kind == "reverify"
        && !vendor.enabled
        && job.retail_publication_policy["resume"] == true;
    let vendor_account_scope = state
        .store
        .list_vendor_credential_identities(&[vendor.id])
        .await
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .and_then(|id| id.account_scope_key);
    let now_epoch_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut resumed_paused_vendor = false;

    for entry in &ordered_entries {
        let alias = alias_by_upstream
            .get(&entry.upstream_id)
            .cloned()
            .unwrap_or_else(|| {
                if entry.upstream_id.contains('/') {
                    entry.upstream_id.clone()
                } else {
                    format!("{prefix}/{}", entry.upstream_id)
                }
            });
        if is_paused_resume && !active_aliases.is_empty() && !active_aliases.contains(&alias) {
            continue;
        }
        discovered_aliases.insert(alias.clone());
        let mut checked_revision = priced_mapping
            .as_ref()
            .filter(|m| m.alias == alias)
            .map(|m| m.revision)
            .or_else(|| model_revisions.get(&alias).copied())
            .map(|rev| {
                if resumed_paused_vendor && active_aliases.contains(&alias) {
                    rev + 1
                } else {
                    rev
                }
            });
        let changed_target = (
            "catalog_changed",
            "unknown",
            "A model or connection changed. Review the current configuration before verifying again.",
        );

        let matched_official = official_pricing_doc
            .as_ref()
            .and_then(|doc| find_official_model_price_json(doc, &entry.upstream_id));
        let reference = router
            .as_ref()
            .and_then(|doc| public_rates::reference(doc, &entry.upstream_id))
            .and_then(|p| public_rates::parse(&p, 1));
        let reviewed = (!is_official_list)
            .then(|| public_rates::reviewed(&upstream_host, &entry.upstream_id))
            .flatten();
        let published = published_text_rates(
            is_official_list
                .then_some(matched_official.as_ref())
                .flatten(),
            reviewed.as_ref(),
        );
        let use_router = published.is_none() && !direct;
        let reference_snapshot = reference.as_ref().map(|p| p.rate_snapshot.clone());
        let official_verified_rates = if use_router { reference } else { published };
        let baseline = official_verified_rates
            .as_ref()
            .map(|p| p.rate_snapshot.clone());
        let pricing_source_url = if use_router {
            router.as_ref().and_then(|p| p["source"].as_str())
        } else {
            reviewed
                .as_ref()
                .and_then(|p| p["source_rules"]["source"].as_str())
                .or(pricing_source_url)
        };
        let pricing_source_digest = if use_router {
            router.as_ref().and_then(|p| p["source_digest"].as_str())
        } else {
            pricing_source_digest
        };
        let pricing_basis = if use_router {
            Some("openrouter_reference")
        } else if reviewed.is_some() {
            Some("official_list")
        } else {
            pricing_basis
        };
        let existing_contract = existing_contracts.get(&alias);
        // Public terms only carry over when the whole schedule still matches.
        let matches_public = existing_contract
            .zip(official_verified_rates.as_ref())
            .is_some_and(|(old, new)| {
                old.currency == new.currency
                    && old.purchase_request_fee_nanos == new.request_fee()
                    && old.prompt_rate_nanos == new.prompt_rate_per_1m_nanos
                    && old.completion_rate_nanos == new.completion_rate_per_1m_nanos
                    && old.cached_prompt_rate_nanos == new.cached_prompt_rate_per_1m_nanos
                    && old.cache_write_rate
                        == new.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"].as_i64()
                    && old.reasoning_rate
                        == new.rate_snapshot["reasoning_completion_rate_per_1m_nanos"].as_i64()
                    && old.context_tiers == new.context_tiers
            });
        let proven_account = vendor_account_scope.as_deref().is_some_and(|s| {
            s.starts_with("acct:") && Some(s) == job.candidate_account_scope_key.as_deref()
        });
        if is_rotation
            && existing_contract.is_some_and(|c| c.active)
            && !matches_public
            && !proven_account
        {
            private_offers.insert(alias.clone());
        }
        let existing_contract = existing_contract.filter(|_| !is_rotation || !matches_public);
        let active_agreement = if let Some(pid) = job.provider_id {
            state
                .store
                .resolve_active_agreement_rates_for_vendor_model(
                    pid,
                    vendor.id,
                    target_revision,
                    if is_rotation {
                        job.candidate_account_scope_key.as_deref()
                    } else {
                        vendor_account_scope.as_deref()
                    },
                    &alias,
                    &entry.upstream_id,
                )
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let agreement_verified_rates = active_agreement.as_ref().and_then(|ag| {
            VerifiedProbeRates::from_procurement_agreement(ag, official_verified_rates.as_ref())
        });

        // Priority: explicit existing verified contract > active approved procurement agreement
        // > explicit verified official list > channel advertised (never usable as commercial cost!)
        // > awaiting official / missing agreement.
        let (pricing_status, mut pricing_details, verified_rates): (
            &'static str,
            Value,
            Option<VerifiedProbeRates>,
        ) = if let Some(contract) = existing_contract {
            priced_count += 1;
            let vr = VerifiedProbeRates::from_existing_contract(contract);
            let mut details = vr.rate_snapshot.clone();
            // A recheck verifies the net offer. Retain the independently resolved
            // agreement for the editor without changing the probe or billing rate.
            if !is_rotation
                && let Some(ag) = agreement_verified_rates.as_ref()
                && ag.currency == vr.currency
                && active_agreement
                    .as_ref()
                    .is_some_and(|a| a.basis_kind == "custom_net")
            {
                details["agreement_reference"] = ag.rate_snapshot.clone();
            }
            ("verified_contract", details, Some(vr))
        } else if let Some(vr) = agreement_verified_rates {
            priced_count += 1;
            ("verified_contract", vr.rate_snapshot.clone(), Some(vr))
        } else if let Some(vr) = official_verified_rates {
            priced_count += 1;
            ("verified_official", vr.rate_snapshot.clone(), Some(vr))
        } else if let Some(mp) = matched_official.as_ref() {
            // Channel-advertised or non-text/incomplete official entry: never counts as verified chat cost!
            missing_pricing_count += 1;
            ("channel_advertised", mp.clone(), None)
        } else if effective_adapter_id.is_some() {
            missing_pricing_count += 1;
            ("awaiting_official_reference", json!({}), None)
        } else {
            missing_pricing_count += 1;
            ("missing_agreement", json!({}), None)
        };

        if let Some(snapshot) = reference_snapshot {
            pricing_details["openrouter"] = snapshot;
        }
        if let Some(snapshot) = baseline {
            pricing_details["public_reference"] = snapshot;
        }
        // Unknown price OR unverifiable upstream token/currency/unit cap NEVER dispatches a paid probe!
        let hard_cap = verified_rates.as_ref().and_then(|rates| {
            verifiable_probe_hard_cap(
                &vendor.adapter,
                &vendor.api_base,
                &entry.upstream_id,
                rates,
                &job.probe_budget_currency,
            )
        });
        let conservative_bound = match (verified_rates.as_ref(), hard_cap.as_ref()) {
            (Some(rates), Some(cap)) => rates.conservative_probe_bound_nanos(cap),
            _ => None,
        };
        if verified_rates.is_some()
            && hard_cap.is_none()
            && let Some(obj) = pricing_details.as_object_mut()
        {
            if entry.supports_generate
                && job.probe_budget_authorized
                && verified_rates
                    .as_ref()
                    .is_some_and(|r| r.currency != job.probe_budget_currency)
            {
                skipped_limit = Some((
                    "verification_currency_mismatch",
                    "probe_uncertain",
                    "Verification currency differs from the purchase currency. Select the quote currency and retry.",
                ));
            }
            obj.insert(
                "probe_skip_reason".to_owned(),
                json!(if verified_rates
                    .as_ref()
                    .is_some_and(|r| r.currency != job.probe_budget_currency)
                {
                    "verification_currency_mismatch"
                } else {
                    "unverifiable_upstream_output_cap_or_currency"
                }),
            );
        }

        // A key-wide action does not establish consent to use a partial
        // OpenRouter token schedule. Leave it for individual cost review.
        // Explicit contracts and credential rotation keep their own terms.
        let review_extra_meters = !is_rotation
            && pricing_status == "verified_official"
            && use_router
            && !(job.probe_budget_authorized
                && selected
                    .and_then(Value::as_array)
                    .is_some_and(|ids| ids.len() == 1))
            && pricing_details["unsupported_dimensions"]
                .as_array()
                .is_some_and(|dims| {
                    dims.iter()
                        .any(|d| d != "conditional_overrides_require_explicit_selection")
                });
        if review_extra_meters && hard_cap.is_some() {
            pricing_details["probe_skip_reason"] = json!("review_extra_meters");
        }
        let eligible_for_probe = entry.supports_generate
            && job.probe_budget_authorized
            && verified_rates.is_some()
            && hard_cap.is_some()
            && conservative_bound.is_some()
            && (!is_rotation || active_aliases.is_empty() || active_aliases.contains(&alias));

        let (probe_status, probe_response_model, probe_usage, probe_http_status, probe_cost) =
            if !entry.supports_generate {
                ("not_run", None, None, None, 0)
            } else if !job.probe_budget_authorized || review_extra_meters {
                ("skipped_no_budget", None, None, None, 0)
            } else if verified_rates.is_none() {
                ("skipped_missing_pricing", None, None, None, 0)
            } else if hard_cap.is_none() || conservative_bound.is_none() {
                ("not_run", None, None, None, 0)
            } else if eligible_for_probe {
                if !is_rotation
                    && let Ok(Some((rem, _until))) = state
                        .store
                        .active_upstream_retry_after_wait(vendor.id, Some(&alias))
                        .await
                {
                    if let Some(obj) = pricing_details.as_object_mut() {
                        obj.insert("retry_after_remaining_seconds".to_owned(), json!(rem));
                    }
                    ("not_run", None, None, None, 0)
                } else {
                    let (Some(rates), Some(cap), Some(bound_nanos)) = (
                        verified_rates.as_ref(),
                        hard_cap.as_ref(),
                        conservative_bound,
                    ) else {
                        continue;
                    };
                    // Keep the lease fenced for long batches. Each dispatch still
                    // reserves against the same locked, single-run budget.
                    if !state
                        .store
                        .renew_vendor_onboarding_job_lease(
                            job.id,
                            &lease_owner,
                            claim_gen,
                            JOB_LEASE_SECONDS,
                        )
                        .await
                        .unwrap_or(false)
                    {
                        return;
                    }
                    let snapshot = rates.probe_snapshot(cap);
                    let reservation = niu_storage::ReserveJobProbeInput {
                        job_id: job.id,
                        lease_owner: &lease_owner,
                        claim_generation: claim_gen,
                        vendor_id: vendor.id,
                        provider_id: job.provider_id,
                        vendor_revision: target_revision,
                        model_alias: &alias,
                        upstream_model: &entry.upstream_id,
                        currency: &rates.currency,
                        reserved_bound_nanos: bound_nanos,
                        rate_snapshot: &snapshot,
                    };
                    let decision = if is_rotation {
                        state.store.reserve_job_probe_dispatch(reservation).await
                    } else if let Some(revision) = checked_revision {
                        state
                            .store
                            .reserve_model_probe_dispatch(reservation, &alias, revision)
                            .await
                    } else {
                        Ok(niu_storage::ProbeDispatchDecision::TargetChanged)
                    };
                    match decision {
                        Ok(niu_storage::ProbeDispatchDecision::DispatchNow { expense_id }) => {
                            let outcome = run_single_bounded_probe(
                                state,
                                expense_id,
                                &vendor.adapter,
                                &vendor.api_base,
                                &api_key,
                                &entry.upstream_id,
                                rates,
                                cap,
                            )
                            .await;
                            match state
                                .store
                                .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
                                    job_id: job.id,
                                    lease_owner: &lease_owner,
                                    claim_generation: claim_gen,
                                    model_alias: &alias,
                                    new_state: outcome.ledger_state,
                                    http_status: outcome.http_status,
                                    response_model: outcome.response_model.as_deref(),
                                    usage_json: outcome.usage.as_ref(),
                                    actual_cost_nanos: outcome.actual_cost_nanos,
                                    prompt_tokens: outcome.prompt_tokens,
                                    cached_input_tokens: outcome.cached_input_tokens,
                                    completion_tokens: outcome.completion_tokens,
                                    reasoning_tokens: outcome.reasoning_tokens,
                                })
                                .await
                            {
                                Ok(()) => {}
                                Err(niu_storage::StoreError::Conflict) => {
                                    return; // Lease fenced/expired — stop immediately!
                                }
                                Err(err) => {
                                    tracing::error!(
                                        job_id = %job.id,
                                        vendor_id = %vendor.id,
                                        alias = %alias,
                                        error = %err,
                                        "failed to persist onboarding probe outcome"
                                    );
                                    let _ = state
                                    .store
                                    .update_vendor_onboarding_job(
                                        job.id,
                                        &lease_owner,
                                        claim_gen,
                                        "failed",
                                        "done",
                                        discovered_count,
                                        priced_count,
                                        verified_count,
                                        ready_count,
                                        missing_pricing_count,
                                        Some("verification_storage_error"),
                                        Some("unknown"),
                                        Some("Verification encountered an internal storage error while saving probe results. No additional probes will be replayed automatically."),
                                        None,
                                        None,
                                    )
                                    .await;
                                    return;
                                }
                            }
                            match outcome.readiness_status {
                                "verified" => {
                                    verified_count += 1;
                                    verified_aliases.insert(alias.clone());
                                }
                                "failed_auth" => saw_auth_failure = true,
                                "failed_region_451" => saw_region_451 = true,
                                "uncertain" => saw_uncertain_probe = true,
                                _ => {}
                            }
                            (
                                outcome.readiness_status,
                                outcome.response_model,
                                outcome.usage,
                                outcome.http_status,
                                outcome.actual_cost_nanos.unwrap_or(bound_nanos),
                            )
                        }
                        Ok(niu_storage::ProbeDispatchDecision::ReuseVerified {
                            response_model,
                            usage_json,
                            http_status,
                            cost_nanos,
                        }) => {
                            verified_count += 1;
                            verified_aliases.insert(alias.clone());
                            (
                                "verified",
                                response_model,
                                usage_json,
                                http_status,
                                cost_nanos,
                            )
                        }
                        Ok(niu_storage::ProbeDispatchDecision::AlreadyUnverified {
                            response_model,
                            usage_json,
                            http_status,
                            cost_nanos,
                        }) => (
                            "capability_unconfirmed",
                            response_model,
                            usage_json,
                            http_status,
                            cost_nanos,
                        ),
                        Ok(niu_storage::ProbeDispatchDecision::UncertainDoNotRetry {
                            reserved_cost_nanos,
                        }) => {
                            saw_uncertain_probe = true;
                            ("uncertain", None, None, None, reserved_cost_nanos)
                        }
                        Ok(niu_storage::ProbeDispatchDecision::AlreadyFailed { http_status }) => {
                            let st = match http_status {
                                Some(401 | 403) => {
                                    saw_auth_failure = true;
                                    "failed_auth"
                                }
                                Some(451) => {
                                    saw_region_451 = true;
                                    "failed_region_451"
                                }
                                Some(429) => "failed_quota",
                                _ => "failed_other",
                            };
                            (st, None, None, http_status, 0)
                        }
                        Ok(niu_storage::ProbeDispatchDecision::BudgetExhausted) => {
                            pricing_details["probe_skip_reason"] =
                                json!("verification_budget_exhausted");
                            pricing_details["probe_bound_nanos"] = json!(bound_nanos.to_string());
                            skipped_limit = Some((
                                "verification_budget_exhausted",
                                "probe_uncertain",
                                "The verification limit is insufficient. Review the total limit and retry.",
                            ));
                            ("skipped_no_budget", None, None, None, 0)
                        }
                        Ok(niu_storage::ProbeDispatchDecision::TargetChanged) => {
                            skipped_limit = Some(changed_target);
                            continue;
                        }
                        Err(niu_storage::StoreError::Conflict) => return, // Lease expired.
                        Err(err) => {
                            tracing::error!(
                                job_id = %job.id,
                                vendor_id = %vendor.id,
                                alias = %alias,
                                error = %err,
                                "failed to reserve onboarding probe ledger row"
                            );
                            let _ = state
                            .store
                            .update_vendor_onboarding_job(
                                job.id,
                                &lease_owner,
                                claim_gen,
                                "failed",
                                "done",
                                discovered_count,
                                priced_count,
                                verified_count,
                                ready_count,
                                missing_pricing_count,
                                Some("verification_storage_error"),
                                Some("unknown"),
                                Some("Verification encountered an internal storage error before sending a probe. Retry after investigating."),
                                None,
                                None,
                            )
                            .await;
                            return;
                        }
                    }
                }
            } else {
                ("not_run", None, None, None, 0)
            };

        let probe_status = if probe_status == "verified"
            && let Some(rates) = verified_rates.as_ref()
            && let missing = missing_price_meters(
                &vendor.adapter,
                probe_usage.as_ref().unwrap_or(&Value::Null),
                rates,
            )
            && !missing.is_empty()
        {
            pricing_details["activation_held_reason"] = json!("missing_usage_meters");
            pricing_details["missing_meters"] = json!(missing);
            verified_count -= 1;
            verified_aliases.remove(&alias);
            "capability_unconfirmed"
        } else {
            probe_status
        };
        let scheduled_recheck_secs = verified_rates
            .as_ref()
            .and_then(|r| r.effective_until_epoch)
            .and_then(|until| (until > now_epoch_secs).then_some((until - now_epoch_secs).max(60)));

        let canonical_alias_opt = canonical_by_upstream
            .get(&entry.upstream_id)
            .map(String::as_str)
            .filter(|c| *c != alias.as_str());
        if let Some(canon) = canonical_alias_opt
            && let Some(obj) = pricing_details.as_object_mut()
        {
            obj.insert("canonical_calling_alias".to_owned(), json!(canon));
        }

        // Single atomic transaction: for a paused-resume `reverify` job, the FIRST
        // qualified model atomically disables stale unverified routes, flips
        // `vendors.enabled = TRUE`, writes `vendor_resumed`, clears `paused_at`, and
        // activates this model's route/offer/retail together! If 0 models qualify,
        // `vendors.enabled` NEVER flips and zero `vendor_resumed` audit row is written.
        let mut callable_ready = false;
        if !is_rotation
            && !pooled_check
            && probe_status == "verified"
            && let Some(rates) = verified_rates.as_ref()
        {
            use sha2::{Digest, Sha256};
            let idem_seed = format!("retail-auto:{}:{}", job.id, alias);
            let digest = Sha256::digest(idem_seed.as_bytes());
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(&digest[..16]);
            bytes[6] = (bytes[6] & 0x0f) | 0x50;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            let retail_idem_key = Uuid::from_bytes(bytes);

            match state
                .store
                .activate_verified_onboarding_model_fenced(
                    niu_storage::ActivateOnboardingModelInput {
                        purchase_request_fee_nanos: rates.request_fee(),
                        job_id: job.id,
                        lease_owner: &lease_owner,
                        claim_generation: claim_gen,
                        vendor_id: vendor.id,
                        model_alias: &alias,
                        canonical_calling_alias: canonical_alias_opt,
                        expected_model_revision: checked_revision,
                        pricing_status,
                        resolved_agreement_id: rates.rate_snapshot["agreement_id"]
                            .as_str()
                            .and_then(|id| Uuid::parse_str(id).ok()),
                        currency: &rates.currency,
                        prompt_rate_nanos: rates.prompt_rate_per_1m_nanos,
                        completion_rate_nanos: rates.completion_rate_per_1m_nanos,
                        cached_prompt_rate_nanos: rates.cached_prompt_rate_per_1m_nanos,
                        cache_write_prompt_rate_nanos:
                            rates.rate_snapshot["cache_write_prompt_rate_per_1m_nanos"].as_i64(),
                        reasoning_completion_rate_nanos:
                            rates.rate_snapshot["reasoning_completion_rate_per_1m_nanos"].as_i64(),
                        context_tiers: &rates.context_tiers,
                        retail_idempotency_key: retail_idem_key,
                        effective_from_epoch: rates.effective_from_epoch,
                        effective_until_epoch: rates.effective_until_epoch,
                        resume_paused_vendor: is_paused_resume && !resumed_paused_vendor,
                    },
                )
                .await
            {
                Ok(niu_storage::OnboardingActivationOutcome::Activated {
                    model_revision,
                    offer_id,
                    retail_status,
                }) => {
                    checked_revision = Some(model_revision);
                    activated_any_route = true;
                    callable_ready = true;
                    if is_paused_resume {
                        resumed_paused_vendor = true;
                    }
                    if let Some(obj) = pricing_details.as_object_mut() {
                        obj.insert("route_enabled".to_owned(), json!(true));
                        obj.insert("offer_active".to_owned(), json!(offer_id.is_some()));
                        obj.insert("retail_status".to_owned(), json!(retail_status));
                    }
                }
                Ok(niu_storage::OnboardingActivationOutcome::Held { reason }) => {
                    match reason {
                        "awaiting_platform_currency" | "currency_mismatch" => {
                            saw_retail_currency_pending = true;
                        }
                        "manual_retail_pending" => {
                            saw_manual_retail_pending = true;
                        }
                        "below_cost_retail_conflict" => {
                            saw_below_cost_retail = true;
                        }
                        "model_missing" => {
                            saw_model_missing = true;
                        }
                        "existing_unpublished_or_private_offer" => {
                            saw_existing_private_offer = true;
                        }
                        _ => {}
                    }
                    if let Some(obj) = pricing_details.as_object_mut() {
                        obj.insert("route_enabled".to_owned(), json!(false));
                        obj.insert("offer_active".to_owned(), json!(false));
                        obj.insert("activation_held_reason".to_owned(), json!(reason));
                    }
                }
                Err(niu_storage::StoreError::Conflict) => {
                    return; // Lease fenced/expired or concurrent revision move — stop immediately.
                }
                Err(err) => {
                    tracing::error!(
                        job_id = %job.id,
                        vendor_id = %vendor.id,
                        alias = %alias,
                        error = %err,
                        "atomic model activation failed with storage error"
                    );
                    let _ = state
                        .store
                        .update_vendor_onboarding_job(
                            job.id,
                            &lease_owner,
                            claim_gen,
                            "failed",
                            "done",
                            discovered_count,
                            priced_count,
                            verified_count,
                            ready_count,
                            missing_pricing_count,
                            Some("activation_storage_error"),
                            Some("unknown"),
                            Some("Model check succeeded, but routing activation failed with an internal storage error. The credential remains isolated and will not replay paid probes."),
                            None,
                            None,
                        )
                        .await;
                    return;
                }
            }
        }
        if callable_ready {
            ready_count += 1;
        }
        if !is_rotation
            && probe_status == "verified"
            && let Some(revision) = checked_revision
        {
            let _ = state
                .store
                .record_verified_probe_recovery(niu_storage::VerifiedProbeRecoveryInput {
                    vendor_id: vendor.id,
                    expected_vendor_revision: target_revision,
                    expected_model_revision: revision,
                    model_alias: &alias,
                    expected_upstream_model: &entry.upstream_id,
                    http_status: probe_http_status,
                    source: "onboarding_probe",
                    job_id: job.id,
                })
                .await;
        }
        let next_check_secs = if pricing_status == "awaiting_official_reference" {
            Some(900_i64)
        } else {
            scheduled_recheck_secs
        };

        match state
            .store
            .upsert_vendor_model_readiness_fenced(
                job.id,
                &lease_owner,
                claim_gen,
                niu_storage::UpsertModelReadinessInput {
                    expected_model_revision: if is_rotation { None } else { checked_revision },
                    vendor_id: vendor.id,
                    model_alias: &alias,
                    upstream_model: &entry.upstream_id,
                    vendor_revision: target_revision,
                    discovery_status: if entry.supports_generate || entry.supports_embeddings {
                        "discovered"
                    } else {
                        "unsupported"
                    },
                    pricing_status,
                    pricing_source_url,
                    pricing_source_digest,
                    pricing_basis,
                    pricing_details: &pricing_details,
                    probe_status,
                    probe_response_model: probe_response_model.as_deref(),
                    probe_usage: probe_usage.as_ref(),
                    probe_http_status,
                    probe_cost_nanos: probe_cost,
                    callable_ready,
                    next_check_after_seconds: next_check_secs,
                },
            )
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                verified_count -= 1;
                ready_count -= i32::from(callable_ready);
                verified_aliases.remove(&alias);
                skipped_limit = Some(changed_target);
            }
            Err(niu_storage::StoreError::Conflict) => {
                return; // Lease fenced/expired — abort immediately!
            }
            Err(err) => {
                tracing::error!(
                    job_id = %job.id,
                    vendor_id = %vendor.id,
                    alias = %alias,
                    error = %err,
                    "failed to persist vendor_model_readiness during onboarding"
                );
                let _ = state
                    .store
                    .update_vendor_onboarding_job(
                        job.id,
                        &lease_owner,
                        claim_gen,
                        "failed",
                        "done",
                        discovered_count,
                        priced_count,
                        verified_count,
                        ready_count,
                        missing_pricing_count,
                        Some("verification_storage_error"),
                        Some("unknown"),
                        Some("Verification encountered an internal storage error while updating readiness state. No additional probes will be replayed automatically."),
                        None,
                        None,
                    )
                    .await;
                return;
            }
        }
    }

    // Shared routes are activated and priced by their owner only. Count this
    // key as ready only after the live view confirms its own probe and route.
    if pooled_check
        && verified_count == 1
        && let Some(mapping) = &priced_mapping
    {
        ready_count = i32::from(
            state
                .store
                .credential_model_callable(
                    vendor.id,
                    target_revision,
                    &mapping.alias,
                    &mapping.upstream_model,
                )
                .await
                .unwrap_or(false),
        );
    }

    if is_paused_resume && !resumed_paused_vendor {
        // Zero qualified models activated: credential NEVER flipped enabled and wrote zero
        // `vendor_resumed` audit events; stays strictly paused & isolated with exact reason!
        let (err_code, err_cat, err_msg, final_st) = if saw_auth_failure {
            (
                "resume_reverify_auth_failed",
                "auth",
                "Re-verification failed upstream authentication (HTTP 401/403). Credential remains paused and isolated.",
                "failed",
            )
        } else if saw_region_451 {
            (
                "resume_reverify_region_451",
                "region_451",
                "Re-verification encountered region restriction (HTTP 451). Credential remains paused and isolated.",
                "failed",
            )
        } else if discovered_count == 0 {
            (
                "resume_no_models_discovered",
                "unknown",
                "Upstream returned no discoverable models for this credential. Credential remains paused and isolated.",
                "failed",
            )
        } else if priced_count == 0 {
            (
                "resume_reverify_missing_pricing",
                "pricing_missing",
                "No discovered models have verified applicable pricing or agreements yet. Credential remains paused until pricing is confirmed.",
                "waiting_pricing",
            )
        } else if let Some((code, cat, msg)) = skipped_limit.filter(|_| verified_count == 0) {
            (code, cat, msg, "failed")
        } else if saw_model_missing {
            (
                "candidate_model_missing",
                "unknown",
                "Discovered model candidates are not registered in the routing table yet. Retry re-verification so candidates can be saved before activation.",
                "failed",
            )
        } else if saw_retail_currency_pending {
            (
                "resume_retail_currency_mismatch",
                "retail_pending",
                "Upstream check and procurement pricing succeeded, but platform currency setup or currency matching is required before publishing standard retail prices.",
                "failed",
            )
        } else if saw_below_cost_retail {
            (
                "resume_retail_below_cost",
                "retail_pending",
                "Upstream check and procurement pricing succeeded, but the existing standard retail price or promotion is below the verified purchase cost.",
                "failed",
            )
        } else if saw_manual_retail_pending {
            (
                "resume_retail_price_required",
                "retail_pending",
                "Upstream check and procurement pricing succeeded, but no standard retail price is published yet. Authorize publishing a standard retail price or set one in Retail pricing, then resume.",
                "failed",
            )
        } else if saw_existing_private_offer {
            (
                "resume_existing_offer_inactive",
                "retail_pending",
                "Upstream check succeeded, but the existing procurement offer is paused or pending authorization and was not overwritten.",
                "failed",
            )
        } else if verified_count > 0 {
            (
                "resume_no_callable_models",
                "retail_pending",
                "Upstream check succeeded, but no verified model has an eligible retail price or active offer yet. Credential remains paused until pricing/retail setup is complete.",
                "failed",
            )
        } else {
            (
                "resume_reverify_unverified",
                "probe_uncertain",
                "Live re-verification did not confirm any callable model. Credential remains paused and isolated.",
                "failed",
            )
        };
        let _ = state
            .store
            .update_vendor_verification_summary_fenced(
                job.id,
                &lease_owner,
                claim_gen,
                vendor.id,
                vendor.revision,
                if saw_auth_failure {
                    "auth_failed"
                } else if saw_region_451 {
                    "region_restricted_451"
                } else {
                    "partial"
                },
                Some(err_msg),
            )
            .await;
        let _ = state
            .store
            .update_vendor_onboarding_job(
                job.id,
                &lease_owner,
                claim_gen,
                final_st,
                "done",
                discovered_count,
                priced_count,
                verified_count,
                0,
                missing_pricing_count,
                Some(err_code),
                Some(err_cat),
                Some(err_msg),
                None,
                if final_st == "waiting_pricing" {
                    Some(900)
                } else {
                    None
                },
            )
            .await;
        return;
    }

    if activated_any_route {
        crate::vendors::publication::invalidate_local_snapshot();
    }

    // Phase 5 (Rotation only): Model coverage diff & lease-fenced in-transaction atomic cutover.
    if is_rotation {
        // Discovery alone never passes candidate verification or authorizes key swap.
        if !job.probe_budget_authorized {
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "failed",
                    "done",
                    discovered_count,
                    priced_count,
                    verified_count,
                    ready_count,
                    missing_pricing_count,
                    Some("verification_required_for_rotation"),
                    Some("probe_uncertain"),
                    Some("Live execution verification is required before replacing an active API key. Catalog discovery alone cannot verify a replacement key; the active key remains in service."),
                    None,
                    None,
                )
                .await;
            return;
        }
        if saw_uncertain_probe {
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "failed",
                    "done",
                    discovered_count,
                    priced_count,
                    verified_count,
                    ready_count,
                    missing_pricing_count,
                    Some("probe_execution_uncertain"),
                    Some("probe_uncertain"),
                    Some("Candidate probe execution outcome was uncertain; Niu did not retry paid probes and kept the active key in service."),
                    None,
                    None,
                )
                .await;
            return;
        }
        if verified_count == 0 {
            let (err_code, err_cat, err_msg) = if saw_auth_failure {
                (
                    "candidate_probe_auth_failed",
                    "auth",
                    "Candidate API key failed live execution check (HTTP 401/403). Current active key remains in service.",
                )
            } else if saw_region_451 {
                (
                    "candidate_probe_region_451",
                    "region_451",
                    "Candidate API key encountered region restriction (HTTP 451). Current active key remains in service.",
                )
            } else if priced_count == 0 {
                (
                    "candidate_missing_verified_pricing",
                    "pricing_missing",
                    "No discovered models on the candidate key have verified applicable pricing for bounded live verification. Current active key remains in service.",
                )
            } else {
                skipped_limit.unwrap_or((
                    "candidate_probe_failed",
                    "probe_uncertain",
                    "Candidate API key did not pass a verified execution probe. Current active key remains in service.",
                ))
            };
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "failed",
                    "done",
                    discovered_count,
                    priced_count,
                    verified_count,
                    ready_count,
                    missing_pricing_count,
                    Some(err_code),
                    Some(err_cat),
                    Some(err_msg),
                    None,
                    None,
                )
                .await;
            return;
        }

        // ONLY `verified_aliases` (models with actual `confirmed_verified` execution evidence)
        // count as candidate coverage — NEVER `discovered_aliases`!
        let retained_models: Vec<String> = active_aliases
            .iter()
            .filter(|a| verified_aliases.contains(*a))
            .cloned()
            .collect();
        let unverified_models: Vec<_> = active_aliases
            .intersection(&discovered_aliases)
            .filter(|a| !verified_aliases.contains(*a))
            .cloned()
            .collect();
        let lost_models: Vec<_> = active_aliases
            .difference(&discovered_aliases)
            .cloned()
            .collect();
        let added_models: Vec<String> = verified_aliases
            .iter()
            .filter(|a| !active_aliases.contains(*a))
            .take(50)
            .cloned()
            .collect();
        let diff = json!({
            "retained_models": retained_models,
            "lost_models": lost_models,
            "unverified_models": unverified_models,
            "unproven_account_offers": private_offers.intersection(&verified_aliases).collect::<Vec<_>>(),
            "added_models": added_models,
            "active_model_count": active_aliases.len(),
            "candidate_discovered_count": discovered_count,
            "candidate_verified_count": verified_count,
        });

        if !unverified_models.is_empty() {
            let _ = state.store.update_vendor_onboarding_job(job.id,&lease_owner,claim_gen,"failed","done",discovered_count,priced_count,verified_count,ready_count,missing_pricing_count,
                Some("verification_incomplete"),Some("probe_uncertain"),Some("Some active models were discovered but could not be verified. Check pricing and the verification budget. The current key is unchanged."),Some(&diff),None).await;
            return;
        }
        if !lost_models.is_empty() {
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "waiting_confirmation",
                    "coverage_diff",
                    discovered_count,
                    priced_count,
                    verified_count,
                    ready_count,
                    missing_pricing_count,
                    Some("coverage_regression"),
                    Some("coverage_regression"),
                    Some("Candidate API key covers fewer active models than the current key. Confirm coverage reduction or cancel."),
                    Some(&diff),
                    None,
                )
                .await;
            return;
        }

        let Ok(re_sealed) = cipher.seal(vendor.id, &api_key) else {
            return;
        };
        if state
            .store
            .update_vendor_onboarding_job(
                job.id,
                &lease_owner,
                claim_gen,
                "running",
                "atomic_swap",
                discovered_count,
                priced_count,
                verified_count,
                ready_count,
                missing_pricing_count,
                None,
                None,
                None,
                Some(&diff),
                None,
            )
            .await
            .is_err()
        {
            return;
        }

        // Complete swap WITH full in-transaction verification of lease fence,
        // candidate probe/readiness evidence, live model coverage, and procurement account scope.
        if let Err(err) = state
            .store
            .complete_candidate_key_rotation_swap(
                job.id,
                vendor.id,
                &re_sealed,
                niu_storage::SwapAuthorization::WorkerLease {
                    lease_owner: &lease_owner,
                    claim_generation: claim_gen,
                },
            )
            .await
        {
            tracing::warn!(%err, job_id = %job.id, "candidate swap held for confirmation or fenced");
            // If we still hold a valid lease, transition to waiting_confirmation so the operator
            // can inspect coverage/account-scope difference without silently dropping offers!
            let _ = state
                .store
                .update_vendor_onboarding_job(
                    job.id,
                    &lease_owner,
                    claim_gen,
                    "waiting_confirmation",
                    "coverage_diff",
                    discovered_count,
                    priced_count,
                    verified_count,
                    ready_count,
                    missing_pricing_count,
                    Some("confirmation_required"),
                    Some("coverage_regression"),
                    Some("Automatic swap paused: active models or private procurement account scope require explicit confirmation before switching."),
                    Some(&diff),
                    None,
                )
                .await;
        }
        return;
    }

    // Finish `connect` job honestly:
    // - Discovery-only (`!probe_budget_authorized`): `waiting_verification` (NEVER claims callable ready!)
    // - All discovered models lack verified pricing: `waiting_pricing` with next_retry_at (`.157`!)
    // - Verified models published end-to-end: `succeeded` (with honest `ready_count`).
    let final_status = if discovered_count > 0 && priced_count == 0 {
        "waiting_pricing"
    } else if discovered_count > 0
        && (!job.probe_budget_authorized || (verified_count == 0 && skipped_limit.is_some()))
    {
        "waiting_verification"
    } else {
        "succeeded"
    };
    let next_retry_secs = if final_status == "waiting_pricing" {
        Some(900_i64)
    } else {
        None
    };
    let verification_status = if verified_count > 0 {
        "verified"
    } else if saw_auth_failure {
        "auth_failed"
    } else if saw_region_451 {
        "region_restricted_451"
    } else if discovered_count > 0 {
        "partial"
    } else {
        "unverified"
    };
    let summary = if saw_retail_currency_pending && verified_count > 0 && ready_count == 0 {
        format!(
            "Discovered {discovered_count} models · {priced_count} priced · {verified_count} live-verified · retail currency setup pending"
        )
    } else {
        format!(
            "Discovered {discovered_count} models · {priced_count} priced · {verified_count} live-verified · {ready_count} ready"
        )
    };
    let _ = state
        .store
        .update_vendor_verification_summary_fenced(
            job.id,
            &lease_owner,
            claim_gen,
            vendor.id,
            vendor.revision,
            verification_status,
            Some(&summary),
        )
        .await;
    let (job_err_code, job_err_cat, job_err_msg) = if let Some((code, category, message)) =
        skipped_limit.filter(|_| final_status == "waiting_verification")
    {
        (Some(code), Some(category), Some(message))
    } else if final_status == "succeeded" && verified_count > 0 && ready_count == 0 {
        if saw_model_missing {
            (
                Some("candidate_model_missing"),
                Some("unknown"),
                Some("Discovered model candidates are missing from routing registration."),
            )
        } else if saw_retail_currency_pending {
            (
                Some("retail_currency_mismatch"),
                Some("retail_pending"),
                Some(
                    "Verified models require platform currency matching before retail publication.",
                ),
            )
        } else if saw_below_cost_retail {
            (
                Some("retail_below_cost"),
                Some("retail_pending"),
                Some("Existing retail price or promotion is below verified purchase cost."),
            )
        } else if saw_manual_retail_pending {
            (
                Some("retail_price_required"),
                Some("retail_pending"),
                Some(
                    "Upstream check and procurement pricing succeeded, but standard retail pricing has not been published yet.",
                ),
            )
        } else {
            (None, None, None)
        }
    } else {
        (None, None, None)
    };
    let _ = state
        .store
        .update_vendor_onboarding_job(
            job.id,
            &lease_owner,
            claim_gen,
            final_status,
            if final_status == "waiting_verification" {
                "bounded_probe"
            } else {
                "done"
            },
            discovered_count,
            priced_count,
            verified_count,
            ready_count,
            missing_pricing_count,
            job_err_code,
            job_err_cat,
            job_err_msg,
            None,
            next_retry_secs,
        )
        .await;
}

/// Execute one bounded automatic recovery pass over isolated `vendor_model_health`
/// and `vendor_cooldowns` rows whose wait window (`unhealthy_until` / `cooldown_until`)
/// has elapsed.
///
/// Strict authorization boundary:
/// - Background automatic recovery NEVER reuses historical one-time probe budgets
///   (`connect`, `reverify`, `rotate_candidate`, `health_probe`) or failed jobs.
/// - Default automatic recovery ONLY executes:
///   1. Free read-only checks (`GET /models`), and
///   2. Verified-free `$0` models (`bound_nanos == 0`) with verifiable hard cap and
///      zero unresolved `dispatched_uncertain` probes on the current revision.
/// - Paid models require a separate expiring HTTP 429 authorization.
///   Other paid recovery needs explicit single-run consent.
/// - Respects upstream `Retry-After` in full (including values > 1 hour) and
///   exponential backoff (`30s -> 2m -> 10m -> 60m`) on deterministic refusals.
/// - Only recovers on `confirmed_verified` execution evidence dispatched strictly
///   after the latest failure.
pub(crate) async fn run_due_health_recovery_pass(state: &AppState) -> usize {
    let Some(cipher) = state.vendor_cipher.as_ref() else {
        return 0;
    };
    let lease_owner = format!("health-recovery-{}", Uuid::new_v4());
    let mut processed = 0usize;
    let mut recovered_any = false;

    if let Ok(due_models) = state
        .store
        .claim_due_model_health_rechecks(&lease_owner, 8)
        .await
    {
        for row in due_models {
            processed += 1;
            let recovered =
                execute_single_model_health_recovery(state, cipher, &lease_owner, &row).await;
            if recovered {
                recovered_any = true;
            }
        }
    }

    if let Ok(due_cooldowns) = state
        .store
        .claim_due_vendor_cooldown_rechecks(&lease_owner, 4)
        .await
    {
        for row in due_cooldowns {
            processed += 1;
            let recovered =
                execute_single_vendor_cooldown_recovery(state, cipher, &lease_owner, &row).await;
            if recovered {
                recovered_any = true;
            }
        }
    }

    if recovered_any {
        super::publication::invalidate_local_snapshot();
    }
    processed
}

async fn execute_single_model_health_recovery(
    state: &AppState,
    cipher: &CredentialCipher,
    lease_owner: &str,
    row: &niu_storage::DueModelHealthRecheck,
) -> bool {
    let next_attempt = row.auto_recheck_attempts.saturating_add(1);
    if let Ok(Some((rem, _until))) = state
        .store
        .active_upstream_retry_after_wait(row.vendor_id, Some(&row.model_alias))
        .await
    {
        let _ = state
            .store
            .reschedule_model_health_recheck(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                &row.status,
                None,
                row.auto_recheck_attempts,
                Some(rem),
            )
            .await;
        return false;
    }
    let Ok(Some(ciphertext)) = state
        .store
        .vendor_credential_ciphertext(row.vendor_id)
        .await
    else {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "credential_unavailable",
            )
            .await;
        return false;
    };
    let Ok(api_key) = cipher.open(row.vendor_id, &ciphertext) else {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "credential_unavailable",
            )
            .await;
        return false;
    };

    // Free read-only pre-check for `not_found` so still-missing models cost $0.
    if row.status == "not_found" {
        match fetch_paginated_catalog(state, &row.adapter, &row.api_base, &api_key).await {
            Ok((entries, complete)) => {
                let present = entries.iter().any(|e| {
                    e.upstream_id == row.upstream_model
                        || e.upstream_id.strip_prefix("models/")
                            == Some(row.upstream_model.as_str())
                        || row.upstream_model.strip_prefix("models/")
                            == Some(e.upstream_id.as_str())
                });
                if complete && !present {
                    let _ = state
                        .store
                        .reschedule_model_health_recheck(
                            row.vendor_id,
                            &row.model_alias,
                            lease_owner,
                            "not_found",
                            Some(404),
                            next_attempt,
                            None,
                        )
                        .await;
                    return false;
                }
            }
            Err(_) => {
                let _ = state
                    .store
                    .reschedule_model_health_recheck(
                        row.vendor_id,
                        &row.model_alias,
                        lease_owner,
                        &row.status,
                        None,
                        next_attempt,
                        None,
                    )
                    .await;
                return false;
            }
        }
    }

    let has_uncertain = state
        .store
        .has_uncertain_probe_on_current_revision(row.vendor_id)
        .await
        .unwrap_or(true);
    if has_uncertain {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "uncertain_stopped",
                "prior_probe_execution_uncertain",
            )
            .await;
        return false;
    }

    let Ok(Some(pricing)) = state
        .store
        .resolve_verified_protocol_probe_pricing(row.vendor_id, &row.model_alias)
        .await
    else {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "verified_pricing_missing",
            )
            .await;
        return false;
    };
    let rates = VerifiedProbeRates::from_verified_protocol_pricing(&pricing);
    let Some(cap) = verifiable_probe_hard_cap(
        &row.adapter,
        &row.api_base,
        &row.upstream_model,
        &rates,
        &rates.currency,
    ) else {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "probe_bound_unverifiable",
            )
            .await;
        return false;
    };
    let Some(bound_nanos) = rates.conservative_probe_bound_nanos(&cap) else {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "probe_bound_unverifiable",
            )
            .await;
        return false;
    };

    // A paid 429 retry needs its own grant. Never use previous probe budgets.
    if bound_nanos > 0 && row.status != "rate_limited" {
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "explicit_paid_probe_authorization_required",
            )
            .await;
        return false;
    }

    let job_lease = format!("auto-recovery-job-{}", Uuid::new_v4());
    let fp = format!(
        "auto_recovery:{}:{}:{}",
        row.vendor_id, row.vendor_revision, row.model_alias
    );
    let input = niu_storage::BeginHealthProbeJobInput {
        expected_model: None,
        vendor_id: row.vendor_id,
        provider_id: pricing.provider_id,
        job_kind: "auto_recovery",
        expected_vendor_revision: Some(row.vendor_revision),
        probe_budget_authorized: true,
        probe_budget_cap_nanos: bound_nanos,
        probe_budget_currency: &rates.currency,
        probe_payer: "platform",
        lease_owner: &job_lease,
        idempotency_key: Uuid::new_v4(),
        request_fingerprint: &fp,
        actor: niu_storage::OperatorAuditActor::Installation,
    };
    let start = if bound_nanos > 0 {
        state
            .store
            .begin_rate_recovery_job(input, lease_owner)
            .await
    } else {
        state.store.begin_health_probe_job(input).await
    };
    let job = match start {
        Ok(niu_storage::HealthProbeJobStart::Created(job)) => job,
        Ok(niu_storage::HealthProbeJobStart::Existing(_)) | Err(_) => {
            let _ = state
                .store
                .mark_model_health_recheck_blocked(
                    row.vendor_id,
                    &row.model_alias,
                    lease_owner,
                    "budget_required",
                    "explicit_paid_probe_authorization_required",
                )
                .await;
            return false;
        }
    };

    let decision = match state
        .store
        .reserve_model_probe_dispatch(
            niu_storage::ReserveJobProbeInput {
                job_id: job.id,
                lease_owner: &job_lease,
                claim_generation: job.claim_generation,
                vendor_id: row.vendor_id,
                provider_id: job.provider_id,
                vendor_revision: row.vendor_revision,
                model_alias: &row.model_alias,
                upstream_model: &row.upstream_model,
                currency: &rates.currency,
                reserved_bound_nanos: bound_nanos,
                rate_snapshot: &rates.probe_snapshot(&cap),
            },
            &row.model_alias,
            row.model_revision,
        )
        .await
    {
        Ok(d) if d != niu_storage::ProbeDispatchDecision::TargetChanged => d,
        _ => {
            let _ = state
                .store
                .finish_protocol_qualification_job(
                    job.id,
                    &job_lease,
                    job.claim_generation,
                    "failed",
                    json!({"reason": "reserve_failed"}),
                    Some("reserve_failed"),
                    Some("unknown"),
                    None,
                )
                .await;
            let _ = state
                .store
                .reschedule_model_health_recheck(
                    row.vendor_id,
                    &row.model_alias,
                    lease_owner,
                    &row.status,
                    None,
                    next_attempt,
                    None,
                )
                .await;
            return false;
        }
    };

    let niu_storage::ProbeDispatchDecision::DispatchNow { expense_id } = decision else {
        let _ = state
            .store
            .finish_protocol_qualification_job(
                job.id,
                &job_lease,
                job.claim_generation,
                "failed",
                json!({"reason": "budget_exhausted"}),
                Some("budget_exhausted"),
                Some("probe_budget"),
                None,
            )
            .await;
        let _ = state
            .store
            .mark_model_health_recheck_blocked(
                row.vendor_id,
                &row.model_alias,
                lease_owner,
                "budget_required",
                "explicit_paid_probe_authorization_required",
            )
            .await;
        return false;
    };

    let outcome = run_single_bounded_probe(
        state,
        expense_id,
        &row.adapter,
        &row.api_base,
        &api_key,
        &row.upstream_model,
        &rates,
        &cap,
    )
    .await;

    if let Err(error) = state
        .store
        .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
            job_id: job.id,
            lease_owner: &job_lease,
            claim_generation: job.claim_generation,
            model_alias: &row.model_alias,
            new_state: outcome.ledger_state,
            http_status: outcome.http_status,
            response_model: outcome.response_model.as_deref(),
            usage_json: outcome.usage.as_ref(),
            actual_cost_nanos: outcome.actual_cost_nanos,
            prompt_tokens: outcome.prompt_tokens,
            cached_input_tokens: outcome.cached_input_tokens,
            completion_tokens: outcome.completion_tokens,
            reasoning_tokens: outcome.reasoning_tokens,
        })
        .await
    {
        tracing::warn!(%error, job_id = %job.id, "Could not settle recovery probe");
        return false;
    }

    let _ = state
        .store
        .finish_protocol_qualification_job(
            job.id,
            &job_lease,
            job.claim_generation,
            if outcome.ledger_state == "confirmed_verified" {
                "succeeded"
            } else {
                "failed"
            },
            json!({
                "model_alias": row.model_alias,
                "ledger_state": outcome.ledger_state,
                "readiness_status": outcome.readiness_status,
                "http_status": outcome.http_status,
                "retry_after_seconds": outcome.retry_after_seconds,
            }),
            if outcome.ledger_state == "confirmed_verified" {
                None
            } else {
                Some(outcome.readiness_status)
            },
            None,
            None,
        )
        .await;

    let retry_after_i32 = outcome
        .retry_after_seconds
        .and_then(|s| i32::try_from(s).ok());
    match outcome.ledger_state {
        "confirmed_verified" => state
            .store
            .record_verified_probe_recovery(niu_storage::VerifiedProbeRecoveryInput {
                vendor_id: row.vendor_id,
                expected_vendor_revision: row.vendor_revision,
                expected_model_revision: row.model_revision,
                model_alias: &row.model_alias,
                expected_upstream_model: &row.upstream_model,
                http_status: outcome.http_status,
                source: "auto_recovery",
                job_id: job.id,
            })
            .await
            .unwrap_or(false),
        "confirmed_not_executed" => {
            if outcome.regional_rejection || outcome.http_status == Some(451) {
                let _ = state
                    .store
                    .mark_model_health_recheck_blocked(
                        row.vendor_id,
                        &row.model_alias,
                        lease_owner,
                        "budget_required",
                        "region_restricted",
                    )
                    .await;
            } else {
                let new_status = match outcome.http_status {
                    Some(403) => "refused",
                    Some(404) => "not_found",
                    Some(429) => "rate_limited",
                    _ => row.status.as_str(),
                };
                let _ = state
                    .store
                    .reschedule_model_health_recheck(
                        row.vendor_id,
                        &row.model_alias,
                        lease_owner,
                        new_status,
                        outcome.http_status,
                        next_attempt,
                        retry_after_i32,
                    )
                    .await;
            }
            false
        }
        _ => {
            let _ = state
                .store
                .mark_model_health_recheck_blocked(
                    row.vendor_id,
                    &row.model_alias,
                    lease_owner,
                    "uncertain_stopped",
                    if outcome.ledger_state == "confirmed_unverified" {
                        "probe_capability_unconfirmed"
                    } else {
                        "probe_execution_uncertain"
                    },
                )
                .await;
            false
        }
    }
}

async fn execute_single_vendor_cooldown_recovery(
    state: &AppState,
    cipher: &CredentialCipher,
    lease_owner: &str,
    row: &niu_storage::DueVendorCooldownRecheck,
) -> bool {
    let next_attempt = row.auto_recheck_attempts.saturating_add(1);
    if let Ok(Some((rem, _until))) = state
        .store
        .active_upstream_retry_after_wait(row.vendor_id, None)
        .await
    {
        let _ = state
            .store
            .reschedule_vendor_cooldown_recheck(
                row.vendor_id,
                lease_owner,
                row.last_failure_http_status,
                row.auto_recheck_attempts,
                Some(rem),
            )
            .await;
        return false;
    }
    let Ok(Some(ciphertext)) = state
        .store
        .vendor_credential_ciphertext(row.vendor_id)
        .await
    else {
        let _ = state
            .store
            .mark_vendor_cooldown_recheck_blocked(
                row.vendor_id,
                lease_owner,
                "budget_required",
                "credential_unavailable",
            )
            .await;
        return false;
    };
    let Ok(api_key) = cipher.open(row.vendor_id, &ciphertext) else {
        let _ = state
            .store
            .mark_vendor_cooldown_recheck_blocked(
                row.vendor_id,
                lease_owner,
                "budget_required",
                "credential_unavailable",
            )
            .await;
        return false;
    };

    // Free read-only credential check first ($0 cost when auth/upstream is still down).
    if fetch_paginated_catalog(state, &row.adapter, &row.api_base, &api_key)
        .await
        .is_err()
    {
        let _ = state
            .store
            .reschedule_vendor_cooldown_recheck(
                row.vendor_id,
                lease_owner,
                row.last_failure_http_status,
                next_attempt,
                None,
            )
            .await;
        return false;
    }

    let has_uncertain = state
        .store
        .has_uncertain_probe_on_current_revision(row.vendor_id)
        .await
        .unwrap_or(true);
    if has_uncertain {
        let _ = state
            .store
            .mark_vendor_cooldown_recheck_blocked(
                row.vendor_id,
                lease_owner,
                "uncertain_stopped",
                "prior_probe_execution_uncertain",
            )
            .await;
        return false;
    }

    // Background automatic cooldown recovery may ONLY dispatch verified-free ($0)
    // models with a verifiable hard cap; paid models stop cleanly at `budget_required`.
    let Ok(models) = state.store.vendor_served_models(row.vendor_id).await else {
        let _ = state
            .store
            .reschedule_vendor_cooldown_recheck(
                row.vendor_id,
                lease_owner,
                row.last_failure_http_status,
                next_attempt,
                None,
            )
            .await;
        return false;
    };
    let mut free_candidate: Option<(
        niu_storage::VendorModelView,
        niu_storage::VerifiedProtocolProbePricing,
        VerifiedProbeRates,
        ProbeHardCap,
    )> = None;
    let mut saw_paid_verifiable = false;
    for model in models {
        if !model.enabled
            || model.capabilities.get("video_schema").is_some()
            || model
                .capabilities
                .get("supports_embeddings")
                .and_then(Value::as_bool)
                == Some(true)
        {
            continue;
        }
        let Ok(Some(pricing)) = state
            .store
            .resolve_verified_protocol_probe_pricing(row.vendor_id, &model.alias)
            .await
        else {
            continue;
        };
        let rates = VerifiedProbeRates::from_verified_protocol_pricing(&pricing);
        let Some(cap) = verifiable_probe_hard_cap(
            &row.adapter,
            &row.api_base,
            &model.upstream_model,
            &rates,
            &rates.currency,
        ) else {
            continue;
        };
        let Some(bound) = rates.conservative_probe_bound_nanos(&cap) else {
            continue;
        };
        if bound == 0 {
            free_candidate = Some((model, pricing, rates, cap));
            break;
        }
        saw_paid_verifiable = true;
    }

    let Some((model, pricing, rates, cap)) = free_candidate else {
        let _ = state
            .store
            .mark_vendor_cooldown_recheck_blocked(
                row.vendor_id,
                lease_owner,
                "budget_required",
                if saw_paid_verifiable {
                    "explicit_paid_probe_authorization_required"
                } else {
                    "no_verifiable_free_model"
                },
            )
            .await;
        return false;
    };

    let job_lease = format!("auto-recovery-cd-{}", Uuid::new_v4());
    let fp = format!(
        "auto_recovery_cooldown:{}:{}:{}",
        row.vendor_id, row.vendor_revision, model.alias
    );
    let job = match state
        .store
        .begin_health_probe_job(niu_storage::BeginHealthProbeJobInput {
            expected_model: None,
            vendor_id: row.vendor_id,
            provider_id: pricing.provider_id,
            job_kind: "auto_recovery",
            expected_vendor_revision: Some(row.vendor_revision),
            probe_budget_authorized: true,
            probe_budget_cap_nanos: 0,
            probe_budget_currency: "USD",
            probe_payer: "platform",
            lease_owner: &job_lease,
            idempotency_key: Uuid::new_v4(),
            request_fingerprint: &fp,
            actor: niu_storage::OperatorAuditActor::Installation,
        })
        .await
    {
        Ok(niu_storage::HealthProbeJobStart::Created(job)) => job,
        Ok(niu_storage::HealthProbeJobStart::Existing(_)) | Err(_) => {
            let _ = state
                .store
                .mark_vendor_cooldown_recheck_blocked(
                    row.vendor_id,
                    lease_owner,
                    "budget_required",
                    "explicit_paid_probe_authorization_required",
                )
                .await;
            return false;
        }
    };

    let decision = match state
        .store
        .reserve_model_probe_dispatch(
            niu_storage::ReserveJobProbeInput {
                job_id: job.id,
                lease_owner: &job_lease,
                claim_generation: job.claim_generation,
                vendor_id: row.vendor_id,
                provider_id: job.provider_id,
                vendor_revision: row.vendor_revision,
                model_alias: &model.alias,
                upstream_model: &model.upstream_model,
                currency: &rates.currency,
                reserved_bound_nanos: 0,
                rate_snapshot: &rates.probe_snapshot(&cap),
            },
            &model.alias,
            model.revision,
        )
        .await
    {
        Ok(d) if d != niu_storage::ProbeDispatchDecision::TargetChanged => d,
        _ => {
            let _ = state
                .store
                .finish_protocol_qualification_job(
                    job.id,
                    &job_lease,
                    job.claim_generation,
                    "failed",
                    json!({"reason": "reserve_failed"}),
                    Some("reserve_failed"),
                    Some("unknown"),
                    None,
                )
                .await;
            let _ = state
                .store
                .reschedule_vendor_cooldown_recheck(
                    row.vendor_id,
                    lease_owner,
                    row.last_failure_http_status,
                    next_attempt,
                    None,
                )
                .await;
            return false;
        }
    };

    let niu_storage::ProbeDispatchDecision::DispatchNow { expense_id } = decision else {
        let _ = state
            .store
            .finish_protocol_qualification_job(
                job.id,
                &job_lease,
                job.claim_generation,
                "failed",
                json!({"reason": "budget_exhausted"}),
                Some("budget_exhausted"),
                Some("probe_budget"),
                None,
            )
            .await;
        let _ = state
            .store
            .mark_vendor_cooldown_recheck_blocked(
                row.vendor_id,
                lease_owner,
                "budget_required",
                "explicit_paid_probe_authorization_required",
            )
            .await;
        return false;
    };

    let outcome = run_single_bounded_probe(
        state,
        expense_id,
        &row.adapter,
        &row.api_base,
        &api_key,
        &model.upstream_model,
        &rates,
        &cap,
    )
    .await;

    if let Err(error) = state
        .store
        .finalize_job_probe_result(niu_storage::FinalizeJobProbeInput {
            job_id: job.id,
            lease_owner: &job_lease,
            claim_generation: job.claim_generation,
            model_alias: &model.alias,
            new_state: outcome.ledger_state,
            http_status: outcome.http_status,
            response_model: outcome.response_model.as_deref(),
            usage_json: outcome.usage.as_ref(),
            actual_cost_nanos: outcome.actual_cost_nanos,
            prompt_tokens: outcome.prompt_tokens,
            cached_input_tokens: outcome.cached_input_tokens,
            completion_tokens: outcome.completion_tokens,
            reasoning_tokens: outcome.reasoning_tokens,
        })
        .await
    {
        tracing::warn!(%error, job_id = %job.id, "Could not settle recovery probe");
        return false;
    }

    let _ = state
        .store
        .finish_protocol_qualification_job(
            job.id,
            &job_lease,
            job.claim_generation,
            if outcome.ledger_state == "confirmed_verified" {
                "succeeded"
            } else {
                "failed"
            },
            json!({
                "model_alias": model.alias,
                "ledger_state": outcome.ledger_state,
                "readiness_status": outcome.readiness_status,
                "http_status": outcome.http_status,
                "retry_after_seconds": outcome.retry_after_seconds,
            }),
            if outcome.ledger_state == "confirmed_verified" {
                None
            } else {
                Some(outcome.readiness_status)
            },
            None,
            None,
        )
        .await;

    let retry_after_i32 = outcome
        .retry_after_seconds
        .and_then(|s| i32::try_from(s).ok());
    match outcome.ledger_state {
        "confirmed_verified" => state
            .store
            .record_verified_probe_recovery(niu_storage::VerifiedProbeRecoveryInput {
                vendor_id: row.vendor_id,
                expected_vendor_revision: row.vendor_revision,
                expected_model_revision: model.revision,
                model_alias: &model.alias,
                expected_upstream_model: &model.upstream_model,
                http_status: outcome.http_status,
                source: "auto_recovery",
                job_id: job.id,
            })
            .await
            .unwrap_or(false),
        "confirmed_not_executed" => {
            let _ = state
                .store
                .reschedule_vendor_cooldown_recheck(
                    row.vendor_id,
                    lease_owner,
                    outcome.http_status,
                    next_attempt,
                    retry_after_i32,
                )
                .await;
            false
        }
        _ => {
            let _ = state
                .store
                .mark_vendor_cooldown_recheck_blocked(
                    row.vendor_id,
                    lease_owner,
                    "uncertain_stopped",
                    if outcome.ledger_state == "confirmed_unverified" {
                        "probe_capability_unconfirmed"
                    } else {
                        "probe_execution_uncertain"
                    },
                )
                .await;
            false
        }
    }
}

/// Periodic background worker that executes due health/cooldown recovery probes
/// (every 15s) and due `waiting_pricing` / `next_check_at` onboarding rechecks
/// (every 60s).
pub(crate) fn spawn_due_rechecks(
    state: &AppState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> Option<tokio::task::JoinHandle<()>> {
    if std::env::var("NIU_DISABLE_CATALOG_SYNC")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
    {
        return None;
    }
    state.vendor_cipher.as_ref()?;
    let state = state.clone();
    Some(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        interval.tick().await;
        let mut tick_count: u64 = 0;
        loop {
            tokio::select! {
                _ = interval.tick() => {}
                _ = shutdown.changed() => break,
            }
            if *shutdown.borrow() {
                break;
            }
            tick_count = tick_count.wrapping_add(1);

            let _ = run_due_health_recovery_pass(&state).await;
            if *shutdown.borrow() {
                break;
            }
            if tick_count % 4 != 1 {
                continue;
            }

            let Ok((due_jobs, due_vendors)) = state.store.list_due_onboarding_rechecks(10).await
            else {
                continue;
            };
            for job_id in due_jobs {
                if *shutdown.borrow() {
                    break;
                }
                execute_onboarding_job(&state, job_id).await;
            }
            let retail_policy = json!({
                "configured_only":true,
                "refresh_due":true,
                "mode": "manual_pending",
                "consent_recorded": false,
            });
            for (vid, rev) in due_vendors {
                if *shutdown.borrow() {
                    break;
                }
                if let Ok(job) = state
                    .store
                    .start_credential_verification_job(
                        niu_storage::StartCredentialVerificationInput {
                            vendor_id: vid,
                            job_id: Uuid::new_v4(),
                            expected_vendor_revision: rev,
                            probe_budget_authorized: false,
                            probe_budget_cap_nanos: 0,
                            probe_budget_currency: "USD",
                            probe_payer: "platform",
                            auto_publish_standard_price: false,
                            retail_publication_consent: false,
                            auto_publish_retail_margin_bps: 0,
                            retail_publication_policy: &retail_policy,
                            idempotency_key: Uuid::new_v4(),
                            actor: niu_storage::OperatorAuditActor::Installation,
                        },
                    )
                    .await
                {
                    execute_onboarding_job(&state, job.id).await;
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_credentials_never_discard_owner_intent() {
        use super::super::api::validate_credential_funding;
        use crate::state::OperatingMode::Resale;
        use niu_storage::VendorAccessScope::{Commercial, Internal, Personal};

        for scope in [None, Some(Commercial), Some(Personal), Some(Internal)] {
            assert!(validate_credential_funding(Resale, Some(Uuid::new_v4()), scope).is_err());
            assert_eq!(
                validate_credential_funding(Resale, None, scope).is_ok(),
                matches!(scope, None | Some(Commercial))
            );
        }
    }

    #[test]
    fn agreement_verification_requires_one_unambiguous_served_model() {
        let model = |alias: &str, upstream: &str| niu_storage::VendorModelView {
            alias: alias.into(),
            upstream_model: upstream.into(),
            vendor_id: Uuid::new_v4(),
            public_catalog: false,
            enabled: true,
            capabilities: json!({}),
            pricing: None,
            revision: 1,
        };
        let rows = [model("shared", "first"), model("second", "shared")];
        assert!(agreement_target(&json!(["shared"]), &rows).is_none());
        assert!(agreement_target(&json!(["second", "first"]), &rows).is_none());
        assert!(agreement_target(&json!(["removed"]), &rows).is_none());
        assert_eq!(
            agreement_target(&json!(["second"]), &rows)
                .unwrap()
                .vendor_id,
            rows[1].vendor_id
        );
    }

    #[test]
    fn verification_reserves_and_settles_the_applicable_context_band() {
        let pricing = niu_storage::VerifiedProtocolProbePricing {
            purchase_request_fee_nanos: 0,
            provider_id: None,
            offer_revision: None,
            currency: "USD".into(),
            prompt_rate: 98000000,
            completion_rate: 196000000,
            cached_prompt_rate: None,
            cache_write_prompt_rate: None,
            reasoning_completion_rate: None,
            context_tiers: vec![niu_storage::ContextPriceTier {
                minimum_input_tokens: "10".into(),
                prompt_rate: "294000000".into(),
                completion_rate: "392000000".into(),
                cached_prompt_rate: None,
                cache_write_prompt_rate: None,
                reasoning_completion_rate: None,
            }],
            source: "provider_offer".into(),
        };
        let rates = VerifiedProbeRates::from_verified_protocol_pricing(&pricing);
        let cap = ProbeHardCap {
            max_prompt_tokens: 64,
            max_output_tokens: 8,
            max_thinking_tokens: 0,
            gemini_disable_thinking: false,
            text_only_modality: false,
        };
        assert_eq!(rates.conservative_probe_bound_nanos(&cap), Some(21952));
        assert_eq!(rates.protocol_cost(33, 2, 0, 0, &json!({})), Some(10486));
        assert_eq!(rates.protocol_cost(9, 2, 0, 0, &json!({})), Some(1274));
    }

    #[test]
    fn seller_and_public_bands_require_exact_matches() {
        assert!(official_service("api.deepseek.com.example.org").is_none());
        assert!(official_service("example.com").is_none());
        let host = "generativelanguage.googleapis.com";
        assert!(public_rates::reviewed(host, "gemini-3.1-pro-preview-latest").is_none());
        let snapshot = public_rates::reviewed(host, "gemini-3.1-pro-preview").unwrap();
        let rate = published_text_rates(None, Some(&snapshot)).unwrap();
        assert_eq!(rate.prompt_rate_per_1m_nanos, 2_000_000_000);
        assert_eq!(rate.context_tiers[0].minimum_input_tokens, "200001");
        assert_eq!(rate.context_tiers[0].completion_rate, "18000000000");
    }

    #[test]
    fn snapshot_resolution_is_exact_and_calendar_checked() {
        for suffix in ["001", "2024-02-29", "20251001"] {
            let full = format!("model-{suffix}");
            assert!(response_model_matches_probed("model", Some(&full)));
            assert!(!response_model_matches_probed(
                &full,
                Some(&format!("{full}-001"))
            ));
        }
        for bad in [
            "model-mini-20241231",
            "model-20250229",
            "model-2024-02-31",
            "model-2024-99-01",
            "model-001-latest",
        ] {
            assert!(!response_model_matches_probed("model", Some(bad)));
        }
    }

    #[test]
    fn official_price_lookup_never_inherits_preview_latest_or_exp_suffixes() {
        let doc = json!({
            "basis": "official_list",
            "prices": [
                {
                    "model": "gemini-2.5-flash",
                    "rates": [
                        {"condition": "paid_standard", "meter": "input_tokens", "amount": "0.30", "currency": "USD", "per_units": 1000000, "unit": "token"},
                        {"condition": "paid_standard", "meter": "output_tokens", "amount": "2.50", "currency": "USD", "per_units": 1000000, "unit": "token"}
                    ],
                    "source_rules": {
                        "explicit_model_ids": ["gemini-2.5-flash"]
                    }
                }
            ]
        });

        assert!(find_official_model_price_json(&doc, "gemini-2.5-flash").is_some());
        assert!(find_official_model_price_json(&doc, "models/gemini-2.5-flash").is_some());
        // preview / latest / exp / undeclared snapshot must not inherit GA price.
        assert!(find_official_model_price_json(&doc, "gemini-2.5-flash-preview-09-2025").is_none());
        assert!(find_official_model_price_json(&doc, "gemini-2.5-flash-latest").is_none());
        assert!(find_official_model_price_json(&doc, "gemini-2.5-flash-exp").is_none());
        assert!(find_official_model_price_json(&doc, "gemini-2.5-flash-001").is_none());
    }

    #[test]
    fn conservative_bound_and_actual_usage_cost_use_exact_integer_rates() {
        let flash_lite_entry = json!({
            "model": "gemini-2.5-flash-lite",
            "rates": [
                {"condition": "paid_standard", "meter": "input_tokens", "amount": "0.10", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard", "meter": "output_tokens", "amount": "0.40", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard", "meter": "cached_input_tokens", "amount": "0.01", "currency": "USD", "per_units": 1000000, "unit": "token"}
            ],
            "source_rules": {
                "model_kind": "generate_text",
                "next_rate_change_at": "2027-01-01T00:00:00Z"
            }
        });
        let fl_rates =
            VerifiedProbeRates::from_official_price_entry(&flash_lite_entry).expect("rates parsed");
        assert!(
            missing_price_meters("gemini", &json!({"promptTokenCount":4}), &fl_rates).is_empty()
        );
        assert!(
            missing_price_meters(
                "openai",
                &json!({"prompt_tokens":4,"completion_tokens":2}),
                &fl_rates
            )
            .is_empty()
        );
        for invalid in [
            json!({"promptTokenCount":4,"cachedContentTokenCount":-1}),
            json!({"promptTokenCount":400}),
        ] {
            assert_eq!(
                missing_price_meters("gemini", &invalid, &fl_rates),
                ["cached_prompt_rate"]
            );
        }
        assert_eq!(fl_rates.effective_until_epoch, Some(1_798_761_600));
        let fl_cap = verifiable_probe_hard_cap(
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.5-flash-lite",
            &fl_rates,
            "USD",
        )
        .expect("flash-lite supports thinkingBudget=0 hard cap");
        assert!(fl_cap.gemini_disable_thinking);
        assert_eq!(fl_cap.max_output_tokens, 8);
        assert_eq!(fl_cap.max_thinking_tokens, 0);
        // Exact bound: (64 * 100M + 8 * 400M) / 1M = 9_600 nanos ($0.0000096).
        let fl_bound = fl_rates.conservative_probe_bound_nanos(&fl_cap).unwrap();
        assert_eq!(fl_bound, 9_600);
        assert!(fl_bound < DEFAULT_PROBE_BUDGET_CAP_NANOS);
        assert_eq!(effective_probe_cap_nanos(true, None), 2_000_000);
        assert_eq!(effective_probe_cap_nanos(true, Some(1_000_000)), 1_000_000);
        assert_eq!(
            effective_probe_cap_nanos(true, Some(10_000_000)),
            10_000_000
        );

        let pro_entry = json!({
            "model": "gemini-2.5-pro",
            "rates": [
                {"condition": "paid_standard_le_200k", "meter": "input_tokens", "amount": "1.25", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard_le_200k", "meter": "output_tokens", "amount": "10.00", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard_le_200k", "meter": "cached_input_tokens", "amount": "0.125", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard_over_200k", "meter": "input_tokens", "amount": "2.50", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard_over_200k", "meter": "output_tokens", "amount": "15.00", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard_over_200k", "meter": "cached_input_tokens", "amount": "0.25", "currency": "USD", "per_units": 1000000, "unit": "token"}
            ]
        });
        let rates =
            VerifiedProbeRates::from_official_price_entry(&pro_entry).expect("rates parsed");
        assert_eq!(rates.currency, "USD");
        assert_eq!(rates.prompt_rate_per_1m_nanos, 1_250_000_000);
        assert_eq!(rates.completion_rate_per_1m_nanos, 10_000_000_000);
        assert_eq!(rates.cached_prompt_rate_per_1m_nanos, Some(125_000_000));
        assert_eq!(rates.context_tiers.len(), 1);
        assert_eq!(rates.context_tiers[0].minimum_input_tokens, "200001");

        // Only direct endpoints with a combined limit can use these probes.
        assert!(
            verifiable_probe_hard_cap(
                "gemini",
                "https://example.org",
                "gemini-2.5-pro",
                &rates,
                "USD"
            )
            .is_none()
        );
        assert!(
            verifiable_probe_hard_cap(
                "gemini",
                "https://generativelanguage.googleapis.com/v1beta",
                "gemini-2.5-pro",
                &rates,
                "USD"
            )
            .is_some()
        );
        assert!(
            verifiable_probe_hard_cap(
                "gemini",
                "https://generativelanguage.googleapis.com/v1beta",
                "gemini-4-carbon",
                &rates,
                "USD"
            )
            .is_some()
        );
        assert!(
            verifiable_probe_hard_cap("openai", "https://api.openai.com/v1", "o3", &rates, "USD")
                .is_some()
        );

        // Multimodal chat-image models get a text-only recovery probe cap so isolated image
        // routes can recover without deadlocking on skipped_unbounded, while pure image-only
        // Imagen models remain excluded from text probes.
        let or_img_cap = verifiable_probe_hard_cap(
            "openrouter",
            "https://openrouter.ai/api/v1",
            "google/gemini-2.5-flash-image",
            &fl_rates,
            "USD",
        )
        .expect("OpenRouter chat-image model gets text-only probe cap");
        assert!(or_img_cap.text_only_modality);
        assert_eq!(or_img_cap.max_output_tokens, 16);

        let or_lite_img_cap = verifiable_probe_hard_cap(
            "openrouter",
            "https://openrouter.ai/api/v1",
            "google/gemini-3.1-flash-lite-image",
            &fl_rates,
            "USD",
        )
        .expect("OpenRouter Gemini 3.1 image model gets text-only probe cap");
        assert!(or_lite_img_cap.text_only_modality);
        assert_eq!(or_lite_img_cap.max_output_tokens, 96);

        let native_img_cap = verifiable_probe_hard_cap(
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.5-flash-image",
            &fl_rates,
            "USD",
        )
        .expect("Native Gemini 2.5 flash image gets text-only probe cap");
        assert!(native_img_cap.text_only_modality);
        assert!(!native_img_cap.gemini_disable_thinking);
        assert_eq!(native_img_cap.max_output_tokens, 16);

        let native_nano_cap = verifiable_probe_hard_cap(
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-nano-banana-3",
            &fl_rates,
            "USD",
        )
        .expect("Native Nano Banana 3 gets text-only probe cap");
        assert!(native_nano_cap.text_only_modality);
        assert_eq!(native_nano_cap.max_output_tokens, 96);

        assert!(
            verifiable_probe_hard_cap(
                "gemini",
                "https://generativelanguage.googleapis.com/v1beta",
                "imagen-4.0-generate-001",
                &fl_rates,
                "USD",
            )
            .is_none(),
            "Pure image-only Imagen models must stay excluded from text probes"
        );

        // Non-USD paid rate must NOT be compared directly against a USD probe cap!
        let mut cny_rates = fl_rates.clone();
        cny_rates.currency = "CNY".to_owned();
        assert!(
            verifiable_probe_hard_cap(
                "openai",
                "https://api.example.com/v1",
                "qwen-plus",
                &cny_rates,
                "USD"
            )
            .is_none()
        );

        // Actual usage cost for 10 prompt + 5 completion (inc. thoughts):
        // (10 * 1_250_000_000 + 5 * 10_000_000_000) / 1_000_000 = 62_500 nanos ($0.0000625)
        let usage = ExtractedProbeUsage {
            prompt_tokens: 10,
            cached_input_tokens: 0,
            completion_tokens: 5,
            reasoning_tokens: 2,
            raw_usage: json!({}),
        };
        assert_eq!(rates.actual_cost_nanos(&usage), Some(62_500));
    }

    #[test]
    fn templated_probe_limits_cover_reasoning_and_preserve_actual_overruns() {
        let model = "qwen/qwen3.8-flash";
        let base = "https://openrouter.ai/api/v1";
        let rates = VerifiedProbeRates::from_official_price_entry(&json!({
            "model": model,
            "rates": [
                {"condition": "paid_standard", "meter": "input_tokens", "amount": "1", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard", "meter": "output_tokens", "amount": "2", "currency": "USD", "per_units": 1000000, "unit": "token"}
            ]
        })).unwrap();
        let cap = verifiable_probe_hard_cap("openrouter", base, model, &rates, "USD").unwrap();
        let reserved = rates.conservative_probe_bound_nanos(&cap).unwrap();
        assert_eq!(reserved, 192_000);
        assert_eq!(rates.probe_snapshot(&cap)["bound_input_tokens"], 128);
        let payload = chat_probe_body("openrouter", base, model, &cap);
        assert_eq!(payload["max_tokens"], cap.max_output_tokens);
        assert_eq!(payload["reasoning"]["enabled"], false);
        assert!(
            payload["messages"][0]["content"]
                .as_str()
                .unwrap()
                .ends_with("/no_think")
        );
        assert!(
            chat_probe_body("openai", "https://api.example.org/v1", model, &cap)
                .get("reasoning")
                .is_none()
        );
        assert!(
            verifiable_probe_hard_cap("openrouter", base, "qwen/qwen3-thinking", &rates, "USD")
                .is_none()
        );
        assert!(cap.covers(Some(69), Some(8), Some(85_000), reserved));
        assert!(!cap.covers(Some(129), Some(1), Some(131_000), reserved));
        assert!(!cap.covers(Some(1), Some(33), Some(67_000), reserved));
        assert!(!cap.covers(Some(1), Some(1), None, reserved));
        assert!(!cap.covers(Some(1), Some(1), Some(reserved + 1), reserved));
        let body = json!({
            "model":model,
            "choices":[{"message":{"role":"assistant","content":"OK"}}],
            "usage":{"prompt_tokens":256,"completion_tokens":2}
        });
        let outcome = evaluate_probe_2xx_response(
            "openrouter",
            model,
            200,
            Some(body.to_string().as_bytes()),
            &rates,
        );
        let outcome = cap.check_evidence(outcome, &rates);
        assert_eq!(outcome.ledger_state, "confirmed_unverified");
        assert_eq!(outcome.readiness_status, "capability_unconfirmed");
        assert_eq!(outcome.actual_cost_nanos, Some(260_000));
    }

    #[test]
    fn probe_2xx_strictly_distinguishes_uncertain_capability_unconfirmed_and_verified() {
        let entry = json!({
            "model": "gemini-2.5-flash",
            "rates": [
                {"condition": "paid_standard", "meter": "input_tokens", "amount": "0.30", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard", "meter": "output_tokens", "amount": "2.50", "currency": "USD", "per_units": 1000000, "unit": "token"}
            ]
        });
        let rates = VerifiedProbeRates::from_official_price_entry(&entry).unwrap();

        // 1. Unparseable 2xx body -> dispatched_uncertain / uncertain (NEVER verified, actual_cost = None)
        let bad_json = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(b"not-json"),
            &rates,
        );
        assert_eq!(bad_json.ledger_state, "dispatched_uncertain");
        assert_eq!(bad_json.readiness_status, "uncertain");
        assert!(bad_json.actual_cost_nanos.is_none());

        // 2. 2xx without usageMetadata -> dispatched_uncertain / uncertain
        let no_usage = json!({
            "modelVersion": "gemini-2.5-flash-001",
            "candidates": [{"content": {"parts": [{"text": "OK"}]}}]
        })
        .to_string();
        let res_no_usage = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(no_usage.as_bytes()),
            &rates,
        );
        assert_eq!(res_no_usage.ledger_state, "dispatched_uncertain");
        assert_eq!(res_no_usage.readiness_status, "uncertain");
        assert!(res_no_usage.actual_cost_nanos.is_none());

        // 3. 2xx with usage but EMPTY candidates -> confirmed_unverified / capability_unconfirmed (cost settled!)
        let empty_cands = json!({
            "modelVersion": "gemini-2.5-flash-001",
            "candidates": [],
            "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 0, "totalTokenCount": 10}
        })
        .to_string();
        let res_empty = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(empty_cands.as_bytes()),
            &rates,
        );
        assert_eq!(res_empty.ledger_state, "confirmed_unverified");
        assert_eq!(res_empty.readiness_status, "capability_unconfirmed");
        assert_eq!(res_empty.actual_cost_nanos, Some(3_000)); // 10 * 300M / 1M

        // 4. 2xx with usage + text, but WRONG modelVersion (`gemini-2.5-flash-lite` instead of `gemini-2.5-flash`)
        let wrong_model = json!({
            "modelVersion": "gemini-2.5-flash-lite",
            "candidates": [{"content": {"parts": [{"text": "OK"}]}}],
            "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 2}
        })
        .to_string();
        let res_wrong = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(wrong_model.as_bytes()),
            &rates,
        );
        assert_eq!(res_wrong.ledger_state, "confirmed_unverified");
        assert_eq!(res_wrong.readiness_status, "capability_unconfirmed");
        assert_eq!(res_wrong.actual_cost_nanos, Some(8_000)); // (10*300M + 2*2500M)/1M

        // 5. 2xx with usage + non-empty text + matching pinned revision (`gemini-2.5-flash-001`) -> confirmed_verified!
        let valid_resp = json!({
            "modelVersion": "gemini-2.5-flash-001",
            "candidates": [{"content": {"parts": [{"text": "OK"}]}}],
            "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 2, "thoughtsTokenCount": 1}
        })
        .to_string();
        let res_ok = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(valid_resp.as_bytes()),
            &rates,
        );
        assert_eq!(res_ok.ledger_state, "confirmed_verified");
        assert_eq!(res_ok.readiness_status, "verified");
        // (10 * 300M + (2 + 1) * 2500M) / 1M = 10_500 nanos!
        assert_eq!(res_ok.actual_cost_nanos, Some(10_500));
        assert_eq!(res_ok.reasoning_tokens, Some(1));
    }

    #[test]
    fn typesafe_probe_and_models_catalog_follow_official_systemone_contract() {
        let probe = build_systemone_probe_payload("jev-1.14.0");
        assert_eq!(probe["model"], "jev-1.14.0");
        assert_eq!(probe["questions"]["is_ok"]["type"], "noul");
        assert!(probe["questions"]["is_ok"]["instructions"].is_string());

        let catalog_doc = json!({
            "models": [
                {
                    "name": "jev-latest",
                    "description": "Most recent stable Jev release",
                    "release_date": "2026-10-14"
                },
                {
                    "name": "jev-1.14.0",
                    "description": "Pinned Jev 1.14.0",
                    "release_date": "2026-10-14"
                }
            ]
        });
        let mut seen = BTreeSet::new();
        let parsed = parse_catalog_page(
            "openai",
            "https://api.typesafe.ai/v1",
            &catalog_doc,
            &mut seen,
        )
        .expect("TypeSafe models array should parse cleanly");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].upstream_id, "jev-latest");
        assert_eq!(parsed[1].upstream_id, "jev-1.14.0");
    }

    #[test]
    fn discovered_gemini_model_omits_tool_opt_outs_and_compiles_with_native_defaults() {
        let entry = DiscoveredCatalogEntry {
            upstream_id: "gemini-4-neon".to_owned(),
            context_length: Some(1_048_576),
            max_output_tokens: Some(65_536),
            supports_generate: true,
            supports_embeddings: false,
        };
        let caps = discovered_model_capabilities("gemini", Some("google"), &entry);
        assert_eq!(caps["supports_generate_content"], true);
        assert_eq!(caps["supports_generate_content_streaming"], true);
        assert!(caps.get("supports_tool_calls").is_none());
        assert!(caps.get("supports_streaming_tool_calls").is_none());
        assert!(caps.get("supports_structured_output").is_none());
        assert_eq!(caps["catalog"]["max_completion_tokens"], 65_536);

        let compiled = make_model(
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta",
            &entry.upstream_id,
            caps,
            None,
        )
        .unwrap();
        assert!(compiled.supports_generate_content);
        assert!(compiled.supports_generate_content_streaming);
        assert!(compiled.supports_tool_calls);
        assert!(compiled.supports_streaming_tool_calls);
        assert!(compiled.supports_structured_output);
        assert_eq!(compiled.effective_max_output_tokens(), 65_536);
        assert!(validate_model("google/gemini-4-neon", compiled).is_ok());
    }

    #[test]
    fn probe_2xx_accepts_non_empty_reasoning_output_across_adapters() {
        let entry = json!({
            "model": "qwen/qwen3.8-flash",
            "rates": [
                {"condition": "paid_standard", "meter": "input_tokens", "amount": "0.10", "currency": "USD", "per_units": 1000000, "unit": "token"},
                {"condition": "paid_standard", "meter": "output_tokens", "amount": "0.40", "currency": "USD", "per_units": 1000000, "unit": "token"}
            ]
        });
        let rates = VerifiedProbeRates::from_official_price_entry(&entry).unwrap();

        // OpenRouter/OpenAI reasoning-only response (`content: ""`, non-empty `reasoning`)
        let or_reasoning = json!({
            "model": "qwen/qwen3.8-flash",
            "choices": [{"message": {"role": "assistant", "content": "", "reasoning": "Thinking step..."}}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 4}
        })
        .to_string();
        let res_or = evaluate_probe_2xx_response(
            "openrouter",
            "qwen/qwen3.8-flash",
            200,
            Some(or_reasoning.as_bytes()),
            &rates,
        );
        assert_eq!(res_or.ledger_state, "confirmed_verified");
        assert_eq!(res_or.readiness_status, "verified");

        // OpenAI-compatible `reasoning_content` (DeepSeek/GLM style)
        let ds_reasoning = json!({
            "model": "deepseek/deepseek-v4-flash",
            "choices": [{"message": {"role": "assistant", "content": null, "reasoning_content": "Let me reply OK."}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5}
        })
        .to_string();
        let res_ds = evaluate_probe_2xx_response(
            "openrouter",
            "deepseek/deepseek-v4-flash",
            200,
            Some(ds_reasoning.as_bytes()),
            &rates,
        );
        assert_eq!(res_ds.ledger_state, "confirmed_verified");
        assert_eq!(res_ds.readiness_status, "verified");

        // OpenRouter `reasoning_details` array
        let details_reasoning = json!({
            "model": "z-ai/glm-5.3",
            "choices": [{"message": {"role": "assistant", "content": "", "reasoning_details": [{"type": "reasoning.text", "text": "Step 1"}]}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 3}
        })
        .to_string();
        let res_details = evaluate_probe_2xx_response(
            "openrouter",
            "z-ai/glm-5.3",
            200,
            Some(details_reasoning.as_bytes()),
            &rates,
        );
        assert_eq!(res_details.ledger_state, "confirmed_verified");
        assert_eq!(res_details.readiness_status, "verified");

        // Anthropic thinking-only block
        let ant_thinking = json!({
            "model": "claude-sonnet-5",
            "content": [{"type": "thinking", "thinking": "Evaluating probe"}],
            "usage": {"input_tokens": 10, "output_tokens": 4}
        })
        .to_string();
        let res_ant = evaluate_probe_2xx_response(
            "anthropic",
            "claude-sonnet-5",
            200,
            Some(ant_thinking.as_bytes()),
            &rates,
        );
        assert_eq!(res_ant.ledger_state, "confirmed_verified");
        assert_eq!(res_ant.readiness_status, "verified");

        // Gemini thought-only part
        let gem_thought = json!({
            "modelVersion": "gemini-2.5-flash-001",
            "candidates": [{"content": {"parts": [{"thought": true, "text": "Quick thought"}]}}],
            "usageMetadata": {"promptTokenCount": 10, "candidatesTokenCount": 2, "thoughtsTokenCount": 2}
        })
        .to_string();
        let res_gem = evaluate_probe_2xx_response(
            "gemini",
            "gemini-2.5-flash",
            200,
            Some(gem_thought.as_bytes()),
            &rates,
        );
        assert_eq!(res_gem.ledger_state, "confirmed_verified");
        assert_eq!(res_gem.readiness_status, "verified");

        // Truly empty content + empty reasoning still fails as capability_unconfirmed
        let empty = json!({
            "model": "qwen/qwen3.8-flash",
            "choices": [{"message": {"role": "assistant", "content": "  ", "reasoning": ""}}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 0}
        })
        .to_string();
        let res_empty = evaluate_probe_2xx_response(
            "openrouter",
            "qwen/qwen3.8-flash",
            200,
            Some(empty.as_bytes()),
            &rates,
        );
        assert_eq!(res_empty.ledger_state, "confirmed_unverified");
        assert_eq!(res_empty.readiness_status, "capability_unconfirmed");
    }
}
