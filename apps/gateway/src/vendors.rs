//! Installation-owned upstream connections. Tenant subscription accounts remain separate.
mod api;
pub(crate) mod asset_authorizations;
pub(crate) mod asset_deletions;
pub(crate) mod asset_groups;
pub(crate) mod asset_listings;
pub(crate) mod asset_lookups;
pub(crate) mod asset_reads;
pub(crate) mod asset_updates;
mod bootstrap;
mod catalog_compiler;
pub(crate) mod catalog_sync;
pub(crate) mod credential_lifecycle;
pub(crate) mod crypto;
pub(crate) mod discovery;
mod models;
pub(crate) mod publication;
pub(crate) mod route_pools;
mod startup;

pub use api::{
    asset_management_configuration, assign_personal_owner, associate_supplier, catalog,
    check_model, clear_model_health, configure_asset_management, create, import_models, list,
    list_model_health, list_models, probe_model_health, refresh_catalog, retire,
    revoke_asset_management, supplier, update, upsert_model,
};
pub(crate) use bootstrap::collect_seeds_from_env;
pub use credential_lifecycle::{
    connect_custom_endpoint, connect_preset_key, lookup_credential_job, pause_impact,
    pause_vendor_key, replace_vendor_key, resume_vendor_key,
};
pub use discovery::list_admin_models;
#[cfg(test)]
pub(crate) use models::resolve_model;
pub(crate) use models::{
    ResolvedModel, effective_max_output_tokens, effective_models, generation_catalog_with_pools,
    require_customer_tariff_model, require_selectable_credential, resolve_scoped_model,
    resolve_scoped_model_excluding, rule_conditions_match, scoped_managed_catalog, scoped_models,
    select_candidate, supports_protocol,
};
pub(crate) use startup::{
    validate_retained_content, validate_saved_codex_credentials, validate_saved_credentials,
    verify_encryption_readiness,
};
