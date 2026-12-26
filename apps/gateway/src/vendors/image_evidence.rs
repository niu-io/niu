//! Image delivery evidence is independent of text-only health probes.
//! Explicit operator smoke calls still use the unmodified routing registry.
use crate::{config::ModelConfig, error::ApiError, state::AppState};
use niu_storage::{ModelHealthExclusion, ModelRoutePool, VendorCatalogRoute, VendorPoolMember};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(crate) fn managed_key(
    vendor: Uuid,
    vendor_revision: i64,
    model: &str,
    model_revision: i64,
) -> String {
    format!("managed:{vendor}:{vendor_revision}:{model_revision}:{model}")
}

pub(super) struct Sources<'a> {
    pub routes: BTreeMap<&'a str, &'a VendorCatalogRoute>,
    pub members: &'a [VendorPoolMember],
    pub cooling: &'a BTreeSet<Uuid>,
    pub unhealthy: &'a BTreeMap<(Uuid, String), ModelHealthExclusion>,
}

pub(super) async fn project(
    state: &AppState,
    models: &mut BTreeMap<String, ModelConfig>,
    pools: &BTreeMap<String, ModelRoutePool>,
    issues: &mut BTreeMap<String, &'static str>,
    sources: Sources<'_>,
) -> Result<(), ApiError> {
    let mut keys = BTreeMap::new();
    for (name, model) in models
        .iter()
        .filter(|(name, m)| m.supports_image_output(name))
    {
        let alias = pools
            .get(name)
            .and_then(|pool| pool.candidates.first())
            .map_or(name.as_str(), |c| c.alias.as_str());
        let mut candidates = Vec::new();
        if let Some(route) = sources.routes.get(alias) {
            let mut consider = |id: Uuid, rev: i64| {
                if !sources.cooling.contains(&id)
                    && !sources.unhealthy.contains_key(&(id, alias.to_owned()))
                {
                    candidates.push(managed_key(id, rev, alias, route.model.revision));
                }
            };
            if route.vendor.enabled && route.vendor.has_credential {
                consider(route.vendor.id, route.vendor.revision);
            }
            for member in sources.members.iter().filter(|m| {
                m.enabled && m.has_credential && m.id != route.vendor.id && m.matches_route(route)
            }) {
                consider(member.id, member.revision);
            }
        } else if let Some(rev) = crate::web::static_route_revision(state, model) {
            candidates.push(format!("static:{rev}:{name}"));
        }
        keys.insert(name.clone(), candidates);
    }
    let verified = state
        .store
        .verified_image_routes(&keys.values().flatten().cloned().collect::<Vec<_>>())
        .await
        .map_err(ApiError::from_store)?;
    for (name, candidates) in keys {
        if candidates.iter().any(|key| verified.contains(key)) {
            continue;
        }
        let Some(model) = models.get_mut(&name) else {
            continue;
        };
        if model
            .catalog
            .output_modalities
            .iter()
            .any(|m| m.eq_ignore_ascii_case("text"))
        {
            model
                .catalog
                .output_modalities
                .retain(|m| !m.eq_ignore_ascii_case("image"));
        } else {
            issues.insert(name, "image_verification_required");
        }
    }
    Ok(())
}
