use crate::{
    config::{AppConfig, ModelConfig, RoutePricing, ServerConfig},
    error::ApiError,
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Effective output token limit for a model route, derived from explicit
/// `pricing.max_output_tokens` when set, otherwise `catalog.max_completion_tokens`,
/// otherwise a sensible modern fallback (16,384) instead of legacy 4,096.
pub(crate) fn effective_max_output_tokens(model: &ModelConfig) -> i64 {
    model.effective_max_output_tokens()
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Capabilities {
    catalog: crate::catalog_metadata::CatalogMetadata,
    video_schema: Option<niu_media::VideoSchema>,
    provider_assets: Option<ProviderAssetCapabilities>,
    supports_embeddings: bool,
    supports_embedding_dimensions: bool,
    supports_embedding_base64: bool,
    supports_tool_calls: Option<bool>,
    supports_streaming_tool_calls: Option<bool>,
    supports_structured_output: Option<bool>,
    supports_responses: Option<bool>,
    supports_messages: Option<bool>,
    supports_messages_streaming: Option<bool>,
    supports_messages_tools: Option<bool>,
    supports_messages_streaming_tools: Option<bool>,
    supports_generate_content: bool,
    supports_generate_content_streaming: bool,
    supports_decisions: Option<bool>,
}

/// Explicit protocol capability, not asset readiness or Provider qualification.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProviderAssetCapabilities {
    channel: ProviderAssetChannel,
}

#[derive(Clone, Deserialize, Serialize)]
enum ProviderAssetChannel {
    #[serde(rename = "fastrouter-actions-v1")]
    FastRouterActionsV1,
}

pub(crate) struct ResolvedModel {
    pub route_generation: Option<i64>,
    pub managed_route: Option<niu_storage::ManagedRouteSnapshot>,
    pub model: ModelConfig,
    pub api_key: String,
    pub personal_route: Option<niu_storage::VendorRoute>,
    pub pooled_key_count: usize,
}

#[derive(Default)]
struct VendorCredentialCache {
    entries: std::collections::HashMap<(usize, uuid::Uuid, Vec<u8>), String>,
    order: std::collections::VecDeque<(usize, uuid::Uuid, Vec<u8>)>,
}

fn open_vendor_credential(
    cipher: &std::sync::Arc<crate::vendors::crypto::CredentialCipher>,
    vendor_id: uuid::Uuid,
    ciphertext: &[u8],
) -> Result<String, ApiError> {
    static CACHE: std::sync::LazyLock<std::sync::Mutex<VendorCredentialCache>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(VendorCredentialCache::default()));
    let key = (
        std::sync::Arc::as_ptr(cipher) as usize,
        vendor_id,
        ciphertext.to_vec(),
    );
    if let Ok(cache) = CACHE.lock()
        && let Some(cached) = cache.entries.get(&key)
    {
        return Ok(cached.clone());
    }
    let api_key = cipher
        .open(vendor_id, ciphertext)
        .map_err(|_| ApiError::unavailable())?;
    if let Ok(mut cache) = CACHE.lock()
        && !cache.entries.contains_key(&key)
    {
        while cache.entries.len() >= 512 {
            if let Some(evicted) = cache.order.pop_front() {
                cache.entries.remove(&evicted);
            } else {
                break;
            }
        }
        cache.order.push_back(key.clone());
        cache.entries.insert(key, api_key.clone());
    }
    Ok(api_key)
}

pub(crate) async fn require_selectable_credential(
    state: &AppState,
    vendor: uuid::Uuid,
) -> Result<(), ApiError> {
    if state
        .store
        .vendor_is_cooling_down(vendor)
        .await
        .map_err(ApiError::from_store)?
    {
        tracing::debug!(
            reason = "upstream_credential_cooldown",
            "Credential unavailable for new selection"
        );
        return Err(ApiError::credential_cooldown());
    }
    Ok(())
}

pub(crate) async fn resolve_scoped_model(
    state: &AppState,
    organization_id: uuid::Uuid,
    alias: &str,
    protocol: crate::guardrails::input::Protocol,
    requirements: Option<&crate::config::ModelRequirements>,
) -> Result<ResolvedModel, ApiError> {
    resolve_scoped_model_excluding(state, organization_id, alias, protocol, requirements, &[]).await
}

pub(crate) async fn resolve_scoped_model_excluding(
    state: &AppState,
    organization_id: uuid::Uuid,
    alias: &str,
    protocol: crate::guardrails::input::Protocol,
    requirements: Option<&crate::config::ModelRequirements>,
    excluded_vendors: &[uuid::Uuid],
) -> Result<ResolvedModel, ApiError> {
    if let Some(published) = super::publication::snapshot(state).await? {
        return resolve_published(
            state,
            &published,
            Some(organization_id),
            alias,
            Some(&protocol),
            requirements,
            excluded_vendors,
        )
        .await;
    }
    if let Some(pool) = state
        .store
        .model_route_pool(alias)
        .await
        .map_err(ApiError::from_store)?
    {
        return resolve_pool(
            state,
            Some(organization_id),
            pool,
            Some(&protocol),
            requirements,
            excluded_vendors,
        )
        .await;
    }
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    // Canonical cross-provider multi-source selection:
    // Inspect all enabled commercial routes sharing this exact alias OR canonical public_model_id,
    // ranked by offer readiness and lowest effective agreement-adjusted cost, filtering by live
    // health, exclusions, protocol compatibility, and request capability requirements.
    if !allow_internal {
        let canonical_aliases = state
            .store
            .list_canonical_commercial_aliases(alias)
            .await
            .map_err(ApiError::from_store)?;
        if canonical_aliases.len() > 1
            || (canonical_aliases.len() == 1 && canonical_aliases[0] != alias)
        {
            let allow_chat_reasoning_passthrough = protocol
                == crate::guardrails::input::Protocol::Chat
                && requirements.is_some_and(|req| req.reasoning);
            let relaxed_requirements = allow_chat_reasoning_passthrough
                .then(|| requirements.map(crate::config::ModelRequirements::without_reasoning))
                .flatten();
            let mut last_err: Option<ApiError> = None;
            let mut reasoning_fallback: Option<ResolvedModel> = None;
            for candidate_alias in &canonical_aliases {
                let Some(selection) = state
                    .store
                    .resolve_pooled_vendor_route(candidate_alias, excluded_vendors)
                    .await
                    .map_err(ApiError::from_store)?
                else {
                    continue;
                };
                match finish_commercial_pooled_selection(state, selection).await {
                    Ok(resolved) => {
                        if !supports_protocol(&resolved.model, &protocol) {
                            continue;
                        }
                        if requirements.is_none_or(|req| req.allows(&resolved.model)) {
                            return Ok(resolved);
                        }
                        if reasoning_fallback.is_none()
                            && relaxed_requirements
                                .as_ref()
                                .is_some_and(|relaxed| relaxed.allows(&resolved.model))
                        {
                            reasoning_fallback = Some(resolved);
                        }
                    }
                    Err(err) => {
                        if err.is_region_unavailable() {
                            return Err(err);
                        }
                        last_err = Some(err);
                    }
                }
            }
            if let Some(resolved) = reasoning_fallback {
                return Ok(resolved);
            }
            if let Some(err) = last_err {
                return Err(err);
            }
        }
    }
    if let Some(selection) = state
        .store
        .resolve_pooled_vendor_route(alias, excluded_vendors)
        .await
        .map_err(ApiError::from_store)?
    {
        if selection.route.personal_organization_id.is_some() {
            let route = selection.route;
            let access_scope = route.access_scope();
            let visible = match access_scope {
                niu_storage::VendorAccessScope::Internal if allow_internal => true,
                _ => route.personal_organization_id == Some(organization_id),
            };
            if !visible || !route.model.enabled || selection.all_disabled {
                return Err(ApiError::not_found());
            }
            if selection.all_excluded {
                return Err(ApiError::route_pool_unavailable());
            }
            if selection.all_cooling_down {
                tracing::debug!(
                    reason = "upstream_credential_cooldown",
                    "Credential unavailable for new selection"
                );
                return Err(ApiError::credential_cooldown_with_retry_after(
                    selection
                        .cooldown_retry_after_seconds
                        .and_then(|s| u32::try_from(s).ok()),
                ));
            }
            if let Some(ref excl) = selection.all_unhealthy {
                return Err(ApiError::upstream_model_health_error(excl));
            }
            reject_video_text_route(&route)?;
            let cipher = state
                .vendor_cipher
                .as_ref()
                .ok_or_else(ApiError::unavailable)?;
            let api_key =
                open_vendor_credential(cipher, route.vendor.id, &route.credential_ciphertext)?;
            let mut model = stored_model(&route)?;
            // Personal upstream charges are not Niu customer or Supplier prices.
            model.pricing = None;
            model.public_catalog = false;
            return Ok(ResolvedModel {
                route_generation: None,
                managed_route: Some(niu_storage::ManagedRouteSnapshot::from(&route)),
                model,
                api_key,
                personal_route: Some(route),
                pooled_key_count: selection.pool_size,
            });
        }
        return finish_commercial_pooled_selection(state, selection).await;
    }
    if !excluded_vendors.is_empty() {
        return Err(ApiError::route_pool_unavailable());
    }
    resolve_static_model(state, alias)
}

pub(crate) fn rule_conditions_match(
    conditions: &niu_storage::RoutePoolRuleConditions,
    protocol: Option<&crate::guardrails::input::Protocol>,
    requirements: Option<&crate::config::ModelRequirements>,
) -> bool {
    use crate::guardrails::input::Protocol;
    if let Some(expected_protocol) = &conditions.protocol {
        let actual = match protocol {
            Some(Protocol::Chat) => Some("chat"),
            Some(Protocol::Responses) => Some("responses"),
            Some(Protocol::Messages) => Some("messages"),
            Some(Protocol::GenerateContent) => Some("generate_content"),
            Some(Protocol::Embeddings) => Some("embeddings"),
            _ => None,
        };
        if actual != Some(expected_protocol.as_str()) {
            return false;
        }
    }
    if let Some(expected) = conditions.streaming {
        let actual = requirements
            .is_some_and(|r| r.streaming || r.messages_streaming || r.generate_content_streaming);
        if actual != expected {
            return false;
        }
    }
    if let Some(expected) = conditions.vision {
        let actual = requirements.is_some_and(|r| r.vision);
        if actual != expected {
            return false;
        }
    }
    if let Some(expected) = conditions.tools {
        let actual = requirements.is_some_and(|r| r.tools || r.messages_tools);
        if actual != expected {
            return false;
        }
    }
    if let Some(expected) = conditions.structured_output {
        let actual = requirements.is_some_and(|r| r.structured_output);
        if actual != expected {
            return false;
        }
    }
    if let Some(expected) = conditions.reasoning {
        let actual = requirements.is_some_and(|r| r.reasoning);
        if actual != expected {
            return false;
        }
    }
    if let Some(min_in) = conditions.min_input_tokens
        && !requirements
            .and_then(|r| r.estimated_input_tokens)
            .is_some_and(|tokens| tokens >= min_in)
    {
        return false;
    }
    if let Some(max_in) = conditions.max_input_tokens
        && !requirements
            .and_then(|r| r.estimated_input_tokens)
            .is_some_and(|tokens| tokens <= max_in)
    {
        return false;
    }
    if let Some(min_out) = conditions.min_output_tokens
        && !requirements
            .and_then(|r| r.requested_output_tokens)
            .is_some_and(|tokens| tokens >= min_out)
    {
        return false;
    }
    if let Some(max_out) = conditions.max_output_tokens
        && !requirements
            .and_then(|r| r.requested_output_tokens)
            .is_some_and(|tokens| tokens <= max_out)
    {
        return false;
    }
    true
}

pub(crate) fn select_pool_rule_candidates<'a>(
    pool: &'a niu_storage::ModelRoutePool,
    protocol: Option<&crate::guardrails::input::Protocol>,
    requirements: Option<&crate::config::ModelRequirements>,
) -> Result<
    (
        &'a [niu_storage::RoutePoolCandidate],
        Option<&'a niu_storage::RoutePoolRule>,
    ),
    ApiError,
> {
    for rule in &pool.rules {
        if !rule.enabled {
            continue;
        }
        if rule_conditions_match(&rule.conditions, protocol, requirements) {
            return Ok((&rule.candidates, Some(rule)));
        }
    }
    match pool.default_action {
        niu_storage::RoutePoolDefaultAction::Candidates => Ok((&pool.candidates, None)),
        niu_storage::RoutePoolDefaultAction::Reject => Err(ApiError::route_pool_unavailable()),
    }
}

// Only candidate-priced commercial pools need this additional lookup. The
// admission transaction still pins the selected tariff and guards revocation.
async fn candidate_prices(
    state: &AppState,
    pool: &niu_storage::ModelRoutePool,
    organization: Option<uuid::Uuid>,
    requirements: Option<&crate::config::ModelRequirements>,
) -> Result<Option<BTreeMap<String, serde_json::Value>>, ApiError> {
    if pool.organization_id.is_some()
        || pool.billing_mode != niu_storage::RoutePoolBillingMode::CandidateTariff
        || state.operating_mode == crate::state::OperatingMode::Internal
    {
        return Ok(None);
    }
    let (mode, units) = state
        .store
        .customer_unit_model_prices()
        .await
        .map_err(ApiError::from_store)?;
    if mode == "credits" {
        return Ok(Some(units));
    }
    let prices = if let (Some(organization_id), Some(project_id)) =
        (organization, requirements.and_then(|r| r.project_id))
    {
        state
            .store
            .customer_model_prices(niu_storage::TenantScope {
                organization_id,
                project_id,
            })
            .await
    } else {
        state.store.public_standard_text_prices().await
    }
    .map_err(ApiError::from_store)?;
    Ok(Some(prices))
}

async fn resolve_pool(
    state: &AppState,
    organization: Option<uuid::Uuid>,
    pool: niu_storage::ModelRoutePool,
    protocol: Option<&crate::guardrails::input::Protocol>,
    requirements: Option<&crate::config::ModelRequirements>,
    excluded_vendors: &[uuid::Uuid],
) -> Result<ResolvedModel, ApiError> {
    if !pool.enabled
        || pool
            .organization_id
            .is_some_and(|owner| Some(owner) != organization)
        || pool
            .project_id
            .is_some_and(|proj| requirements.and_then(|r| r.project_id) != Some(proj))
    {
        return Err(ApiError::not_found());
    }
    let prices = candidate_prices(state, &pool, organization, requirements).await?;
    let (active_candidates, _) = select_pool_rule_candidates(&pool, protocol, requirements)?;
    let eligibility = state
        .store
        .route_registry_live_eligibility()
        .await
        .map_err(ApiError::from_store)?;
    let mut eligible = Vec::new();
    let mut reasoning_passthrough_fallback = Vec::new();
    let mut rate_limited_wait: Option<niu_storage::ModelHealthExclusion> = None;
    let mut cooldown_wait: Option<Option<i32>> = None;
    let mut other_health_excl: Option<niu_storage::ModelHealthExclusion> = None;
    let allow_chat_reasoning_passthrough = pool.provider_managed
        && protocol == Some(&crate::guardrails::input::Protocol::Chat)
        && requirements.is_some_and(|required| required.reasoning);
    let relaxed_requirements = allow_chat_reasoning_passthrough
        .then(|| requirements.map(crate::config::ModelRequirements::without_reasoning))
        .flatten();
    for route in state
        .store
        .eligible_pool_routes_excluding(
            &pool,
            state.operating_mode == crate::state::OperatingMode::Internal,
            excluded_vendors,
        )
        .await
        .map_err(ApiError::from_store)?
    {
        if !super::catalog_compiler::candidate_priced(&pool, &route.model.alias, prices.as_ref())
            || (pool.provider_managed && !route.model.public_catalog)
            || excluded_vendors.contains(&route.vendor.id)
        {
            continue;
        }
        let Some(candidate) = active_candidates
            .iter()
            .find(|candidate| candidate.enabled && candidate.alias == route.model.alias)
        else {
            continue;
        };
        if eligibility.cooling_down.contains(&route.vendor.id) {
            let rem = eligibility
                .cooldown_retry_after
                .get(&route.vendor.id)
                .copied();
            cooldown_wait = Some(match (cooldown_wait.flatten(), rem) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            });
            continue;
        }
        if let Some(excl) = eligibility
            .unhealthy_models
            .get(&(route.vendor.id, route.model.alias.clone()))
        {
            if excl.status == "rate_limited" {
                let rem = excl
                    .retry_after_remaining_seconds
                    .or(excl.retry_after_seconds)
                    .unwrap_or(i32::MAX);
                let replace = rate_limited_wait.as_ref().is_none_or(|prev| {
                    rem < prev
                        .retry_after_remaining_seconds
                        .or(prev.retry_after_seconds)
                        .unwrap_or(i32::MAX)
                });
                if replace {
                    rate_limited_wait = Some(excl.clone());
                }
            } else if other_health_excl.is_none()
                || (excl.status == "region_unavailable"
                    && other_health_excl
                        .as_ref()
                        .is_some_and(|p| p.status != "region_unavailable"))
            {
                other_health_excl = Some(excl.clone());
            }
            continue;
        }
        if let Some(protocol) = protocol {
            let model = stored_model(&route)?;
            let supported = supports_protocol(&model, protocol);
            if !supported {
                continue;
            }
            if requirements.is_some_and(|required| !required.allows(&model)) {
                if relaxed_requirements
                    .as_ref()
                    .is_some_and(|relaxed| relaxed.allows(&model))
                {
                    reasoning_passthrough_fallback.push((candidate, route));
                }
                continue;
            }
        }
        eligible.push((candidate, route));
    }
    let mut chosen_candidates = if eligible.is_empty() && !reasoning_passthrough_fallback.is_empty()
    {
        reasoning_passthrough_fallback
    } else {
        eligible
    };
    prefer_verified(state, &mut chosen_candidates, excluded_vendors, |r| {
        r.model.revision
    })
    .await?;
    let route = match select_candidate(chosen_candidates) {
        Some(route) => route,
        None => {
            if let Some(rl) = rate_limited_wait {
                return Err(ApiError::upstream_model_health_error(&rl));
            }
            if let Some(cd_rem) = cooldown_wait {
                return Err(ApiError::credential_cooldown_with_retry_after(
                    cd_rem.and_then(|s| u32::try_from(s).ok()),
                ));
            }
            if let Some(excl) = other_health_excl {
                return Err(ApiError::upstream_model_health_error(&excl));
            }
            return Err(ApiError::route_pool_unavailable());
        }
    };
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let api_key = open_vendor_credential(cipher, route.vendor.id, &route.credential_ciphertext)?;
    let mut model = stored_model(&route)?;
    model.public_catalog = false;
    if let Some(display_name) = &pool.display_name {
        model.catalog.name = Some(display_name.clone());
    }
    if let Some(description) = &pool.description {
        model.catalog.description = Some(description.clone());
    }
    let personal = route.personal_organization_id.is_some();
    if !personal && state.operating_mode == crate::state::OperatingMode::Internal {
        return Err(ApiError::not_found());
    }

    if personal {
        model.pricing = None;
    } else if model.pricing.is_none() {
        let fallback = match state
            .store
            .active_provider_offer_text_pricing(&route.model.alias)
            .await
            .map_err(ApiError::from_inference_store)?
        {
            Some(offer) => Some(offer),
            None => match state
                .store
                .platform_retail_text_pricing(&pool.alias)
                .await
                .map_err(ApiError::from_inference_store)?
            {
                Some(price) => Some(price),
                None => state
                    .store
                    .platform_retail_text_pricing(&route.model.alias)
                    .await
                    .map_err(ApiError::from_inference_store)?,
            },
        };
        if let Some((currency, prompt, completion)) = fallback {
            model.pricing = Some(crate::config::RoutePricing {
                currency,
                api_prompt_rate: prompt,
                api_completion_rate: completion,
                cash_prompt_rate: prompt,
                cash_completion_rate: completion,
                max_input_tokens: model.catalog.context_length.unwrap_or(128_000) as i64,
                max_output_tokens: None,
            });
        }
    }
    let mut snapshot = niu_storage::ManagedRouteSnapshot::from(&route);
    snapshot.pool_alias = Some(pool.alias);
    snapshot.pool_revision = Some(pool.revision);
    Ok(ResolvedModel {
        route_generation: None,
        model,
        api_key,
        managed_route: Some(snapshot),
        personal_route: personal.then_some(route),
        pooled_key_count: 1,
    })
}

/// Use proven candidates when present. Newly configured routes must remain
/// reachable for an explicit first smoke call before discovery advertises them.
async fn prefer_verified<T>(
    state: &AppState,
    candidates: &mut Vec<(&niu_storage::RoutePoolCandidate, T)>,
    excluded: &[uuid::Uuid],
    revision: impl Fn(&T) -> i64,
) -> Result<(), ApiError> {
    if candidates.len() < 2 {
        return Ok(());
    }
    let aliases: Vec<_> = candidates.iter().map(|(c, _)| c.alias.as_str()).collect();
    let verified = state
        .store
        .verified_managed_models(&aliases, excluded)
        .await
        .map_err(ApiError::from_store)?;
    let proven = |(c, r): &(&niu_storage::RoutePoolCandidate, T)| {
        verified.get(&c.alias) == Some(&revision(r))
    };
    if candidates.iter().any(proven) {
        candidates.retain(proven);
    }
    Ok(())
}

/// Weighted selection among the highest-priority eligible inference routes.
pub(crate) fn select_candidate<T>(
    eligible: Vec<(&niu_storage::RoutePoolCandidate, T)>,
) -> Option<T> {
    let priority = eligible
        .iter()
        .map(|(candidate, _)| candidate.priority)
        .max()?;
    let total: u64 = eligible
        .iter()
        .filter(|(candidate, _)| candidate.priority == priority)
        .map(|(candidate, _)| u64::from(candidate.weight))
        .sum();
    if total == 0 {
        return None;
    }
    // Routing randomness is not a secret or authorization decision.
    let mut ticket = (uuid::Uuid::new_v4().as_u128() as u64 & 0x3fff_ffff_ffff_ffff) % total;
    for (candidate, route) in eligible {
        if candidate.priority != priority {
            continue;
        }
        if ticket < u64::from(candidate.weight) {
            return Some(route);
        }
        ticket -= u64::from(candidate.weight);
    }
    None
}

pub(super) fn make_model(
    adapter: &str,
    api_base: &str,
    upstream_model: &str,
    capabilities: Value,
    pricing: Option<Value>,
) -> Result<ModelConfig, ApiError> {
    let caps: Capabilities = serde_json::from_value(capabilities)
        .map_err(|_| ApiError::invalid_request("Invalid model capabilities"))?;
    if caps.provider_assets.is_some() && adapter != "ark" {
        return Err(ApiError::invalid_request(
            "FastRouter asset capabilities require an Ark adapter",
        ));
    }
    if let Some(schema) = &caps.video_schema {
        schema
            .validate()
            .map_err(|_| ApiError::invalid_request("Invalid video capability schema"))?;
        if schema.upstream_model != upstream_model {
            return Err(ApiError::invalid_request(
                "Video schema model mapping does not match",
            ));
        }
    }
    let pricing: Option<RoutePricing> = pricing
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| ApiError::invalid_request("Invalid model pricing"))?;
    // 3-state capability resolution (niu-lb2h):
    // - Some(true): explicitly enabled / synced-supported
    // - Some(false): explicit operator circuit-breaker override
    // - None (omitted): default-allow standard tools and structured output on
    //   OpenAI-compatible Chat, Anthropic Messages, and GenerateContent-enabled
    //   Gemini routes (excluding embeddings, video, and non-chat modalities).
    let default_openai_chat = matches!(adapter, "openai" | "openrouter")
        && caps.video_schema.is_none()
        && !caps.supports_embeddings
        && !niu_media::has_non_chat_modality_token(upstream_model)
        && (caps.catalog.output_modalities.is_empty()
            || caps.catalog.output_modalities.iter().any(|m| m == "text"));
    let default_openrouter_chat = adapter == "openrouter" && default_openai_chat;
    let default_anthropic_messages = adapter == "anthropic"
        && (caps.catalog.output_modalities.is_empty()
            || caps.catalog.output_modalities.iter().any(|m| m == "text"))
        && caps.video_schema.is_none()
        && !caps.supports_embeddings
        && !niu_media::has_non_chat_modality_token(upstream_model);
    let default_gemini_generate_content = adapter == "gemini"
        && caps.supports_generate_content
        && caps.video_schema.is_none()
        && !caps.supports_embeddings
        && !niu_media::has_non_chat_modality_token(upstream_model)
        && (caps.catalog.output_modalities.is_empty()
            || caps.catalog.output_modalities.iter().any(|m| m == "text"));
    let default_gemini_streaming_tools =
        default_gemini_generate_content && caps.supports_generate_content_streaming;
    // Native Messages has its own tool flags. Assigning Chat flags here
    // would make even the connection's initial validation model invalid.
    let supports_tool_calls = caps
        .supports_tool_calls
        .unwrap_or(default_openai_chat || default_gemini_generate_content);
    let supports_streaming_tool_calls = caps
        .supports_streaming_tool_calls
        .unwrap_or(supports_tool_calls && (default_openai_chat || default_gemini_streaming_tools));
    let supports_structured_output = caps
        .supports_structured_output
        .unwrap_or(default_openai_chat || default_gemini_generate_content);
    let supports_responses = caps.supports_responses.unwrap_or(default_openrouter_chat);
    let supports_messages = caps
        .supports_messages
        .unwrap_or(default_openrouter_chat || default_anthropic_messages);
    // Once a route declares `supports_messages` (e.g. direct Anthropic, OpenRouter,
    // or a multi-protocol OpenAI-compatible gateway), do not block Messages streaming
    // or Messages tools behind an OpenRouter-only chat flag.
    let supports_messages_streaming = caps
        .supports_messages_streaming
        .unwrap_or(supports_messages);
    let supports_messages_tools = caps
        .supports_messages_tools
        .unwrap_or(supports_messages && (default_anthropic_messages || supports_tool_calls));
    let supports_messages_streaming_tools = caps
        .supports_messages_streaming_tools
        .unwrap_or(supports_messages_streaming && supports_messages_tools);
    let is_typesafe_route = adapter == "typesafe"
        || (adapter == "openai"
            && (api_base.to_ascii_lowercase().contains("typesafe.ai")
                || upstream_model.to_ascii_lowercase().starts_with("jev-")));
    let supports_decisions = caps.supports_decisions.unwrap_or(is_typesafe_route);
    Ok(ModelConfig {
        catalog: caps.catalog,
        provider: adapter.to_owned(),
        upstream_model: upstream_model.to_owned(),
        api_key_env: "NIU_MANAGED_CREDENTIAL".into(),
        api_base: Some(api_base.to_owned()),
        public_catalog: false,
        pricing,
        supports_embeddings: caps.supports_embeddings,
        supports_embedding_dimensions: caps.supports_embedding_dimensions,
        supports_embedding_base64: caps.supports_embedding_base64,
        supports_tool_calls,
        supports_streaming_tool_calls,
        supports_structured_output,
        supports_responses,
        supports_messages,
        supports_messages_streaming,
        supports_messages_tools,
        supports_messages_streaming_tools,
        supports_generate_content: caps.supports_generate_content,
        supports_generate_content_streaming: caps.supports_generate_content_streaming,
        supports_decisions,
    })
}

pub(super) fn validate_model(alias: &str, model: ModelConfig) -> Result<(), ApiError> {
    let config = AppConfig {
        server: ServerConfig::default(),
        detectors: BTreeMap::new(),
        image_detectors: BTreeMap::new(),
        media_detectors: BTreeMap::new(),
        models: BTreeMap::from([(alias.to_owned(), model)]),
    };
    config.validate().map_err(|_| {
        ApiError::invalid_request("Invalid vendor endpoint, model alias or capabilities")
    })
}

pub(super) fn stored_model(route: &niu_storage::VendorRoute) -> Result<ModelConfig, ApiError> {
    compile_model(&route.vendor, &route.model)
}

pub(super) fn compile_model(
    vendor: &niu_storage::VendorView,
    mapping: &niu_storage::VendorModelView,
) -> Result<ModelConfig, ApiError> {
    let mut model = make_model(
        &vendor.adapter,
        &vendor.api_base,
        &mapping.upstream_model,
        mapping.capabilities.clone(),
        mapping.pricing.clone(),
    )?;
    model.public_catalog = mapping.public_catalog;
    Ok(model)
}

pub(crate) async fn effective_models(
    state: &AppState,
) -> Result<BTreeMap<String, ModelConfig>, ApiError> {
    catalog_models(state, None).await
}

/// Price preparation requires a registered shared billing identity, not a live
/// eligible inference route. Use one registry snapshot and preserve alias
/// shadowing so disabled/draft routes cannot fall back to static configuration.
/// Publishing a price never qualifies supply, grants a key or enables dispatch.
pub(crate) async fn require_customer_tariff_model(
    state: &AppState,
    organization_id: uuid::Uuid,
    alias: &str,
) -> Result<(), ApiError> {
    let (static_models, inputs) = super::publication::catalog_inputs(state).await?;
    // Pools shadow managed and static aliases even while disabled or empty.
    let ownership = if let Some(pool) = inputs.pools.iter().find(|pool| pool.alias == alias) {
        Some(pool.organization_id)
    } else if let Some(route) = inputs
        .routes
        .iter()
        .find(|route| route.model.alias == alias)
    {
        Some(route.personal_organization_id)
    } else if static_models.contains_key(alias) {
        Some(None)
    } else {
        None
    };
    match ownership {
        Some(None) => Ok(()),
        Some(Some(owner)) if owner == organization_id => Err(ApiError::invalid_request(
            "Personal owner-funded models do not accept customer tariffs; choose a registered shared billing model",
        )),
        _ => Err(ApiError::invalid_request(
            "Choose a registered shared model alias",
        )),
    }
}

pub(crate) async fn scoped_models(
    state: &AppState,
    organization_id: uuid::Uuid,
) -> Result<BTreeMap<String, ModelConfig>, ApiError> {
    catalog_models(state, Some(organization_id)).await
}

/// Return scoped managed metadata from the same snapshot used for visibility.
/// Consumers must not re-read ownership after computing the visible aliases.
pub(crate) async fn scoped_managed_catalog(
    state: &AppState,
    organization_id: uuid::Uuid,
) -> Result<Vec<niu_storage::VendorCatalogRoute>, ApiError> {
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    if let Some(published) = super::publication::snapshot(state).await? {
        let eligibility = state
            .store
            .route_registry_live_eligibility()
            .await
            .map_err(ApiError::from_store)?;
        let visible = super::catalog_compiler::compile_published_catalog(
            &published.registry,
            &eligibility.unavailable,
            &eligibility.cooling_down,
            &eligibility.unhealthy_models,
            Some(organization_id),
            allow_internal,
            &mut Default::default(),
        )?;
        return Ok(published
            .registry
            .routes
            .values()
            .filter(|compiled| {
                visible.contains_key(&compiled.metadata.model.alias)
                    && compiled
                        .metadata
                        .visible_to(Some(organization_id), allow_internal)
            })
            .map(|compiled| compiled.metadata.clone())
            .collect());
    }
    let (static_models, inputs) = super::publication::catalog_inputs(state).await?;
    let visible = super::catalog_compiler::compile_catalog(
        &static_models,
        &inputs,
        Some(organization_id),
        allow_internal,
        &mut Default::default(),
    )?;
    Ok(inputs
        .routes
        .into_iter()
        .filter(|route| {
            visible.contains_key(&route.model.alias)
                && route.visible_to(Some(organization_id), allow_internal)
        })
        .collect())
}

/// Compose all catalog layers from one database snapshot. Discovery does not
/// decrypt credentials or select routes through the live inference resolver.
/// Actual admission must still recheck current ownership and revocation.
async fn catalog_models(
    state: &AppState,
    organization_id: Option<uuid::Uuid>,
) -> Result<BTreeMap<String, ModelConfig>, ApiError> {
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    if let Some(published) = super::publication::snapshot(state).await? {
        let eligibility = state
            .store
            .route_registry_live_eligibility()
            .await
            .map_err(ApiError::from_store)?;
        return super::catalog_compiler::compile_published_catalog(
            &published.registry,
            &eligibility.unavailable,
            &eligibility.cooling_down,
            &eligibility.unhealthy_models,
            organization_id,
            allow_internal,
            &mut Default::default(),
        );
    }
    let (static_models, inputs) = super::publication::catalog_inputs(state).await?;
    super::catalog_compiler::compile_catalog(
        &static_models,
        &inputs,
        organization_id,
        allow_internal,
        &mut Default::default(),
    )
}

async fn static_route_issues(
    state: &AppState,
    models: &BTreeMap<String, ModelConfig>,
) -> Result<BTreeMap<String, &'static str>, ApiError> {
    if models.is_empty() {
        return Ok(BTreeMap::new());
    }
    let currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?;
    let revisions = models
        .iter()
        .filter_map(|(alias, model)| {
            crate::web::static_route_revision(state, model)
                .map(|revision| (alias.clone(), revision))
        })
        .collect();
    let evidence = state
        .store
        .static_route_evidence(&revisions)
        .await
        .map_err(ApiError::from_store)?;
    Ok(models
        .iter()
        .filter_map(|(alias, model)| {
            if model
                .pricing
                .as_ref()
                .is_some_and(|p| Some(&p.currency) != currency.as_ref())
            {
                return Some((alias.clone(), "pricing_currency_mismatch"));
            }
            let issue = match evidence.get(alias).map(String::as_str) {
                Some("verified") => return None,
                Some("upstream_region_unavailable") => "upstream_region_unavailable",
                Some("upstream_model_not_found") => "upstream_model_not_found",
                Some(_) => "upstream_unavailable",
                None => "live_verification_required",
            };
            Some((alias.clone(), issue))
        })
        .collect())
}

/// Pair the visible catalog, managed routing metadata, and active pools from one
/// registry read. Pool aliases shadow managed definitions, so a pool cannot
/// inherit a hidden video's capability merely because its alias matches that definition.
pub(crate) struct GenerationCatalog {
    pub static_route_issues: BTreeMap<String, &'static str>,
    pub models: BTreeMap<String, ModelConfig>,
    pub routes: BTreeMap<String, niu_storage::VendorCatalogRoute>,
    pub pools: BTreeMap<String, niu_storage::ModelRoutePool>,
    pub cooling_down_models: std::collections::BTreeSet<String>,
    pub unhealthy_models: BTreeMap<String, niu_storage::ModelHealthExclusion>,
}

pub(crate) async fn generation_catalog_with_pools(
    state: &AppState,
    organization_id: Option<uuid::Uuid>,
    project_id: Option<uuid::Uuid>,
    prices: Option<&BTreeMap<String, serde_json::Value>>,
) -> Result<GenerationCatalog, ApiError> {
    let mut projection = super::catalog_compiler::PoolProjection {
        prices,
        project_id,
        ..Default::default()
    };
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    if let Some(published) = super::publication::snapshot(state).await? {
        let eligibility = state
            .store
            .route_registry_live_eligibility()
            .await
            .map_err(ApiError::from_store)?;
        if prices.is_some() {
            let aliases: Vec<_> = published
                .registry
                .routes
                .keys()
                .map(String::as_str)
                .collect();
            projection.verified = state
                .store
                .verified_managed_models(&aliases, &[])
                .await
                .map_err(ApiError::from_store)?;
        }
        let mut models = super::catalog_compiler::compile_published_catalog(
            &published.registry,
            &eligibility.unavailable,
            &eligibility.cooling_down,
            &eligibility.unhealthy_models,
            organization_id,
            allow_internal,
            &mut projection,
        )?;
        let routes: BTreeMap<String, niu_storage::VendorCatalogRoute> = published
            .registry
            .routes
            .iter()
            .filter(|(alias, _)| {
                models.contains_key(*alias) && !published.registry.pools.contains_key(*alias)
            })
            .map(|(alias, route)| (alias.clone(), route.metadata.clone()))
            .collect();
        let cooling_down_models = routes
            .iter()
            .filter(|(_, route)| {
                !super::catalog_compiler::route_has_active_vendor(
                    route,
                    &published.registry.pooled_vendors,
                    &eligibility.cooling_down,
                    &[],
                )
            })
            .map(|(alias, _)| alias.clone())
            .collect();
        let unhealthy_models = routes
            .iter()
            .filter_map(|(alias, route)| {
                super::catalog_compiler::route_unhealthy_exclusion(
                    route,
                    &published.registry.pooled_vendors,
                    &eligibility.cooling_down,
                    &eligibility.unhealthy_models,
                    &[],
                )
                .map(|excl| (alias.clone(), excl))
            })
            .collect();
        let mut issues = static_route_issues(state, &published.registry.static_models).await?;
        issues.retain(|name, _| !routes.contains_key(name) && !projection.pools.contains_key(name));
        for (alias, route) in &routes {
            if !projection.can_advertise(route) {
                issues.insert(alias.clone(), "live_verification_required");
            }
        }
        let pools = projection.pools;
        super::image_evidence::project(
            state,
            &mut models,
            &pools,
            &mut issues,
            super::image_evidence::Sources {
                routes: published
                    .registry
                    .routes
                    .iter()
                    .map(|(name, r)| (name.as_str(), &r.metadata))
                    .collect(),
                members: &published.registry.pooled_vendors,
                cooling: &eligibility.cooling_down,
                unhealthy: &eligibility.unhealthy_models,
            },
        )
        .await?;
        return Ok(GenerationCatalog {
            static_route_issues: issues,
            models,
            routes,
            pools,
            cooling_down_models,
            unhealthy_models,
        });
    }
    let (static_models, inputs) = super::publication::catalog_inputs(state).await?;
    if prices.is_some() {
        let aliases: Vec<_> = inputs
            .routes
            .iter()
            .map(|route| route.model.alias.as_str())
            .collect();
        projection.verified = state
            .store
            .verified_managed_models(&aliases, &[])
            .await
            .map_err(ApiError::from_store)?;
    }
    let mut models = super::catalog_compiler::compile_catalog(
        &static_models,
        &inputs,
        organization_id,
        allow_internal,
        &mut projection,
    )?;
    let mut issues = static_route_issues(state, &static_models).await?;
    for route in &inputs.routes {
        issues.remove(&route.model.alias);
        if !projection.can_advertise(route) {
            issues.insert(route.model.alias.clone(), "live_verification_required");
        }
    }
    let pools = projection.pools;
    for name in pools.keys() {
        issues.remove(name);
    }
    super::image_evidence::project(
        state,
        &mut models,
        &pools,
        &mut issues,
        super::image_evidence::Sources {
            routes: inputs
                .routes
                .iter()
                .map(|r| (r.model.alias.as_str(), r))
                .collect(),
            members: &inputs.pooled_vendors,
            cooling: &inputs.cooling_down,
            unhealthy: &inputs.unhealthy_models,
        },
    )
    .await?;
    let routes: BTreeMap<String, niu_storage::VendorCatalogRoute> = inputs
        .routes
        .into_iter()
        .filter(|route| {
            models.contains_key(&route.model.alias) && !pools.contains_key(&route.model.alias)
        })
        .map(|route| (route.model.alias.clone(), route))
        .collect();
    let cooling_down_models = routes
        .iter()
        .filter(|(_, route)| {
            !super::catalog_compiler::route_has_active_vendor(
                route,
                &inputs.pooled_vendors,
                &inputs.cooling_down,
                &[],
            )
        })
        .map(|(alias, _)| alias.clone())
        .collect();
    let unhealthy_models = routes
        .iter()
        .filter_map(|(alias, route)| {
            super::catalog_compiler::route_unhealthy_exclusion(
                route,
                &inputs.pooled_vendors,
                &inputs.cooling_down,
                &inputs.unhealthy_models,
                &[],
            )
            .map(|excl| (alias.clone(), excl))
        })
        .collect();
    Ok(GenerationCatalog {
        static_route_issues: issues,
        models,
        routes,
        pools,
        cooling_down_models,
        unhealthy_models,
    })
}

#[cfg(test)]
pub(crate) async fn resolve_model(
    state: &AppState,
    alias: &str,
) -> Result<ResolvedModel, ApiError> {
    if state.operating_mode == crate::state::OperatingMode::Internal {
        return Err(ApiError::not_found());
    }
    if let Some(published) = super::publication::snapshot(state).await? {
        return resolve_published(state, &published, None, alias, None, None, &[]).await;
    }
    if let Some(selection) = state
        .store
        .resolve_pooled_vendor_route(alias, &[])
        .await
        .map_err(ApiError::from_store)?
    {
        return finish_commercial_pooled_selection(state, selection).await;
    }
    resolve_static_model(state, alias)
}

async fn finish_commercial_pooled_selection(
    state: &AppState,
    selection: niu_storage::PooledRouteSelection,
) -> Result<ResolvedModel, ApiError> {
    if state.operating_mode == crate::state::OperatingMode::Internal {
        return Err(ApiError::not_found());
    }
    if selection.uses_media_offer {
        return Err(ApiError::unsupported_message(
            "This model uses a media offer. Use the qualified video job API.",
        ));
    }
    if !selection.supplier_available {
        return Err(ApiError::unavailable());
    }
    let route = selection.route;
    // Ownership is part of the selected row, not a later registry read.
    if route.personal_organization_id.is_some() {
        return Err(ApiError::not_found());
    }
    if !route.model.enabled || selection.all_disabled {
        return Err(ApiError::not_found());
    }
    if selection.all_excluded {
        return Err(ApiError::route_pool_unavailable());
    }
    if selection.all_cooling_down {
        tracing::debug!(
            reason = "upstream_credential_cooldown",
            "Credential unavailable for new selection"
        );
        return Err(ApiError::credential_cooldown_with_retry_after(
            selection
                .cooldown_retry_after_seconds
                .and_then(|s| u32::try_from(s).ok()),
        ));
    }
    if let Some(ref excl) = selection.all_unhealthy {
        return Err(ApiError::upstream_model_health_error(excl));
    }
    reject_video_text_route(&route)?;
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let api_key = open_vendor_credential(cipher, route.vendor.id, &route.credential_ciphertext)?;
    let mut model = stored_model(&route)?;
    if model.pricing.is_none() {
        let fallback = selection
            .active_offer_text_pricing
            .or(selection.platform_retail_text_pricing);
        if let Some((currency, prompt, completion)) = fallback {
            model.pricing = Some(crate::config::RoutePricing {
                currency,
                api_prompt_rate: prompt,
                api_completion_rate: completion,
                cash_prompt_rate: prompt,
                cash_completion_rate: completion,
                max_input_tokens: model.catalog.context_length.unwrap_or(128_000) as i64,
                max_output_tokens: None,
            });
        }
    }
    Ok(ResolvedModel {
        route_generation: None,
        managed_route: Some(niu_storage::ManagedRouteSnapshot::from(&route)),
        model,
        api_key,
        personal_route: None,
        pooled_key_count: selection.pool_size,
    })
}

fn resolve_static_model(state: &AppState, alias: &str) -> Result<ResolvedModel, ApiError> {
    if state.operating_mode == crate::state::OperatingMode::Internal {
        return Err(ApiError::not_found());
    }
    let model = state
        .config
        .models
        .get(alias)
        .cloned()
        .ok_or_else(ApiError::not_found)?;
    let api_key = state
        .provider_key(&model.api_key_env)
        .ok_or_else(ApiError::unavailable)?
        .to_owned();
    Ok(ResolvedModel {
        route_generation: None,
        managed_route: None,
        model,
        api_key,
        personal_route: None,
        pooled_key_count: 1,
    })
}

pub(crate) fn supports_protocol(
    model: &ModelConfig,
    protocol: &crate::guardrails::input::Protocol,
) -> bool {
    use crate::guardrails::input::Protocol;
    match protocol {
        Protocol::Chat => model.protocol().supports_chat_completions(),
        Protocol::Responses => model.protocol().is_openai_compatible() && model.supports_responses,
        Protocol::Embeddings => {
            model.protocol().is_openai_compatible() && model.supports_embeddings
        }
        Protocol::Messages => {
            model.supports_messages
                && matches!(
                    model.provider.as_str(),
                    "openrouter" | "anthropic" | "openai"
                )
        }
        Protocol::GenerateContent => model.supports_generate_content && model.provider == "gemini",
        Protocol::Decisions => model.supports_decisions,
        Protocol::VideoText => false,
    }
}

async fn resolve_published(
    state: &AppState,
    published: &super::publication::Published,
    organization: Option<uuid::Uuid>,
    alias: &str,
    protocol: Option<&crate::guardrails::input::Protocol>,
    requirements: Option<&crate::config::ModelRequirements>,
    excluded_vendors: &[uuid::Uuid],
) -> Result<ResolvedModel, ApiError> {
    let registry = &published.registry;
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    let pool = registry.pools.get(alias);
    let selected = if let Some(pool) = pool {
        if !pool.enabled
            || pool
                .organization_id
                .is_some_and(|owner| Some(owner) != organization)
            || pool
                .project_id
                .is_some_and(|proj| requirements.and_then(|r| r.project_id) != Some(proj))
        {
            return Err(ApiError::not_found());
        }
        let prices = candidate_prices(state, pool, organization, requirements).await?;
        let (active_candidates, _) = select_pool_rule_candidates(pool, protocol, requirements)?;
        let eligibility = state
            .store
            .route_registry_live_eligibility()
            .await
            .map_err(ApiError::from_store)?;
        let allow_chat_reasoning_passthrough = pool.provider_managed
            && protocol == Some(&crate::guardrails::input::Protocol::Chat)
            && requirements.is_some_and(|required| required.reasoning);
        let relaxed_requirements = allow_chat_reasoning_passthrough
            .then(|| requirements.map(crate::config::ModelRequirements::without_reasoning))
            .flatten();
        let mut eligible = Vec::new();
        let mut reasoning_passthrough_fallback = Vec::new();
        let mut rate_limited_wait: Option<niu_storage::ModelHealthExclusion> = None;
        let mut cooldown_wait: Option<Option<i32>> = None;
        let mut other_health_excl: Option<niu_storage::ModelHealthExclusion> = None;
        for candidate in active_candidates {
            let Some(route) = registry.routes.get(&candidate.alias) else {
                continue;
            };
            let metadata = &route.metadata;
            let static_ok = candidate.enabled
                && super::catalog_compiler::candidate_priced(
                    pool,
                    &candidate.alias,
                    prices.as_ref(),
                )
                && metadata.model.enabled
                && (!pool.provider_managed || metadata.model.public_catalog)
                && super::catalog_compiler::route_has_enabled_vendor(
                    metadata,
                    &registry.pooled_vendors,
                )
                && metadata.model.capabilities.get("video_schema").is_none()
                && (metadata.personal_organization_id == pool.organization_id
                    || (allow_internal
                        && pool.organization_id.is_some()
                        && metadata.is_internal_shared()))
                && (pool.organization_id.is_some()
                    || ((route.model.pricing.is_some()
                        || registry.offers.get(&candidate.alias).is_some_and(|offer| {
                            offer.active && offer.rate_kind.as_deref() != Some("media")
                        }))
                        && !eligibility.unavailable.contains(&candidate.alias)))
                && protocol.is_none_or(|protocol| supports_protocol(&route.model, protocol));
            if !static_ok {
                continue;
            }
            if !super::catalog_compiler::route_has_active_vendor(
                metadata,
                &registry.pooled_vendors,
                &eligibility.cooling_down,
                excluded_vendors,
            ) {
                // Distinguish cooling-down candidates from excluded-during-failover candidates.
                let mut saw_cd = false;
                let mut min_rem: Option<i32> = None;
                let check_vendor = |vid: uuid::Uuid, saw: &mut bool, min_r: &mut Option<i32>| {
                    if !excluded_vendors.contains(&vid) && eligibility.cooling_down.contains(&vid) {
                        *saw = true;
                        if let Some(&rem) = eligibility.cooldown_retry_after.get(&vid) {
                            *min_r = Some(min_r.map_or(rem, |prev| prev.min(rem)));
                        }
                    }
                };
                if metadata.vendor.enabled && metadata.vendor.has_credential {
                    check_vendor(metadata.vendor.id, &mut saw_cd, &mut min_rem);
                }
                for member in &registry.pooled_vendors {
                    if member.id != metadata.vendor.id
                        && member.enabled
                        && member.has_credential
                        && member.matches_route(metadata)
                    {
                        check_vendor(member.id, &mut saw_cd, &mut min_rem);
                    }
                }
                if saw_cd {
                    cooldown_wait = Some(match (cooldown_wait.flatten(), min_rem) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    });
                }
                continue;
            }
            if let Some(excl) = super::catalog_compiler::route_unhealthy_exclusion(
                metadata,
                &registry.pooled_vendors,
                &eligibility.cooling_down,
                &eligibility.unhealthy_models,
                excluded_vendors,
            ) {
                if excl.status == "rate_limited" {
                    let rem = excl
                        .retry_after_remaining_seconds
                        .or(excl.retry_after_seconds)
                        .unwrap_or(i32::MAX);
                    let replace = rate_limited_wait.as_ref().is_none_or(|prev| {
                        rem < prev
                            .retry_after_remaining_seconds
                            .or(prev.retry_after_seconds)
                            .unwrap_or(i32::MAX)
                    });
                    if replace {
                        rate_limited_wait = Some(excl);
                    }
                } else if other_health_excl.is_none()
                    || (excl.status == "region_unavailable"
                        && other_health_excl
                            .as_ref()
                            .is_some_and(|p| p.status != "region_unavailable"))
                {
                    other_health_excl = Some(excl);
                }
                continue;
            }
            if requirements.is_none_or(|required| required.allows(&route.model)) {
                eligible.push((candidate, route));
            } else if relaxed_requirements
                .as_ref()
                .is_some_and(|relaxed| relaxed.allows(&route.model))
            {
                reasoning_passthrough_fallback.push((candidate, route));
            }
        }
        let mut chosen_candidates =
            if eligible.is_empty() && !reasoning_passthrough_fallback.is_empty() {
                reasoning_passthrough_fallback
            } else {
                eligible
            };
        prefer_verified(state, &mut chosen_candidates, excluded_vendors, |r| {
            r.metadata.model.revision
        })
        .await?;
        let chosen = match select_candidate(chosen_candidates) {
            Some(chosen) => chosen,
            None => {
                if let Some(rl) = rate_limited_wait {
                    return Err(ApiError::upstream_model_health_error(&rl));
                }
                if let Some(cd_rem) = cooldown_wait {
                    return Err(ApiError::credential_cooldown_with_retry_after(
                        cd_rem.and_then(|s| u32::try_from(s).ok()),
                    ));
                }
                if let Some(excl) = other_health_excl {
                    return Err(ApiError::upstream_model_health_error(&excl));
                }
                return Err(ApiError::route_pool_unavailable());
            }
        };
        Some(chosen)
    } else {
        // Direct lookup in published registry, with canonical cross-provider multi-source
        // fallback when multiple providers offer the same canonical model ID (or when the
        // primary source is disabled/excluded/cooling-down/unhealthy/lacks required protocol capabilities).
        // Regional blocks (`region_unavailable`) NEVER route around to another provider.
        let eligibility = state
            .store
            .route_registry_live_eligibility()
            .await
            .map_err(ApiError::from_store)?;
        let direct = registry.routes.get(alias);
        let direct_region_blocked = direct.is_some_and(|route| {
            super::catalog_compiler::route_unhealthy_exclusion(
                &route.metadata,
                &registry.pooled_vendors,
                &eligibility.cooling_down,
                &eligibility.unhealthy_models,
                excluded_vendors,
            )
            .is_some_and(|excl| excl.status == "region_unavailable")
        });
        let direct_usable = direct.is_some_and(|route| {
            let m = &route.metadata;
            m.model.enabled
                && super::catalog_compiler::route_has_healthy_vendor(
                    m,
                    &registry.pooled_vendors,
                    &eligibility.cooling_down,
                    &eligibility.unhealthy_models,
                    excluded_vendors,
                )
                && protocol.is_none_or(|p| supports_protocol(&route.model, p))
                && requirements.is_none_or(|req| req.allows(&route.model))
        });
        if direct_usable || direct_region_blocked {
            direct
        } else if !allow_internal {
            let canonical_aliases = state
                .store
                .list_canonical_commercial_aliases(alias)
                .await
                .map_err(ApiError::from_store)?;
            let allow_chat_reasoning_passthrough = protocol
                == Some(&crate::guardrails::input::Protocol::Chat)
                && requirements.is_some_and(|req| req.reasoning);
            let relaxed_requirements = allow_chat_reasoning_passthrough
                .then(|| requirements.map(crate::config::ModelRequirements::without_reasoning))
                .flatten();
            let mut chosen = None;
            let mut reasoning_fallback = None;
            for cand_alias in &canonical_aliases {
                if let Some(route) = registry.routes.get(cand_alias) {
                    let m = &route.metadata;
                    if m.model.enabled
                        && m.personal_organization_id.is_none()
                        && super::catalog_compiler::route_has_healthy_vendor(
                            m,
                            &registry.pooled_vendors,
                            &eligibility.cooling_down,
                            &eligibility.unhealthy_models,
                            excluded_vendors,
                        )
                        && protocol.is_none_or(|p| supports_protocol(&route.model, p))
                    {
                        if requirements.is_none_or(|req| req.allows(&route.model)) {
                            chosen = Some(route);
                            break;
                        }
                        if reasoning_fallback.is_none()
                            && relaxed_requirements
                                .as_ref()
                                .is_some_and(|relaxed| relaxed.allows(&route.model))
                        {
                            reasoning_fallback = Some(route);
                        }
                    }
                }
            }
            chosen.or(reasoning_fallback).or(direct)
        } else {
            direct
        }
    };
    let Some(selected) = selected else {
        if !excluded_vendors.is_empty() {
            return Err(ApiError::route_pool_unavailable());
        }
        let model = registry
            .static_models
            .get(alias)
            .cloned()
            .ok_or_else(ApiError::not_found)?;
        let api_key = state
            .provider_key(&model.api_key_env)
            .ok_or_else(ApiError::unavailable)?
            .to_owned();
        return Ok(ResolvedModel {
            route_generation: Some(published.generation),
            managed_route: None,
            model,
            api_key,
            personal_route: None,
            pooled_key_count: 1,
        });
    };
    let metadata = &selected.metadata;
    if !metadata.model.enabled
        || !super::catalog_compiler::route_has_enabled_vendor(metadata, &registry.pooled_vendors)
        || !metadata.visible_to(organization, allow_internal)
    {
        return Err(ApiError::not_found());
    }
    // This is an exclusion/secret read, never a source of replacement definitions.
    let live = state
        .store
        .resolve_pooled_vendor_route(&metadata.model.alias, excluded_vendors)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::ManagedRouteChanged))?;
    let route = live.route;
    if live.primary_vendor_id != metadata.vendor.id
        || live.primary_vendor_revision != metadata.vendor.revision
        || route.model.revision != metadata.model.revision
        || route.personal_organization_id != metadata.personal_organization_id
        || route.access_scope() != metadata.access_scope()
    {
        return Err(ApiError::from_store(
            niu_storage::StoreError::ManagedRouteChanged,
        ));
    }
    let personal = metadata.personal_organization_id.is_some();
    if !personal && state.operating_mode == crate::state::OperatingMode::Internal {
        return Err(ApiError::not_found());
    }

    if !personal && !live.supplier_available {
        return Err(ApiError::unavailable());
    }
    if !personal && live.uses_media_offer {
        return Err(ApiError::unsupported_message(
            "This model uses a media offer. Use the qualified video job API.",
        ));
    }
    if live.all_disabled {
        return Err(ApiError::not_found());
    }
    if live.all_excluded {
        return Err(ApiError::route_pool_unavailable());
    }
    if live.all_cooling_down {
        tracing::debug!(
            reason = "upstream_credential_cooldown",
            "Credential unavailable for new selection"
        );
        return Err(ApiError::credential_cooldown_with_retry_after(
            live.cooldown_retry_after_seconds
                .and_then(|s| u32::try_from(s).ok()),
        ));
    }
    if let Some(ref excl) = live.all_unhealthy {
        return Err(ApiError::upstream_model_health_error(excl));
    }
    if route.vendor.id != metadata.vendor.id
        && !registry.pooled_vendors.iter().any(|member| {
            member.id == route.vendor.id
                && member.revision == route.vendor.revision
                && member.matches_route(metadata)
        })
    {
        return Err(ApiError::from_store(
            niu_storage::StoreError::ManagedRouteChanged,
        ));
    }
    reject_video_text_route(&route)?;
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let api_key = open_vendor_credential(cipher, route.vendor.id, &route.credential_ciphertext)?;
    let mut model = selected.model.clone();
    if personal {
        model.pricing = None;
        model.public_catalog = false;
    } else if model.pricing.is_none() {
        let fallback = if let Some(offer) = live.active_offer_text_pricing {
            Some(offer)
        } else if route.model.alias == alias {
            live.platform_retail_text_pricing
        } else {
            match state
                .store
                .platform_retail_text_pricing(alias)
                .await
                .map_err(ApiError::from_inference_store)?
            {
                Some(price) => Some(price),
                None => live.platform_retail_text_pricing,
            }
        };
        if let Some((currency, prompt, completion)) = fallback {
            model.pricing = Some(crate::config::RoutePricing {
                currency,
                api_prompt_rate: prompt,
                api_completion_rate: completion,
                cash_prompt_rate: prompt,
                cash_completion_rate: completion,
                max_input_tokens: model.catalog.context_length.unwrap_or(128_000) as i64,
                max_output_tokens: None,
            });
        }
    }
    let mut managed = niu_storage::ManagedRouteSnapshot::from(&route);
    if let Some(pool) = pool {
        model.public_catalog = pool.organization_id.is_none() && pool.public_catalog;
        if let Some(display_name) = &pool.display_name {
            model.catalog.name = Some(display_name.clone());
        }
        if let Some(description) = &pool.description {
            model.catalog.description = Some(description.clone());
        }
        managed.pool_alias = Some(pool.alias.clone());
        managed.pool_revision = Some(pool.revision);
    }
    Ok(ResolvedModel {
        route_generation: Some(published.generation),
        managed_route: Some(managed),
        model,
        api_key,
        personal_route: personal.then_some(route),
        pooled_key_count: live.pool_size,
    })
}

// Catalog composition accepts video schemas, but generic text protocols must
// never forward a video-only model to a Chat/Responses/Embeddings endpoint.
fn reject_video_text_route(route: &niu_storage::VendorRoute) -> Result<(), ApiError> {
    if route.model.capabilities.get("video_schema").is_some() {
        return Err(ApiError::unsupported_message(
            "This model requires the dedicated video API. Video generation is not available on this endpoint.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod native_connection_capabilities {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_defaults_validate_without_enabling_chat_capabilities() {
        for caps in [
            json!({}),
            super::super::api::imported_model_capabilities("anthropic", "model", &json!({})),
            json!({"supports_messages_tools": false}),
        ] {
            let tools = caps["supports_messages_tools"].as_bool().unwrap_or(true);
            let model = make_model(
                "anthropic",
                "https://models.example/v1",
                "model",
                caps,
                None,
            )
            .unwrap();
            assert!(model.supports_messages && model.supports_messages_streaming);
            assert_eq!(model.supports_messages_tools, tools);
            assert_eq!(model.supports_messages_streaming_tools, tools);
            assert!(!model.supports_tool_calls && !model.supports_streaming_tool_calls);
            assert!(!model.supports_responses && !model.supports_structured_output);
            validate_model("native", model).unwrap();
        }
    }
}

#[cfg(test)]
mod video_capability_tests {
    use super::*;
    #[test]
    fn catalog_parser_accepts_valid_video_schema_and_rejects_invalid_mapping() {
        let schema = serde_json::json!({"version":1,"revision":"fixture","model_alias":"video","upstream_model":"upstream-video","channel":"fixture","maximum_body_bytes":1024,"maximum_content_items":1,"inputs":{"text":{"maximum_items":1,"maximum_bytes":256,"https":false,"data_mime_types":[],"roles":[],"role_required":false}},"controls":{},"required_controls":[],"exclusive_controls":[],"callbacks_qualified":false});
        let caps = serde_json::json!({"video_schema":schema});
        assert!(
            make_model(
                "openai",
                "https://fixture.example/v1",
                "upstream-video",
                caps.clone(),
                None
            )
            .is_ok()
        );
        assert!(
            make_model(
                "openai",
                "https://fixture.example/v1",
                "different",
                caps.clone(),
                None
            )
            .is_err()
        );
        let mut invalid = caps;
        invalid["video_schema"]["maximum_content_items"] = serde_json::json!(0);
        assert!(
            make_model(
                "openai",
                "https://fixture.example/v1",
                "upstream-video",
                invalid,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn gemini_generate_content_defaults_tools_and_structured_output_while_preserving_opt_out() {
        let base = "https://generativelanguage.googleapis.com/v1beta";

        // 1. Streaming native Gemini defaults tools, streaming tools, and structured output on.
        let streaming = make_model(
            "gemini",
            base,
            "gemini-4-neon",
            serde_json::json!({
                "supports_generate_content": true,
                "supports_generate_content_streaming": true
            }),
            None,
        )
        .unwrap();
        assert!(streaming.supports_generate_content);
        assert!(streaming.supports_generate_content_streaming);
        assert!(streaming.supports_tool_calls);
        assert!(streaming.supports_streaming_tool_calls);
        assert!(streaming.supports_structured_output);
        assert!(!streaming.protocol().supports_chat_completions());
        assert!(validate_model("google/gemini-4-neon", streaming).is_ok());

        // 2. Non-streaming native Gemini defaults tools and structured output on, but keeps streaming tools off.
        let buffered = make_model(
            "gemini",
            base,
            "gemini-4-neon",
            serde_json::json!({
                "supports_generate_content": true,
                "supports_generate_content_streaming": false
            }),
            None,
        )
        .unwrap();
        assert!(buffered.supports_tool_calls);
        assert!(!buffered.supports_streaming_tool_calls);
        assert!(buffered.supports_structured_output);
        assert!(validate_model("google/gemini-4-neon", buffered).is_ok());

        // 3. Explicit operator opt-outs (false) are preserved and remain valid.
        let disabled_tools = make_model(
            "gemini",
            base,
            "gemini-4-neon",
            serde_json::json!({
                "supports_generate_content": true,
                "supports_generate_content_streaming": true,
                "supports_tool_calls": false
            }),
            None,
        )
        .unwrap();
        assert!(!disabled_tools.supports_tool_calls);
        assert!(!disabled_tools.supports_streaming_tool_calls);
        assert!(disabled_tools.supports_structured_output);
        assert!(validate_model("google/gemini-4-neon", disabled_tools).is_ok());

        let disabled_stream_and_schema = make_model(
            "gemini",
            base,
            "gemini-4-neon",
            serde_json::json!({
                "supports_generate_content": true,
                "supports_generate_content_streaming": true,
                "supports_streaming_tool_calls": false,
                "supports_structured_output": false
            }),
            None,
        )
        .unwrap();
        assert!(disabled_stream_and_schema.supports_tool_calls);
        assert!(!disabled_stream_and_schema.supports_streaming_tool_calls);
        assert!(!disabled_stream_and_schema.supports_structured_output);
        assert!(validate_model("google/gemini-4-neon", disabled_stream_and_schema).is_ok());

        // 4. Gemini routes without GenerateContent or non-chat modalities stay disabled.
        let without_generate =
            make_model("gemini", base, "gemini-4-neon", serde_json::json!({}), None).unwrap();
        assert!(!without_generate.supports_tool_calls);
        assert!(!without_generate.supports_streaming_tool_calls);
        assert!(!without_generate.supports_structured_output);
        assert!(validate_model("google/gemini-4-neon", without_generate).is_ok());

        let non_chat_modality = make_model(
            "gemini",
            base,
            "imagen-4.0-generate-001",
            serde_json::json!({
                "supports_generate_content": true,
                "supports_generate_content_streaming": true
            }),
            None,
        )
        .unwrap();
        assert!(!non_chat_modality.supports_tool_calls);
        assert!(!non_chat_modality.supports_streaming_tool_calls);
        assert!(!non_chat_modality.supports_structured_output);
        assert!(validate_model("google/imagen-4.0-generate-001", non_chat_modality).is_ok());
    }
}
