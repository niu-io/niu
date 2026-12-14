//! Unified authorized commercial selling policies API (R1 / .66 / .59).
//!
//! Surfaces genuine proposals ONLY when discovered models with verified procurement
//! lack commercial selling authorization, persists explicit platform-standard or
//! workspace-scoped selling policies with `Idempotency-Key` protection, and wakes
//! background reconciliation immediately (non-blocking `201`).

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use niu_storage::NewCommercialSellingPolicy;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    error::ApiError,
    providers::procurement_terms::{format_nanos_per_million, parse_decimal_to_nanos_per_million},
    state::{AdminAuthorization, AppState},
};

fn actor_label(auth: &AdminAuthorization) -> String {
    match auth {
        AdminAuthorization::Installation => "installation".to_owned(),
        AdminAuthorization::Operator(op) => format!("operator:{}", op.id),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSellingPolicyInput {
    /// `"workspace"` or `"platform_standard"`
    pub scope_type: String,
    /// Target workspace (`project_id`) when `scope_type = "workspace"`
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    /// Optional organization_id (validated against workspace if supplied)
    #[serde(default)]
    pub organization_id: Option<Uuid>,
    /// Optional provider_id scope (omitted = applies across providers)
    #[serde(default)]
    pub provider_id: Option<Uuid>,
    /// `"standard_text"`, `"models"`, or `"all_discovered_account"`
    #[serde(default)]
    pub scope_kind: Option<String>,
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// `"workspace_waiver"`, `"pass_through_verified_upstream"`, `"verified_publisher_list"`, or `"fixed_rate"`
    pub rule_kind: String,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub prompt_rate_per_million: Option<String>,
    #[serde(default)]
    pub completion_rate_per_million: Option<String>,
    #[serde(default)]
    pub effective_from: Option<String>,
    #[serde(default)]
    pub effective_until: Option<String>,
    #[serde(default)]
    pub statement_summary: Option<String>,
}

/// List active selling policies and genuine proposals for models currently missing selling authorization.
/// ```openapi
/// {
///   "path": "/api/v1/admin/pricing/policies",
///   "method": "get",
///   "operation": {
///     "operationId": "listCommercialSellingPolicies",
///     "tags": ["Pricing"],
///     "summary": "List authorized commercial selling policies and genuine missing-authorization proposals",
///     "description": "Platform administration only. Returns active platform-standard and workspace-scoped selling policies plus genuine proposals ONLY when verified models genuinely lack selling authorization. Never seeds default tariffs or exposes procurement costs to customers.",
///     "security": [{"bearerAuth": []}],
///     "responses": {
///       "200": { "description": "Active selling policies, genuine proposals, and selectable workspaces." },
///       "401": { "description": "Unauthorized." },
///       "403": { "description": "Platform administration required." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let policies = state
        .store
        .list_commercial_selling_policies()
        .await
        .map_err(ApiError::from_store)?;
    let blocked = state
        .store
        .list_models_awaiting_selling_authorization(None)
        .await
        .map_err(ApiError::from_store)?;
    let workspaces = state
        .store
        .list_workspaces_for_selling_authorization()
        .await
        .map_err(ApiError::from_store)?;
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());

    // Group genuinely unpriced verified models into clear, actionable proposals (R1 172–179).
    let mut zero_fee_models = Vec::new();
    let mut paid_models = Vec::new();
    for m in &blocked {
        let entry = json!({
            "provider_id": m.provider_id,
            "provider_name": m.provider_name,
            "provider_slug": m.provider_slug,
            "canonical_model_id": m.canonical_model_id,
            "display_name": m.display_name,
            "currency": m.currency,
            "offer_prompt_per_million": format_nanos_per_million(m.offer_prompt_rate),
            "offer_completion_per_million": format_nanos_per_million(m.offer_completion_rate),
            "is_standard_text": m.is_standard_text,
        });
        if m.offer_prompt_rate == 0 && m.offer_completion_rate == 0 {
            zero_fee_models.push(entry);
        } else {
            paid_models.push(entry);
        }
    }

    let mut proposals: Vec<Value> = Vec::new();
    if !zero_fee_models.is_empty() {
        proposals.push(json!({
            "kind": "workspace_waiver",
            "scope_type": "workspace",
            "rule_kind": "workspace_waiver",
            "currency": platform_currency,
            "existing_prices_unchanged": true,
            "models": zero_fee_models,
        }));
    }
    if !paid_models.is_empty() {
        proposals.push(json!({
            "kind": "standard_text_selling",
            "scope_type": "workspace",
            "rule_kind": "pass_through_verified_upstream",
            "currency": platform_currency,
            "existing_prices_unchanged": true,
            "models": paid_models,
        }));
    }

    let mut enriched_policies: Vec<Value> = Vec::with_capacity(policies.len());
    for policy in &policies {
        let (effective_state, covered_models, callable_models) = if policy.status == "active" {
            state
                .store
                .selling_policy_live_status(policy)
                .await
                .unwrap_or_else(|_| ("active".to_owned(), Vec::new(), Vec::new()))
        } else {
            (policy.status.clone(), Vec::new(), Vec::new())
        };
        let mut val = serde_json::to_value(policy).unwrap_or_else(|_| json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("effective_state".to_owned(), json!(effective_state));
            obj.insert("covered_models".to_owned(), json!(covered_models));
            obj.insert("callable_models".to_owned(), json!(callable_models));
        }
        enriched_policies.push(val);
    }

    Ok(Json(json!({
        "data": enriched_policies,
        "proposals": proposals,
        "workspaces": workspaces,
        "platform_currency": platform_currency,
    })))
}

/// Authorize and persist a commercial selling policy, waking covered models immediately.
/// ```openapi
/// {
///   "path": "/api/v1/admin/pricing/policies",
///   "method": "post",
///   "operation": {
///     "operationId": "createCommercialSellingPolicy",
///     "tags": ["Pricing"],
///     "summary": "Authorize a platform-standard or workspace-scoped selling policy",
///     "description": "Platform administration only. Persists an explicit selling authorization atomically with Idempotency-Key deduplication, wakes covered models for automatic tariff materialization, bounded live verification, and routing publication, and returns 201 immediately. Workspace waivers are strictly scoped to one workspace and apply only to contractually verified zero-upstream-fee models; never creates a globally free price.",
///     "security": [{"bearerAuth": []}],
///     "requestBody": {
///       "required": true,
///       "content": { "application/json": { "schema": { "type": "object" } } }
///     },
///     "responses": {
///       "201": { "description": "Selling policy authorized and reconciliation queued." },
///       "400": { "description": "Invalid scope, rule kind, or missing workspace." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateSellingPolicyInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    if !matches!(input.scope_type.as_str(), "workspace" | "platform_standard") {
        return Err(ApiError::invalid_request(
            "scope_type must be 'workspace' or 'platform_standard'.",
        ));
    }
    if !matches!(
        input.rule_kind.as_str(),
        "workspace_waiver"
            | "pass_through_verified_upstream"
            | "verified_publisher_list"
            | "fixed_rate"
    ) {
        return Err(ApiError::invalid_request("Unsupported rule_kind."));
    }
    if input.scope_type == "platform_standard" && input.rule_kind == "workspace_waiver" {
        return Err(ApiError::invalid_request(
            "Workspace waivers cannot be applied as a global platform standard price; specify a workspace.",
        ));
    }

    let (org_id, proj_id, target_label) = if input.scope_type == "workspace" {
        let ws_id = input.workspace_id.ok_or_else(|| {
            ApiError::invalid_request("workspace_id is required when scope_type is 'workspace'.")
        })?;
        let target = state
            .store
            .resolve_workspace_selling_target(ws_id)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(|| ApiError::invalid_request("Selected workspace was not found."))?;
        if let Some(req_org) = input.organization_id
            && req_org != target.organization_id
        {
            return Err(ApiError::invalid_request(
                "Selected workspace does not belong to the specified organization.",
            ));
        }
        (
            Some(target.organization_id),
            Some(target.project_id),
            target.project_name,
        )
    } else {
        (None, None, "Platform standard".to_owned())
    };

    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());
    let currency = input
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()))
        .unwrap_or(platform_currency);

    let fixed_prompt_rate = input
        .prompt_rate_per_million
        .as_deref()
        .and_then(parse_decimal_to_nanos_per_million);
    let fixed_completion_rate = input
        .completion_rate_per_million
        .as_deref()
        .and_then(parse_decimal_to_nanos_per_million);
    if input.rule_kind == "fixed_rate"
        && (fixed_prompt_rate.is_none() || fixed_completion_rate.is_none())
    {
        return Err(ApiError::invalid_request(
            "fixed_rate requires valid prompt_rate_per_million and completion_rate_per_million.",
        ));
    }

    let (model_scope_key, model_scope) = match input.scope_kind.as_deref() {
        Some("models") => {
            let mut sorted: Vec<String> = input
                .models
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            sorted.sort();
            sorted.dedup();
            if sorted.is_empty() {
                return Err(ApiError::invalid_request(
                    "Provide at least one model ID when scope_kind is 'models'.",
                ));
            }
            let key = if sorted.len() == 1 {
                format!("model:{}", sorted[0])
            } else {
                use sha2::{Digest, Sha256};
                let hash = format!("{:x}", Sha256::digest(sorted.join(",").as_bytes()));
                format!("models:{}", &hash[..16])
            };
            (key, json!({ "kind": "models", "models": sorted }))
        }
        Some("all_discovered_account") => {
            if input.rule_kind == "workspace_waiver" {
                return Err(ApiError::invalid_request(
                    "Workspace waivers must specify exact models rather than all discovered account models.",
                ));
            }
            (
                "all_discovered_account".to_owned(),
                json!({ "kind": "all_discovered_account" }),
            )
        }
        Some("standard_text") => {
            if input.rule_kind == "workspace_waiver" {
                return Err(ApiError::invalid_request(
                    "Workspace waivers must specify scope_kind='models' with exact model IDs rather than a broad text class.",
                ));
            }
            (
                "modality:standard_text".to_owned(),
                json!({ "kind": "standard_text" }),
            )
        }
        None => {
            if input.rule_kind == "workspace_waiver" {
                return Err(ApiError::invalid_request(
                    "Workspace waivers require scope_kind='models' with an explicit list of current models.",
                ));
            }
            (
                "modality:standard_text".to_owned(),
                json!({ "kind": "standard_text" }),
            )
        }
        Some(_) => {
            return Err(ApiError::invalid_request(
                "Unsupported scope_kind; specify 'models' or 'standard_text'.",
            ));
        }
    };

    let statement_summary = input
        .statement_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| match input.rule_kind.as_str() {
            "workspace_waiver" => {
                format!("{target_label}: authorized $0.00 waiver for verified zero-fee models")
            }
            "pass_through_verified_upstream" => {
                format!("{target_label}: pays verified upstream charge for newly added models")
            }
            "verified_publisher_list" => {
                "Standard selling price follows verified official publisher list rates for newly added standard text models".to_owned()
            }
            _ => format!("{target_label}: authorized fixed selling rate"),
        });

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 120)
        .map(str::to_owned);

    let saved = state
        .store
        .save_commercial_selling_policy(&NewCommercialSellingPolicy {
            scope_type: input.scope_type,
            organization_id: org_id,
            project_id: proj_id,
            provider_id: input.provider_id,
            account_scope_key: None,
            model_scope_key,
            model_scope,
            rule_kind: input.rule_kind,
            currency,
            fixed_prompt_rate,
            fixed_completion_rate,
            allow_overwrite_existing: false,
            effective_from: input.effective_from,
            effective_until: input.effective_until,
            statement_summary,
            idempotency_key,
            authorized_by_actor: actor_label(&auth),
        })
        .await
        .map_err(ApiError::from_store)?;

    let audit_actor = match &auth {
        crate::state::AdminAuthorization::Installation => {
            niu_storage::OperatorAuditActor::Installation
        }
        crate::state::AdminAuthorization::Operator(op) => {
            niu_storage::OperatorAuditActor::Operator(op.id)
        }
    };
    crate::vendors::discovery::materialize_selling_policy_for_ready_models(
        &state,
        &saved,
        audit_actor,
    )
    .await;
    state.discovery_notify.notify_one();

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "data": saved,
            "reconcile_queued": true,
        })),
    ))
}

/// Revoke an active selling policy without altering existing published tariffs or running service.
/// ```openapi
/// {
///   "path": "/api/v1/admin/pricing/policies/{policy}",
///   "method": "delete",
///   "operation": {
///     "operationId": "revokeCommercialSellingPolicy",
///     "tags": ["Pricing"],
///     "summary": "Revoke an authorized selling policy without harming existing service",
///     "description": "Platform administration only. Marks the policy revoked for future models while keeping all already-published standard and workspace tariffs intact.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       { "name": "policy", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "responses": {
///       "200": { "description": "Policy revoked." },
///       "404": { "description": "Active policy not found." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(policy): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let updated = state
        .store
        .update_commercial_selling_policy_status(policy, "revoked")
        .await
        .map_err(ApiError::from_store)?;
    if !updated {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "data": { "id": policy, "status": "revoked" } })))
}
