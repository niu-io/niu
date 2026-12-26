//! Catalog composition from an already acquired registry input snapshot.
//! No database reads, credential decryption, or upstream calls occur here.
//! This projection is not a published inference generation.
use super::models::compile_model;
use crate::{config::ModelConfig, error::ApiError};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn route_has_enabled_vendor(
    route: &niu_storage::VendorCatalogRoute,
    pooled_vendors: &[niu_storage::VendorPoolMember],
) -> bool {
    if route.vendor.enabled && route.vendor.has_credential {
        return true;
    }
    pooled_vendors
        .iter()
        .any(|member| member.enabled && member.has_credential && member.matches_route(route))
}

pub(super) fn route_has_active_vendor(
    route: &niu_storage::VendorCatalogRoute,
    pooled_vendors: &[niu_storage::VendorPoolMember],
    cooling_down: &BTreeSet<uuid::Uuid>,
    excluded_vendors: &[uuid::Uuid],
) -> bool {
    if route.vendor.enabled
        && route.vendor.has_credential
        && !cooling_down.contains(&route.vendor.id)
        && !excluded_vendors.contains(&route.vendor.id)
    {
        return true;
    }
    pooled_vendors.iter().any(|member| {
        member.enabled
            && member.has_credential
            && !cooling_down.contains(&member.id)
            && !excluded_vendors.contains(&member.id)
            && member.matches_route(route)
    })
}

/// Returns `Some(exclusion)` when at least one active vendor serves `route`,
/// AND every active serving vendor currently has an active per-model health
/// exclusion (`403`/`404`/regional refusal) for `route.model.alias`.
/// If any active sibling key in the pool is healthy for this alias, returns `None`.
pub(super) fn route_unhealthy_exclusion(
    route: &niu_storage::VendorCatalogRoute,
    pooled_vendors: &[niu_storage::VendorPoolMember],
    cooling_down: &BTreeSet<uuid::Uuid>,
    unhealthy_models: &BTreeMap<(uuid::Uuid, String), niu_storage::ModelHealthExclusion>,
    excluded_vendors: &[uuid::Uuid],
) -> Option<niu_storage::ModelHealthExclusion> {
    if unhealthy_models.is_empty() {
        return None;
    }
    let mut saw_active = false;
    let mut first_exclusion: Option<&niu_storage::ModelHealthExclusion> = None;
    if route.vendor.enabled
        && route.vendor.has_credential
        && !cooling_down.contains(&route.vendor.id)
        && !excluded_vendors.contains(&route.vendor.id)
    {
        saw_active = true;
        let excl = unhealthy_models.get(&(route.vendor.id, route.model.alias.clone()))?;
        first_exclusion = Some(excl);
    }
    for member in pooled_vendors {
        if member.id != route.vendor.id
            && member.enabled
            && member.has_credential
            && !cooling_down.contains(&member.id)
            && !excluded_vendors.contains(&member.id)
            && member.matches_route(route)
        {
            saw_active = true;
            let excl = unhealthy_models.get(&(member.id, route.model.alias.clone()))?;
            if first_exclusion.is_none() {
                first_exclusion = Some(excl);
            }
        }
    }
    if saw_active {
        first_exclusion.cloned()
    } else {
        None
    }
}

pub(super) fn route_has_healthy_vendor(
    route: &niu_storage::VendorCatalogRoute,
    pooled_vendors: &[niu_storage::VendorPoolMember],
    cooling_down: &BTreeSet<uuid::Uuid>,
    unhealthy_models: &BTreeMap<(uuid::Uuid, String), niu_storage::ModelHealthExclusion>,
    excluded_vendors: &[uuid::Uuid],
) -> bool {
    route_has_active_vendor(route, pooled_vendors, cooling_down, excluded_vendors)
        && route_unhealthy_exclusion(
            route,
            pooled_vendors,
            cooling_down,
            unhealthy_models,
            excluded_vendors,
        )
        .is_none()
}

pub(super) fn compile_catalog(
    static_models: &BTreeMap<String, ModelConfig>,
    inputs: &niu_storage::VendorCatalogInputs,
    organization_id: Option<uuid::Uuid>,
    allow_internal_scope: bool,
    projection: &mut PoolProjection<'_>,
) -> Result<BTreeMap<String, ModelConfig>, ApiError> {
    let mut models = static_models.clone();
    let mut routes = BTreeMap::new();
    for route in &inputs.routes {
        routes.insert(route.model.alias.as_str(), route);
        // Every database alias shadows static configuration, even when disabled
        // or owned by a different account.
        models.remove(&route.model.alias);
        if !route.model.enabled || !route_has_enabled_vendor(route, &inputs.pooled_vendors) {
            continue;
        }
        let access_scope = route.access_scope();
        let internal_visible = allow_internal_scope
            && access_scope == niu_storage::VendorAccessScope::Internal
            && route.visible_to(organization_id, true);
        if internal_visible {
            let mut model = compile_model(&route.vendor, &route.model)?;
            // Internal owner-funded routes never carry customer or procurement
            // tariff data. Their configured public-catalog flag is honored so a
            // checked toggle has a truthful visible result.
            model.pricing = None;
            models.insert(route.model.alias.clone(), model);
        } else if access_scope == niu_storage::VendorAccessScope::Commercial {
            if !inputs.unavailable.contains(&route.model.alias) {
                models.insert(
                    route.model.alias.clone(),
                    compile_model(&route.vendor, &route.model)?,
                );
            }
        } else if route.personal_organization_id == organization_id {
            // Personal (and internal scope while Resale is active) remains
            // private to the recorded funding account.
            let mut model = compile_model(&route.vendor, &route.model)?;
            model.pricing = None;
            model.public_catalog = false;
            models.insert(route.model.alias.clone(), model);
        }
    }
    // An unavailable offer may shadow a static-only alias as well.
    for alias in &inputs.unavailable {
        if !routes.contains_key(alias.as_str()) {
            models.remove(alias);
        }
    }
    for pool in &inputs.pools {
        // These aliases remain resolvable for pinned requests and old grants.
        // New discovery exposes only the shared model, even during outages.
        if pool.provider_managed {
            for candidate in &pool.candidates {
                models.remove(&candidate.alias);
            }
        }
        models.remove(&pool.alias);
        if !pool.enabled
            || (projection.prices.is_some()
                && pool
                    .project_id
                    .is_some_and(|id| Some(id) != projection.project_id))
            || pool
                .organization_id
                .is_some_and(|owner| Some(owner) != organization_id)
        {
            continue;
        }
        if pool.candidates.len() > 64 {
            return Err(ApiError::unavailable());
        }
        let eligible: Vec<_> = pool
            .candidates
            .iter()
            .filter_map(|candidate| {
                let route = *routes.get(candidate.alias.as_str())?;
                (candidate.enabled
                    && projection.can_advertise(route)
                    && candidate_priced(pool, &candidate.alias, projection.prices)
                    && route.model.enabled
                    && (!pool.provider_managed || route.model.public_catalog)
                    && route_has_healthy_vendor(
                        route,
                        &inputs.pooled_vendors,
                        &inputs.cooling_down,
                        &inputs.unhealthy_models,
                        &[],
                    )
                    && route.model.capabilities.get("video_schema").is_none()
                    && (route.personal_organization_id == pool.organization_id
                        || (allow_internal_scope
                            && pool.organization_id.is_some()
                            && route.is_internal_shared()))
                    && (pool.organization_id.is_some()
                        || ((route.model.pricing.is_some()
                            || inputs.text_offer_aliases.contains(&route.model.alias))
                            && !inputs.unavailable.contains(&route.model.alias))))
                .then_some((candidate, route))
            })
            .collect();
        // A directory read must not perform request load balancing. Choose
        // the highest-priority candidate, then the smallest alias so neither
        // randomness nor candidate insertion order changes its metadata. Capabilities come from this same route.
        let representative = eligible.iter().copied().max_by(|(a, _), (b, _)| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| b.alias.cmp(&a.alias))
        });
        if let Some((_, route)) = representative {
            let mut model = compile_model(&route.vendor, &route.model)?;
            projection.record(pool, &eligible);
            model.public_catalog = pool.organization_id.is_none() && pool.public_catalog;
            if pool.organization_id.is_some() {
                model.pricing = None;
            }
            if let Some(display_name) = &pool.display_name {
                model.catalog.name = Some(display_name.clone());
            }
            if let Some(description) = &pool.description {
                model.catalog.description = Some(description.clone());
            }
            models.insert(pool.alias.clone(), model);
        }
    }
    Ok(models)
}

pub(super) fn compile_published_catalog(
    registry: &super::publication::Registry,
    unavailable: &std::collections::BTreeSet<String>,
    cooling_down: &std::collections::BTreeSet<uuid::Uuid>,
    unhealthy_models: &BTreeMap<(uuid::Uuid, String), niu_storage::ModelHealthExclusion>,
    organization_id: Option<uuid::Uuid>,
    allow_internal_scope: bool,
    projection: &mut PoolProjection<'_>,
) -> Result<BTreeMap<String, ModelConfig>, ApiError> {
    let mut models = registry.static_models.clone();
    for (alias, compiled) in &registry.routes {
        let route = &compiled.metadata;
        models.remove(alias);
        if !route.model.enabled || !route_has_enabled_vendor(route, &registry.pooled_vendors) {
            continue;
        }
        let access_scope = route.access_scope();
        let internal_visible = allow_internal_scope
            && access_scope == niu_storage::VendorAccessScope::Internal
            && route.visible_to(organization_id, true);
        if internal_visible {
            let mut model = compiled.model.clone();
            model.pricing = None;
            models.insert(alias.clone(), model);
        } else if access_scope == niu_storage::VendorAccessScope::Commercial {
            if !unavailable.contains(alias) {
                models.insert(alias.clone(), compiled.model.clone());
            }
        } else if route.personal_organization_id == organization_id {
            let mut model = compiled.model.clone();
            model.pricing = None;
            model.public_catalog = false;
            models.insert(alias.clone(), model);
        }
    }
    for alias in unavailable {
        if !registry.routes.contains_key(alias.as_str()) {
            models.remove(alias);
        }
    }
    for pool in registry.pools.values() {
        // These aliases remain resolvable for pinned requests and old grants.
        // New discovery exposes only the shared model, even during outages.
        if pool.provider_managed {
            for candidate in &pool.candidates {
                models.remove(&candidate.alias);
            }
        }
        models.remove(&pool.alias);
        if !pool.enabled
            || (projection.prices.is_some()
                && pool
                    .project_id
                    .is_some_and(|id| Some(id) != projection.project_id))
            || pool
                .organization_id
                .is_some_and(|owner| Some(owner) != organization_id)
        {
            continue;
        }
        if pool.candidates.len() > 64 {
            return Err(ApiError::unavailable());
        }
        let eligible: Vec<_> =
            pool.candidates
                .iter()
                .filter_map(|candidate| {
                    let compiled = registry.routes.get(candidate.alias.as_str())?;
                    let route = &compiled.metadata;
                    (candidate.enabled
                        && projection.can_advertise(route)
                        && candidate_priced(pool, &candidate.alias, projection.prices)
                        && route.model.enabled
                        && (!pool.provider_managed || route.model.public_catalog)
                        && route_has_healthy_vendor(
                            route,
                            &registry.pooled_vendors,
                            cooling_down,
                            unhealthy_models,
                            &[],
                        )
                        && route.model.capabilities.get("video_schema").is_none()
                        && (route.personal_organization_id == pool.organization_id
                            || (allow_internal_scope
                                && pool.organization_id.is_some()
                                && route.is_internal_shared()))
                        && (pool.organization_id.is_some()
                            || ((route.model.pricing.is_some()
                                || registry.offers.get(&route.model.alias).is_some_and(
                                    |offer| {
                                        offer.active && offer.rate_kind.as_deref() != Some("media")
                                    },
                                ))
                                && !unavailable.contains(&route.model.alias))))
                    .then_some((candidate, compiled))
                })
                .collect();
        let representative = eligible.iter().copied().max_by(|(a, _), (b, _)| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| b.alias.cmp(&a.alias))
        });
        if let Some((_, compiled)) = representative {
            let mut model = compiled.model.clone();
            projection.record(pool, &eligible);
            model.public_catalog = pool.organization_id.is_none() && pool.public_catalog;
            if pool.organization_id.is_some() {
                model.pricing = None;
            }
            if let Some(display_name) = &pool.display_name {
                model.catalog.name = Some(display_name.clone());
            }
            if let Some(description) = &pool.description {
                model.catalog.description = Some(description.clone());
            }
            models.insert(pool.alias.clone(), model);
        }
    }
    Ok(models)
}

/// Only routes in this projection may contribute to the price and capability
/// advertised for a pool. Never expose the underlying customer/provider aliases.
#[derive(Default)]
pub(super) struct PoolProjection<'a> {
    pub prices: Option<&'a BTreeMap<String, serde_json::Value>>,
    pub verified: BTreeMap<String, i64>,
    pub project_id: Option<uuid::Uuid>,
    pub pools: BTreeMap<String, niu_storage::ModelRoutePool>,
}

pub(super) fn candidate_priced(
    pool: &niu_storage::ModelRoutePool,
    alias: &str,
    prices: Option<&BTreeMap<String, serde_json::Value>>,
) -> bool {
    pool.organization_id.is_some()
        || pool.billing_mode != niu_storage::RoutePoolBillingMode::CandidateTariff
        || prices.is_none_or(|p| p.contains_key(alias))
}

impl PoolProjection<'_> {
    pub(super) fn can_advertise(&self, route: &niu_storage::VendorCatalogRoute) -> bool {
        self.prices.is_none()
            || self.verified.get(&route.model.alias) == Some(&route.model.revision)
    }

    fn record<T>(
        &mut self,
        pool: &niu_storage::ModelRoutePool,
        eligible: &[(&niu_storage::RoutePoolCandidate, T)],
    ) {
        let mut record = pool.clone();
        record.candidates = eligible.iter().map(|(c, _)| (*c).clone()).collect();
        record.candidates.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.alias.cmp(&b.alias))
        });
        self.pools.insert(pool.alias.clone(), record);
    }
}
