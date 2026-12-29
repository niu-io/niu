use crate::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Postgres, Transaction};
use std::collections::HashSet;
use std::net::IpAddr;
use url::Url;
use uuid::Uuid;

const MAX_MODEL_ALIAS_CHARS: usize = 200;

const VENDOR_COLUMNS: &str = "id,name,adapter,api_base,enabled,revision,(octet_length(credential_ciphertext) > 0) AS has_credential";

/// Credential access scope is separate from the funding/owning account.
/// Commercial configurations have no owner record; personal configurations are
/// usable only by their recorded account; internal configurations are usable by
/// every organization on an Internal-use installation.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VendorAccessScope {
    #[default]
    Personal,
    Internal,
    Commercial,
}

impl VendorAccessScope {
    pub fn from_ownership(organization_id: Option<Uuid>, stored: Option<&str>) -> Self {
        if organization_id.is_none() {
            return Self::Commercial;
        }
        match stored {
            Some("internal") => Self::Internal,
            _ => Self::Personal,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Internal => "internal",
            Self::Commercial => "commercial",
        }
    }

    pub fn is_internal(self) -> bool {
        self == Self::Internal
    }
}
const MODEL_COLUMNS: &str =
    "alias,vendor_id,upstream_model,public_catalog,enabled,capabilities,pricing,revision";
const MAX_JSON_BYTES: usize = 16 * 1024;

pub struct VendorInput {
    pub id: Uuid,
    pub name: String,
    pub adapter: String,
    pub api_base: String,
    pub enabled: bool,
    pub credential_ciphertext: Vec<u8>,
}

#[derive(Clone, Deserialize, Serialize, sqlx::FromRow)]
pub struct VendorView {
    pub id: Uuid,
    pub name: String,
    pub adapter: String,
    pub api_base: String,
    pub enabled: bool,
    pub revision: i64,
    pub has_credential: bool,
}

pub struct VendorUpdate {
    pub name: String,
    pub api_base: String,
    pub enabled: bool,
    pub credential_ciphertext: Option<Vec<u8>>,
    pub expected_revision: i64,
}

pub struct VendorModelInput {
    pub alias: String,
    pub upstream_model: String,
    pub public_catalog: bool,
    pub enabled: bool,
    pub capabilities: Value,
    pub pricing: Option<Value>,
    pub expected_revision: Option<i64>,
}

#[derive(Clone, Deserialize, Serialize, sqlx::FromRow)]
pub struct VendorModelView {
    pub alias: String,
    pub vendor_id: Uuid,
    pub upstream_model: String,
    pub public_catalog: bool,
    pub enabled: bool,
    pub capabilities: Value,
    pub pricing: Option<Value>,
    pub revision: i64,
}

/// Internal route resolution result. It deliberately has neither `Serialize`
/// nor `Debug`, because it carries encrypted vendor credentials.
pub struct VendorRoute {
    pub model: VendorModelView,
    pub vendor: VendorView,
    pub credential_ciphertext: Vec<u8>,
    /// Commercial Provider business owning this credential, when linked.
    pub provider_id: Option<Uuid>,
    /// Internal ownership from the same statement snapshot as this route.
    pub personal_organization_id: Option<Uuid>,
    /// Access scope from the same ownership row; `None` is legacy metadata.
    pub access_scope: Option<VendorAccessScope>,
}

impl VendorRoute {
    pub fn access_scope(&self) -> VendorAccessScope {
        self.access_scope.unwrap_or_else(|| {
            VendorAccessScope::from_ownership(self.personal_organization_id, None)
        })
    }

    pub fn is_internal_shared(&self) -> bool {
        self.personal_organization_id.is_some() && self.access_scope().is_internal()
    }
}

/// Server-only route metadata. No encrypted or plaintext credentials are loaded.
/// Endpoint and procurement fields still require a customer-safe projection.
#[derive(Clone, Deserialize, Serialize)]
pub struct VendorCatalogRoute {
    pub model: VendorModelView,
    pub vendor: VendorView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<Uuid>,
    pub personal_organization_id: Option<Uuid>,
    /// Present on newly published metadata. A missing value is legacy metadata
    /// and derives the scope from `personal_organization_id`, so older registry
    /// snapshots keep their exact personal/commercial behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_scope: Option<VendorAccessScope>,
}

/// Published metadata for a Provider-owned API key that may participate in an
/// automatic same-Provider, same-endpoint credential pool. Never contains secrets.
#[derive(Clone, Deserialize, Serialize)]
pub struct VendorPoolMember {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub adapter: String,
    pub api_base: String,
    pub enabled: bool,
    pub revision: i64,
    pub has_credential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_organization_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_scope: Option<VendorAccessScope>,
}

impl VendorPoolMember {
    pub fn access_scope(&self) -> VendorAccessScope {
        self.access_scope.unwrap_or_else(|| {
            VendorAccessScope::from_ownership(self.personal_organization_id, None)
        })
    }

    pub fn matches_route(&self, route: &VendorCatalogRoute) -> bool {
        route.provider_id == Some(self.provider_id)
            && self.adapter == route.vendor.adapter
            && self.api_base.trim_end_matches('/') == route.vendor.api_base.trim_end_matches('/')
            && self.personal_organization_id == route.personal_organization_id
            && self.access_scope() == route.access_scope()
    }
}

/// Live credential-pool selection for a managed model alias.
pub struct PooledRouteSelection {
    pub route: VendorRoute,
    pub primary_vendor_id: Uuid,
    pub primary_vendor_revision: i64,
    pub pool_size: usize,
    pub supplier_available: bool,
    pub uses_media_offer: bool,
    pub all_disabled: bool,
    pub all_excluded: bool,
    pub all_cooling_down: bool,
    pub all_unhealthy: Option<crate::ModelHealthExclusion>,
    pub cooldown_retry_after_seconds: Option<i32>,
    pub active_offer_text_pricing: Option<(String, i64, i64)>,
    pub platform_retail_text_pricing: Option<(String, i64, i64)>,
}

impl VendorCatalogRoute {
    pub fn access_scope(&self) -> VendorAccessScope {
        self.access_scope.unwrap_or_else(|| {
            VendorAccessScope::from_ownership(self.personal_organization_id, None)
        })
    }

    pub fn is_internal_shared(&self) -> bool {
        self.personal_organization_id.is_some() && self.access_scope().is_internal()
    }

    /// Scope-aware catalog visibility. Personal routes remain private to their
    /// owning account. Internal routes are shared only while Internal use is
    /// active; in Resale they retain personal-owner visibility. Anonymous reads
    /// include strictly the configured public-catalog flag.
    pub fn visible_to(&self, organization_id: Option<Uuid>, allow_internal_scope: bool) -> bool {
        match self.access_scope() {
            VendorAccessScope::Personal => self.personal_organization_id == organization_id,
            VendorAccessScope::Internal if allow_internal_scope => match organization_id {
                Some(_) => true,
                None => self.model.public_catalog,
            },
            VendorAccessScope::Internal => self.personal_organization_id == organization_id,
            VendorAccessScope::Commercial => self.personal_organization_id.is_none(),
        }
    }
}

/// Configured routing inputs, without credentials or clock-dependent eligibility.
/// Read through the caller's transaction so publication can include its own writes.
/// Disabled routes remain present to shadow static aliases.
#[derive(Deserialize, Serialize)]
pub struct RouteRegistryInputs {
    pub routes: Vec<VendorCatalogRoute>,
    pub pools: Vec<crate::ModelRoutePool>,
    pub offers: Vec<RouteRegistryOffer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled_vendors: Vec<VendorPoolMember>,
}

/// Configured offer and review identities; their expiry and revocation stay live.
#[derive(Clone, Deserialize, Serialize, FromRow)]
pub struct RouteRegistryOffer {
    pub model_alias: String,
    pub vendor_id: Uuid,
    pub provider_id: Uuid,
    pub offer_id: Uuid,
    pub active: bool,
    pub current_revision: Option<Uuid>,
    pub offer_review: Option<Uuid>,
    pub supplier_review: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer_authorization: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_kind: Option<String>,
}

/// Server-only catalog inputs from a single database snapshot.
pub struct VendorCatalogInputs {
    pub routes: Vec<VendorCatalogRoute>,
    pub unavailable: std::collections::BTreeSet<String>,
    pub pools: Vec<crate::ModelRoutePool>,
    pub cooling_down: std::collections::BTreeSet<Uuid>,
    pub unhealthy_models: std::collections::BTreeMap<(Uuid, String), crate::ModelHealthExclusion>,
    pub text_offer_aliases: std::collections::BTreeSet<String>,
    pub pooled_vendors: Vec<VendorPoolMember>,
}

#[derive(FromRow)]
struct VendorCatalogRow {
    alias: String,
    model_vendor_id: Uuid,
    upstream_model: String,
    public_catalog: bool,
    model_enabled: bool,
    capabilities: Value,
    pricing: Option<Value>,
    model_revision: i64,
    vendor_id: Uuid,
    vendor_name: String,
    adapter: String,
    api_base: String,
    vendor_enabled: bool,
    vendor_revision: i64,
    has_credential: bool,
    provider_id: Option<Uuid>,
    personal_organization_id: Option<Uuid>,
    access_scope: Option<String>,
}

impl VendorCatalogRow {
    fn into_catalog(self) -> VendorCatalogRoute {
        let scope = VendorAccessScope::from_ownership(
            self.personal_organization_id,
            self.access_scope.as_deref(),
        );
        VendorCatalogRoute {
            model: VendorModelView {
                alias: self.alias,
                vendor_id: self.model_vendor_id,
                upstream_model: self.upstream_model,
                public_catalog: self.public_catalog,
                enabled: self.model_enabled,
                capabilities: self.capabilities,
                pricing: self.pricing,
                revision: self.model_revision,
            },
            vendor: VendorView {
                id: self.vendor_id,
                name: self.vendor_name,
                adapter: self.adapter,
                api_base: self.api_base,
                enabled: self.vendor_enabled,
                revision: self.vendor_revision,
                has_credential: self.has_credential,
            },
            provider_id: self.provider_id,
            personal_organization_id: self.personal_organization_id,
            access_scope: Some(scope),
        }
    }
}

#[derive(FromRow)]
struct VendorPoolMemberRow {
    id: Uuid,
    provider_id: Uuid,
    adapter: String,
    api_base: String,
    enabled: bool,
    revision: i64,
    has_credential: bool,
    personal_organization_id: Option<Uuid>,
    access_scope: Option<String>,
}

impl VendorPoolMemberRow {
    fn into_member(self) -> VendorPoolMember {
        let scope = VendorAccessScope::from_ownership(
            self.personal_organization_id,
            self.access_scope.as_deref(),
        );
        VendorPoolMember {
            id: self.id,
            provider_id: self.provider_id,
            adapter: self.adapter,
            api_base: self.api_base,
            enabled: self.enabled,
            revision: self.revision,
            has_credential: self.has_credential,
            personal_organization_id: self.personal_organization_id,
            access_scope: Some(scope),
        }
    }
}

#[derive(FromRow)]
struct PooledRouteJoinedRow {
    #[sqlx(flatten)]
    base: SharedVendorRouteRow,
    offer_currency: Option<String>,
    offer_prompt_rate: Option<i64>,
    offer_completion_rate: Option<i64>,
    retail_currency: Option<String>,
    retail_prompt_rate: Option<i64>,
    retail_completion_rate: Option<i64>,
    cand_id: Option<Uuid>,
    cand_name: Option<String>,
    cand_adapter: Option<String>,
    cand_api_base: Option<String>,
    cand_enabled: Option<bool>,
    cand_revision: Option<i64>,
    cand_has_credential: Option<bool>,
    cand_credential_ciphertext: Option<Vec<u8>>,
    cand_cooling_down: Option<bool>,
    cand_cooldown_retry_after: Option<i32>,
    cand_rate_limited: Option<bool>,
    cand_unhealthy: Option<bool>,
    cand_unhealthy_status: Option<String>,
    cand_unhealthy_http_status: Option<i32>,
    cand_unhealthy_until: Option<String>,
    cand_unhealthy_cooling_down: Option<bool>,
    cand_unhealthy_retry_after: Option<i32>,
    cand_unhealthy_retry_after_until: Option<String>,
    cand_unhealthy_retry_after_remaining: Option<i32>,
    cand_unhealthy_auto_state: Option<String>,
    cand_unhealthy_auto_reason: Option<String>,
}

struct PooledCandidateRow {
    id: Uuid,
    name: String,
    adapter: String,
    api_base: String,
    enabled: bool,
    revision: i64,
    has_credential: bool,
    credential_ciphertext: Vec<u8>,
    cooling_down: bool,
    cooldown_retry_after: Option<i32>,
    rate_limited: bool,
    unhealthy: Option<crate::ModelHealthExclusion>,
}

static POOL_ROUND_ROBIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Shared text selection inputs from one database statement. Dispatch must still
/// recheck live eligibility and the selected credential/model revisions.
pub struct SharedVendorRoute {
    pub route: VendorRoute,
    pub supplier_available: bool,
    pub uses_media_offer: bool,
    pub cooling_down: bool,
}

#[derive(FromRow)]
struct SharedVendorRouteRow {
    #[sqlx(flatten)]
    route: VendorRouteRow,
    supplier_available: bool,
    uses_media_offer: bool,
    cooling_down: bool,
}

#[derive(FromRow)]
struct VendorRouteRow {
    #[sqlx(flatten)]
    metadata: VendorCatalogRow,
    credential_ciphertext: Vec<u8>,
}

impl VendorRouteRow {
    fn into_route(self) -> VendorRoute {
        let metadata = self.metadata.into_catalog();
        VendorRoute {
            model: metadata.model,
            vendor: metadata.vendor,
            provider_id: metadata.provider_id,
            personal_organization_id: metadata.personal_organization_id,
            access_scope: metadata.access_scope,
            credential_ciphertext: self.credential_ciphertext,
        }
    }
}

impl Store {
    /// Both database mappings and pools shadow static aliases, even when disabled.
    /// This startup check needs no credential material or route eligibility reads.
    pub async fn database_shadows_static_alias(&self, alias: &str) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM vendor_models WHERE alias=$1) OR EXISTS(SELECT 1 FROM model_route_pools WHERE alias=$1)",
        )
        .bind(alias)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Assign an installation-managed personal credential to one account.
    /// This does not activate routes, qualify commercial offers or grant credit.
    pub async fn assign_personal_vendor_owner(
        &self,
        vendor: Uuid,
        organization: Uuid,
        expected_revision: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_route_write().await?;
        let revision: i64 =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1 FOR UPDATE")
                .bind(vendor)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(StoreError::Conflict)?;
        let existing: Option<Uuid> = sqlx::query_scalar(
            "SELECT organization_id FROM personal_vendor_ownership WHERE vendor_id=$1",
        )
        .bind(vendor)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(existing) = existing {
            if existing != organization {
                return Err(StoreError::Conflict);
            }
            self.commit_route_write(tx).await?;
            return Ok(());
        }
        if revision != expected_revision {
            return Err(StoreError::Conflict);
        }
        // Model publication takes a shared vendor lock before checking ownership.
        // Our exclusive lock makes price removal and ownership assignment atomic
        // with respect to concurrent model configuration changes.
        let priced: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM vendor_models WHERE vendor_id=$1 AND pricing IS NOT NULL)",
        )
        .bind(vendor)
        .fetch_one(&mut *tx)
        .await?;
        if priced {
            return Err(StoreError::Conflict);
        }
        sqlx::query(
            "INSERT INTO personal_vendor_ownership(vendor_id,organization_id) VALUES($1,$2)",
        )
        .bind(vendor)
        .bind(organization)
        .execute(&mut *tx)
        .await
        .map_err(map_vendor_write_error)?;
        sqlx::query("UPDATE vendors SET revision=revision+1,updated_at=now() WHERE id=$1")
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        insert_audit(
            &mut tx,
            vendor,
            None,
            "personal_owner_assigned",
            revision + 1,
        )
        .await?;
        self.commit_route_write(tx).await?;
        Ok(())
    }

    /// Routing metadata only; never returns encrypted or plaintext credentials.
    pub async fn personal_vendor_organization(
        &self,
        vendor: Uuid,
    ) -> Result<Option<Uuid>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT organization_id FROM personal_vendor_ownership WHERE vendor_id=$1",
        )
        .bind(vendor)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Access scope for management reads. `None` means commercial/shared supply.
    pub async fn vendor_access_scope(
        &self,
        vendor: Uuid,
    ) -> Result<Option<VendorAccessScope>, StoreError> {
        let stored: Option<Option<String>> = sqlx::query_scalar(
            "SELECT access_scope FROM personal_vendor_ownership WHERE vendor_id=$1",
        )
        .bind(vendor)
        .fetch_optional(&self.pool)
        .await?;
        Ok(stored.flatten().map(|value| match value.as_str() {
            "internal" => VendorAccessScope::Internal,
            _ => VendorAccessScope::Personal,
        }))
    }

    /// Startup requires a master key even if saved credentials were revoked.
    /// Check registry presence without loading or sorting all configurations.
    pub async fn has_registered_vendors(&self) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vendors)")
            .fetch_one(&self.pool)
            .await?)
    }

    /// Compatibility list without pagination: never silently omit saved configurations.
    pub async fn vendors(&self) -> Result<Vec<VendorView>, StoreError> {
        let query = format!("SELECT {VENDOR_COLUMNS} FROM vendors ORDER BY name,id");
        Ok(sqlx::query_as::<_, VendorView>(&query)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Read all matching credential configurations without returning encrypted keys.
    /// This compatibility contract has no continuation cursor.
    pub async fn vendors_with_supplier(
        &self,
        supplier: Option<Uuid>,
    ) -> Result<Vec<Value>, StoreError> {
        // Group the scoped serving keys once. A correlated lateral aggregate
        // can walk the entire sibling mapping branch for every connection.
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(\
                'id',v.id,'name',COALESCE(NULLIF(m.key_alias,''),v.name),'vendor_name',v.name,'key_alias',m.key_alias,\
                'short_label',m.short_label,'key_last4',m.key_last4,'same_last4_disambiguator',m.same_last4_disambiguator,\
                'account_scope_key',m.account_scope_key,\
                'paused_at',CASE WHEN m.paused_at IS NOT NULL THEN to_char(m.paused_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,\
                'last_verified_at',CASE WHEN m.last_verified_at IS NOT NULL THEN to_char(m.last_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,\
                'last_verified_revision',m.last_verified_revision,\
                'last_verification_status',m.last_verification_status,\
                'last_verification_summary',m.last_verification_summary,\
                'active_vendor_revision',COALESCE(m.active_vendor_revision,v.revision),\
                'adapter',v.adapter,\
                'api_base',v.api_base,'enabled',v.enabled,'revision',v.revision,\
                'has_credential',octet_length(v.credential_ciphertext) > 0,\
                'owner_funded',EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id=v.id),\
                'access_scope',COALESCE((SELECT po.access_scope FROM personal_vendor_ownership po WHERE po.vendor_id=v.id),'commercial'),\
                'cooling_down',niu_vendor_cooldown_isolated(v.id),\
                'cooldown_until',(SELECT c.cooldown_until FROM vendor_cooldowns c WHERE c.vendor_id=v.id AND c.cooldown_until>statement_timestamp()),\
                'cooldown_awaiting_verification',niu_vendor_cooldown_isolated(v.id) AND NOT EXISTS (SELECT 1 FROM vendor_cooldowns c WHERE c.vendor_id=v.id AND c.cooldown_until>statement_timestamp()),\
                'unhealthy_model_count',(SELECT COUNT(*) FROM vendor_model_health mh WHERE mh.vendor_id=v.id AND niu_vendor_model_health_isolated(v.id, mh.model_alias)),\
                'rotation_pending',EXISTS (SELECT FROM vendor_onboarding_jobs j WHERE j.vendor_id=v.id AND j.job_kind='rotate_candidate' AND j.status IN ('queued','running','waiting_pricing','waiting_confirmation')),\
                'served_models_count',COALESCE(serving.total,0),\
                'healthy_served_models_count',COALESCE(serving.healthy,0),\
                'supplier',CASE WHEN p.id IS NULL THEN NULL ELSE jsonb_build_object('id',p.id,'slug',p.slug,'name',p.name) END\
             ) \
             FROM vendors v \
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id=v.id \
             LEFT JOIN vendor_supplier_ownership o ON o.vendor_id=v.id \
             LEFT JOIN provider_businesses p ON p.id=o.provider_id \
             LEFT JOIN (
                SELECT vm.vendor_id, count(*) AS total,
                       count(*) FILTER (WHERE NOT niu_vendor_cooldown_isolated(vm.vendor_id)
                                    AND NOT niu_vendor_model_health_isolated(vm.vendor_id,vm.alias)) AS healthy
                FROM niu_model_serving_keys vm
                WHERE vm.enabled AND ($1::uuid IS NULL OR vm.vendor_id IN (
                    SELECT vendor_id FROM vendor_supplier_ownership WHERE provider_id=$1
                ))
                GROUP BY vm.vendor_id
             ) serving ON serving.vendor_id=v.id
             WHERE ($1::uuid IS NULL OR p.id=$1) \
             ORDER BY p.name NULLS LAST,COALESCE(NULLIF(m.key_alias,''),v.name),v.id",
        )
        .bind(supplier)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn supplier_vendors(&self, supplier: Uuid) -> Result<Vec<VendorView>, StoreError> {
        let query = format!(
            "SELECT {VENDOR_COLUMNS} FROM vendors WHERE id IN (SELECT vendor_id FROM vendor_supplier_ownership WHERE provider_id=$1) ORDER BY name,id"
        );
        Ok(sqlx::query_as::<_, VendorView>(&query)
            .bind(supplier)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn vendor(&self, id: Uuid) -> Result<Option<VendorView>, StoreError> {
        let query = format!("SELECT {VENDOR_COLUMNS} FROM vendors WHERE id=$1");
        Ok(sqlx::query_as::<_, VendorView>(&query)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Page retained inference credentials for internal startup validation.
    /// Never return these ciphertexts in API responses or logs.
    pub async fn vendor_credential_page(
        &self,
        after: Option<Uuid>,
    ) -> Result<Vec<(Uuid, Vec<u8>)>, StoreError> {
        // Startup validation must include disabled and model-less Suppliers.
        // A retired credential is persisted as an empty bytea, not ciphertext;
        // never ask the cipher to decrypt that deliberate tombstone.
        // Keep ciphertext bounded and internal; never expose it through APIs.
        Ok(sqlx::query_as(
            "SELECT id,credential_ciphertext FROM vendors
             WHERE credential_ciphertext IS NOT NULL
               AND octet_length(credential_ciphertext)>0
               AND ($1::uuid IS NULL OR id>$1)
             ORDER BY id LIMIT 100",
        )
        .bind(after)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Return a vendor's encrypted credential for a server-side provider call.
    /// The ciphertext must never be returned by an API response or logged.
    pub async fn vendor_credential_ciphertext(
        &self,
        id: Uuid,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let row: Option<(Option<Vec<u8>>,)> =
            sqlx::query_as("SELECT credential_ciphertext FROM vendors WHERE id=$1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.and_then(|(ciphertext,)| ciphertext))
    }

    pub async fn vendor_by_name(&self, name: &str) -> Result<Option<VendorView>, StoreError> {
        let bootstrap_query =
            format!("SELECT {VENDOR_COLUMNS} FROM vendors WHERE bootstrap_name=$1");
        if let Some(vendor) = sqlx::query_as::<_, VendorView>(&bootstrap_query)
            .bind(name)
            .fetch_optional(&self.pool)
            .await?
        {
            return Ok(Some(vendor));
        }
        let query = format!("SELECT {VENDOR_COLUMNS} FROM vendors WHERE name=$1");
        Ok(sqlx::query_as::<_, VendorView>(&query)
            .bind(name)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn vendor_supplier(&self, vendor: Uuid) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',p.id,'slug',p.slug,'name',p.name) FROM vendor_supplier_ownership o JOIN provider_businesses p ON p.id=o.provider_id WHERE o.vendor_id=$1")
            .bind(vendor).fetch_optional(&self.pool).await?)
    }

    pub async fn associate_vendor_supplier(
        &self,
        vendor: Uuid,
        supplier: Uuid,
        expected_revision: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_route_write().await?;
        // Lock Supplier before configuration, matching offer publication.
        // Retain liveness through ownership commit so deletion cannot pass
        // its dependency check between this read and the insert.
        let exists: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR KEY SHARE",
        )
        .bind(supplier)
        .fetch_optional(&mut *tx)
        .await?;
        if exists.is_none() {
            return Err(StoreError::Conflict);
        }
        let revision: i64 =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1 FOR UPDATE")
                .bind(vendor)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(StoreError::Conflict)?;
        let existing: Option<Uuid> = sqlx::query_scalar(
            "SELECT provider_id FROM vendor_supplier_ownership WHERE vendor_id=$1",
        )
        .bind(vendor)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(existing) = existing {
            if existing != supplier {
                return Err(StoreError::Conflict);
            }
            self.commit_route_write(tx).await?;
            return Ok(());
        }
        if revision != expected_revision {
            return Err(StoreError::Conflict);
        }
        let conflicting_offer: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM provider_offers WHERE vendor_id=$1 AND provider_id<>$2)",
        )
        .bind(vendor)
        .bind(supplier)
        .fetch_one(&mut *tx)
        .await?;
        if conflicting_offer {
            return Err(StoreError::Conflict);
        }

        sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)")
            .bind(vendor)
            .bind(supplier)
            .execute(&mut *tx)
            .await?;
        Self::ensure_key_identity(&mut tx, vendor, None)
            .await?
            .ok_or(StoreError::Conflict)?;
        sqlx::query("UPDATE vendors SET revision=revision+1,updated_at=now() WHERE id=$1")
            .bind(vendor)
            .execute(&mut *tx)
            .await?;
        insert_audit(&mut tx, vendor, None, "supplier_associated", revision + 1).await?;
        self.commit_route_write(tx).await?;
        Ok(())
    }

    pub async fn create_vendor(&self, input: VendorInput) -> Result<VendorView, StoreError> {
        self.create_vendor_with_supplier(input, false).await
    }

    /// Opt-in business creation shares the configuration transaction: a failed
    /// configuration write cannot leave an orphan Provider or ownership record.
    pub async fn create_vendor_with_supplier(
        &self,
        input: VendorInput,
        create_supplier: bool,
    ) -> Result<VendorView, StoreError> {
        self.create_vendor_for_supplier(input, create_supplier, None)
            .await
    }

    /// Create a credential configuration and its business ownership atomically.
    pub async fn create_vendor_for_supplier(
        &self,
        input: VendorInput,
        create_supplier: bool,
        existing_supplier: Option<Uuid>,
    ) -> Result<VendorView, StoreError> {
        self.create_vendor_with_personal_owner(input, create_supplier, existing_supplier, None)
            .await
    }

    /// Save credential ownership in the same transaction as credential creation.
    pub async fn create_vendor_with_personal_owner(
        &self,
        input: VendorInput,
        create_supplier: bool,
        existing_supplier: Option<Uuid>,
        personal_owner: Option<Uuid>,
    ) -> Result<VendorView, StoreError> {
        self.create_vendor_with_access_scope(
            input,
            create_supplier,
            existing_supplier,
            personal_owner,
            VendorAccessScope::Personal,
        )
        .await
    }

    /// Save access scope in the same transaction as credential creation. Internal
    /// scope still records the funding account and never becomes commercial supply.
    pub async fn create_vendor_with_access_scope(
        &self,
        input: VendorInput,
        create_supplier: bool,
        existing_supplier: Option<Uuid>,
        personal_owner: Option<Uuid>,
        access_scope: VendorAccessScope,
    ) -> Result<VendorView, StoreError> {
        validate_vendor(&input)?;
        if create_supplier && existing_supplier.is_some() {
            return Err(StoreError::InvalidVendor);
        }
        if access_scope.is_internal() && personal_owner.is_none() {
            return Err(StoreError::InvalidVendor);
        }
        let mut transaction = self.begin_route_write().await?;
        if let Some(id) = existing_supplier {
            let exists: Option<Uuid> =
                sqlx::query_scalar("SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR KEY SHARE")
                    .bind(id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            if exists.is_none() {
                return Err(StoreError::Conflict);
            }
        }
        let supplier = if create_supplier {
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO provider_businesses(id,name,slug) VALUES($1,$2,$3)")
                .bind(id)
                .bind(input.name.trim())
                .bind(crate::workspace_creation::workspace_slug_from_name(
                    &input.name,
                ))
                .execute(&mut *transaction)
                .await?;
            sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id) VALUES($1,'provider_created',$1)")
                .bind(id).execute(&mut *transaction).await?;
            Some(id)
        } else {
            existing_supplier
        };
        let query = format!(
            "INSERT INTO vendors(id,name,adapter,api_base,enabled,credential_ciphertext) \
             VALUES($1,$2,$3,$4,$5,$6) RETURNING {VENDOR_COLUMNS}"
        );
        let vendor = sqlx::query_as::<_, VendorView>(&query)
            .bind(input.id)
            .bind(&input.name)
            .bind(&input.adapter)
            .bind(&input.api_base)
            .bind(input.enabled)
            .bind(&input.credential_ciphertext)
            .fetch_one(&mut *transaction)
            .await
            .map_err(map_vendor_write_error)?;
        insert_audit(
            &mut transaction,
            vendor.id,
            None,
            "vendor_created",
            vendor.revision,
        )
        .await?;
        if let Some(supplier) = supplier {
            sqlx::query(
                "INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)",
            )
            .bind(vendor.id)
            .bind(supplier)
            .execute(&mut *transaction)
            .await?;
            insert_audit(
                &mut transaction,
                vendor.id,
                None,
                "supplier_associated",
                vendor.revision,
            )
            .await?;
        }
        if let Some(owner) = personal_owner {
            sqlx::query(
                "INSERT INTO personal_vendor_ownership(vendor_id,organization_id,access_scope) VALUES($1,$2,$3)",
            )
            .bind(vendor.id)
            .bind(owner)
            .bind(access_scope.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(map_vendor_write_error)?;
            insert_audit(
                &mut transaction,
                vendor.id,
                None,
                "personal_owner_assigned",
                vendor.revision,
            )
            .await?;
        }
        Self::ensure_key_identity(&mut transaction, vendor.id, None)
            .await?
            .ok_or(StoreError::Conflict)?;
        self.commit_route_write(transaction).await?;
        Ok(vendor)
    }

    /// Import catalog discoveries without changing existing routes or prices.
    /// Shared commercial discoveries start disabled until explicitly configured.
    /// Collisions against aliases already owned by other Providers or route pools
    /// are deterministically disambiguated within the serialized route-write
    /// transaction so connecting another Provider never aborts import with 409.
    pub async fn import_discovered_vendor_models(
        &self,
        vendor: Uuid,
        expected_revision: i64,
        entries: Vec<VendorModelInput>,
    ) -> Result<usize, StoreError> {
        Ok(self
            .import_vendor_models_with_aliases(vendor, expected_revision, entries)
            .await?
            .0)
    }

    /// Return persisted aliases so probes and pricing use the same routes as discovery.
    pub async fn import_vendor_models_with_aliases(
        &self,
        vendor: Uuid,
        expected_revision: i64,
        entries: Vec<VendorModelInput>,
    ) -> Result<(usize, std::collections::BTreeMap<String, String>), StoreError> {
        for entry in &entries {
            validate_model(entry)?;
        }
        if entries
            .iter()
            .any(|e| e.pricing.is_some() || e.public_catalog || e.expected_revision.is_some())
        {
            return Err(StoreError::InvalidVendor);
        }
        let mut tx = self.begin_route_write().await?;
        let current: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1 FOR UPDATE")
                .bind(vendor)
                .fetch_optional(&mut *tx)
                .await?;
        if current != Some(expected_revision) {
            return Err(StoreError::Conflict);
        }
        let (owner_funded, personal_only, access_mode, allowlisted, blocklisted): (
            bool,
            bool,
            String,
            Vec<String>,
            Vec<String>,
        ) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=$1), \
                    EXISTS(SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=$1 AND access_scope='personal'), \
                    COALESCE((SELECT p.model_access_mode FROM vendor_supplier_ownership o JOIN provider_businesses p ON p.id=o.provider_id WHERE o.vendor_id=$1), 'all'), \
                    COALESCE((SELECT p.allowlisted_models FROM vendor_supplier_ownership o JOIN provider_businesses p ON p.id=o.provider_id WHERE o.vendor_id=$1), '{}'::text[]), \
                    COALESCE((SELECT p.blocklisted_models FROM vendor_supplier_ownership o JOIN provider_businesses p ON p.id=o.provider_id WHERE o.vendor_id=$1), '{}'::text[])",
        )
        .bind(vendor)
        .fetch_one(&mut *tx)
        .await?;
        let publish_public_catalog = !personal_only;

        let upstreams = entries
            .iter()
            .map(|e| e.upstream_model.as_str())
            .collect::<Vec<_>>();
        // Paused siblings still own their mappings. Prefer the planned alias
        // when multiple explicit mappings exist for the same upstream.
        let existing: Vec<(String, String)> = sqlx::query_as(
            "SELECT upstream_model, alias FROM vendor_models
             WHERE upstream_model = ANY($2) AND niu_vendor_matches_model_pool($1, alias)
             ORDER BY alias",
        )
        .bind(vendor)
        .bind(&upstreams)
        .fetch_all(&mut *tx)
        .await?;
        let existing_set: HashSet<_> = existing.iter().collect();
        let mut aliases = std::collections::BTreeMap::new();
        for (upstream, alias) in &existing {
            aliases
                .entry(upstream.clone())
                .or_insert_with(|| alias.clone());
        }
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for entry in entries {
            if !seen.insert(entry.upstream_model.clone()) {
                continue;
            }
            if existing_set.contains(&(entry.upstream_model.clone(), entry.alias.clone())) {
                aliases.insert(entry.upstream_model, entry.alias);
            } else if !aliases.contains_key(&entry.upstream_model) {
                pending.push(entry);
            }
        }
        // Reserve every preferred alias before allocating suffixes. Search only
        // this batch's candidates, including names held by route pools.
        let preferred = pending.iter().map(|e| e.alias.clone()).collect::<Vec<_>>();
        let mut taken: HashSet<String> = occupied_import_aliases(&mut tx, &preferred).await?;
        let mut unresolved = Vec::new();
        for entry in &pending {
            if taken.insert(entry.alias.clone()) {
                aliases.insert(entry.upstream_model.clone(), entry.alias.clone());
            } else {
                if entry.capabilities.get("video_schema").is_some() {
                    return Err(StoreError::Conflict);
                }
                unresolved.push(entry);
            }
        }
        while !unresolved.is_empty() {
            let candidates = unresolved
                .iter()
                .map(|entry| {
                    let alias =
                        resolve_available_import_alias(&entry.alias, &entry.upstream_model, &taken);
                    taken.insert(alias.clone());
                    alias
                })
                .collect::<Vec<_>>();
            let occupied = occupied_import_aliases(&mut tx, &candidates).await?;
            unresolved = unresolved
                .into_iter()
                .zip(candidates)
                .filter_map(|(entry, alias)| {
                    if occupied.contains(&alias) {
                        return Some(entry);
                    }
                    aliases.insert(entry.upstream_model.clone(), alias);
                    None
                })
                .collect();
        }

        let mut inserted = 0;
        for entry in pending {
            let resolved_alias = &aliases[&entry.upstream_model];
            let policy_enabled = match access_mode.as_str() {
                "allowlist" => allowlisted
                    .iter()
                    .any(|item| item == resolved_alias || item == &entry.alias),
                "blocklist" => !blocklisted
                    .iter()
                    .any(|item| item == resolved_alias || item == &entry.alias),
                _ => true,
            };
            let result = sqlx::query(
                "INSERT INTO vendor_models(alias,vendor_id,upstream_model,public_catalog,enabled,capabilities,pricing) \
                 VALUES($1,$2,$3,$4,$5,$6,NULL)",
            )
            .bind(resolved_alias)
            .bind(vendor)
            .bind(&entry.upstream_model)
            .bind(publish_public_catalog)
            .bind(entry.enabled && owner_funded && policy_enabled)
            .bind(entry.capabilities)
            .execute(&mut *tx)
            .await
            .map_err(map_vendor_write_error)?;
            if result.rows_affected() > 0 {
                insert_audit(
                    &mut tx,
                    vendor,
                    Some(resolved_alias),
                    "vendor_model_created",
                    1,
                )
                .await?;
                inserted += 1;
            }
        }
        self.commit_route_write(tx).await?;
        Ok((inserted, aliases))
    }

    /// Disable a Provider connection without deleting its historical rows.
    /// The credential is erased and an immutable audit event is appended.
    /// Model mappings are disabled only when no other enabled sibling API key
    /// remains in the same Provider endpoint pool. In-flight attempts keep
    /// their pinned snapshot.
    pub async fn retire_vendor(&self, id: Uuid) -> Result<Option<VendorView>, StoreError> {
        let mut transaction = self.begin_route_write().await?;
        let revision: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(map_vendor_write_error)?;
        let Some(revision) = revision else {
            self.commit_route_write(transaction).await?;
            return Ok(None);
        };
        let has_enabled_sibling: bool = sqlx::query_scalar(
            "SELECT EXISTS ( \
                 SELECT 1 \
                 FROM vendors self_v \
                 JOIN vendor_supplier_ownership own_self ON own_self.vendor_id = self_v.id \
                 JOIN vendor_supplier_ownership own_sib \
                   ON own_sib.provider_id = own_self.provider_id AND own_sib.vendor_id <> self_v.id \
                 JOIN vendors sib ON sib.id = own_sib.vendor_id \
                 LEFT JOIN personal_vendor_ownership po_self ON po_self.vendor_id = self_v.id \
                 LEFT JOIN personal_vendor_ownership po_sib ON po_sib.vendor_id = sib.id \
                 WHERE self_v.id = $1 \
                   AND sib.enabled \
                   AND octet_length(sib.credential_ciphertext) > 0 \
                   AND sib.adapter = self_v.adapter \
                   AND rtrim(sib.api_base, '/') = rtrim(self_v.api_base, '/') \
                   AND po_self.organization_id IS NOT DISTINCT FROM po_sib.organization_id \
                   AND po_self.access_scope IS NOT DISTINCT FROM po_sib.access_scope \
             )",
        )
        .bind(id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_vendor_write_error)?;
        let revision = revision + 1;
        sqlx::query(
            "UPDATE vendors SET enabled=false,credential_ciphertext=''::bytea,              revision=$2,updated_at=now() WHERE id=$1",
        )
        .bind(id)
        .bind(revision)
        .execute(&mut *transaction)
        .await
        .map_err(map_vendor_write_error)?;
        if !has_enabled_sibling {
            sqlx::query(
                "UPDATE vendor_models SET enabled=false,revision=revision+1 WHERE vendor_id=$1",
            )
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(map_vendor_write_error)?;
        }
        sqlx::query(
            "UPDATE vendor_credential_metadata
             SET retired_at = COALESCE(retired_at, clock_timestamp()),
                 active_vendor_revision = $2,
                 updated_at = clock_timestamp()
             WHERE vendor_id = $1",
        )
        .bind(id)
        .bind(revision)
        .execute(&mut *transaction)
        .await
        .map_err(map_vendor_write_error)?;
        insert_audit(&mut transaction, id, None, "vendor_retired", revision).await?;
        self.commit_route_write(transaction).await?;
        self.vendor(id).await
    }

    pub async fn update_vendor(
        &self,
        id: Uuid,
        update: VendorUpdate,
    ) -> Result<VendorView, StoreError> {
        let (vendor, _) = self
            .update_vendor_with_actor(id, update, crate::OperatorAuditActor::Installation, false)
            .await?;
        Ok(vendor)
    }

    /// Update an upstream connection's metadata (`name`, `api_base`, `enabled`)
    /// or attach an initial credential to a credential-less connection.
    ///
    /// Security & health-evidence invariants:
    /// - Connections that ALREADY store a credential (`has_credential = true`)
    ///   CANNOT overwrite `credential_ciphertext` directly via PUT; they MUST
    ///   use candidate-before-cutover verified rotation (`POST /rotate`).
    /// - Reconnecting a credential-less connection rejects re-submitting the
    ///   identical previous key (`credential_hmac_sha256` match), never deletes
    ///   `vendor_model_health` or `vendor_cooldowns`, and never silently
    ///   re-authorizes commercial offers without live execution evidence.
    /// - Metadata-only edits (rename, `api_base` edit, disable/enable toggle)
    ///   NEVER clear or launder per-model health / `Retry-After` / cooldown
    ///   isolation (including on legacy connections without a
    ///   `vendor_credential_metadata` row), and cannot bypass `POST /resume`
    ///   re-verification for paused credentials (`paused_at IS NOT NULL`).
    pub async fn update_vendor_with_actor(
        &self,
        id: Uuid,
        update: VendorUpdate,
        actor: crate::OperatorAuditActor,
        preserve_active_offers: bool,
    ) -> Result<(VendorView, usize), StoreError> {
        self.update_vendor_with_actor_and_hmac(id, update, actor, preserve_active_offers, None)
            .await
    }

    pub async fn update_vendor_with_actor_and_hmac(
        &self,
        id: Uuid,
        update: VendorUpdate,
        _actor: crate::OperatorAuditActor,
        _preserve_active_offers: bool,
        new_credential_hmac: Option<&[u8]>,
    ) -> Result<(VendorView, usize), StoreError> {
        validate_vendor_update(&update)?;
        let mut transaction = self.begin_route_write().await?;
        let current: Option<(String, bool, i64, bool)> = sqlx::query_as(
            "SELECT api_base, enabled, revision, octet_length(credential_ciphertext) > 0 \
             FROM vendors WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((_current_api_base, current_enabled, current_revision, current_has_credential)) =
            current
        else {
            return Err(StoreError::Conflict);
        };
        if current_revision != update.expected_revision {
            return Err(StoreError::Conflict);
        }

        type MetaGuardRow = (Option<i64>, Option<bool>, Option<bool>, Option<Vec<u8>>);
        let meta: Option<MetaGuardRow> = sqlx::query_as(
            "SELECT active_vendor_revision, paused_at IS NOT NULL, retired_at IS NOT NULL, \
                    credential_hmac_sha256 \
             FROM vendor_credential_metadata WHERE vendor_id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *transaction)
        .await?;
        let meta_active_rev = meta.as_ref().and_then(|m| m.0);
        let meta_is_paused = meta.as_ref().and_then(|m| m.1).unwrap_or(false);
        let meta_prev_hmac = meta.as_ref().and_then(|m| m.3.as_deref());

        let key_changed = update.credential_ciphertext.is_some();
        if key_changed {
            // Active / already-configured connections MUST go through verified
            // candidate rotation (`POST /rotate`), never blind PUT overwrite.
            if current_has_credential {
                return Err(StoreError::SafeKeyRotationRequired);
            }
            let has_active_offers: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM provider_offers WHERE vendor_id = $1 AND active)",
            )
            .bind(id)
            .fetch_one(&mut *transaction)
            .await?;
            if has_active_offers {
                return Err(StoreError::SafeKeyRotationRequired);
            }
            // Reject re-submitting the identical old secret after retirement/erasure.
            if let (Some(incoming), Some(prev)) = (new_credential_hmac, meta_prev_hmac)
                && incoming == prev
            {
                return Err(StoreError::DuplicateCredential);
            }
        } else if !current_enabled && update.enabled && meta_is_paused {
            // Paused connections MUST be re-verified via POST /resume before serving again.
            return Err(StoreError::ResumeReverificationRequired);
        }

        let query = format!(
            "UPDATE vendors SET name=$1,api_base=$2,enabled=$3, \
             credential_ciphertext=COALESCE($4,credential_ciphertext), \
             revision=revision+1,updated_at=now() \
             WHERE id=$5 AND revision=$6 RETURNING {VENDOR_COLUMNS}"
        );
        let vendor = sqlx::query_as::<_, VendorView>(&query)
            .bind(&update.name)
            .bind(&update.api_base)
            .bind(update.enabled)
            .bind(update.credential_ciphertext.as_deref())
            .bind(id)
            .bind(update.expected_revision)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(map_vendor_write_error)?
            .ok_or(StoreError::Conflict)?;
        insert_audit(
            &mut transaction,
            vendor.id,
            None,
            "vendor_updated",
            vendor.revision,
        )
        .await?;

        // NEVER delete `vendor_model_health` or `vendor_cooldowns`, and NEVER
        // allow metadata-only revision bumps (rename / disable-enable / api_base
        // edit) or unverified credential reconnects to launder unrecovered
        // health, Retry-After, or cooldown isolation!
        //
        // When `vendor_credential_metadata` is absent (legacy connection),
        // `COALESCE(m.active_vendor_revision, v.revision)` falls back to
        // `v.revision`. Carry forward any unrecovered isolation rows bound to
        // `current_revision` so bumping `v.revision` cannot silently detach them.
        if meta_active_rev.is_none() {
            let has_model_health: Option<String> =
                sqlx::query_scalar("SELECT to_regclass('vendor_model_health')::text")
                    .fetch_one(&mut *transaction)
                    .await?;
            if has_model_health.is_some() {
                sqlx::query(
                    "UPDATE vendor_model_health \
                     SET vendor_revision = $2 \
                     WHERE vendor_id = $1 \
                       AND status <> 'healthy' \
                       AND vendor_revision = $3",
                )
                .bind(id)
                .bind(vendor.revision)
                .bind(current_revision)
                .execute(&mut *transaction)
                .await?;
            }
            sqlx::query(
                "UPDATE vendor_cooldowns \
                 SET tripped_vendor_revision = $2 \
                 WHERE vendor_id = $1 \
                   AND recovery_required \
                   AND tripped_vendor_revision = $3",
            )
            .bind(id)
            .bind(vendor.revision)
            .bind(current_revision)
            .execute(&mut *transaction)
            .await?;
        }

        // For credential-less reconnects with a metadata row, preserve any
        // active health/cooldown isolation rather than advancing past it; only
        // update secret metadata (`credential_hmac_sha256` / `retired_at`) when
        // no unrecovered health/cooldown isolation exists on the previous rev.
        if key_changed && meta.is_some() {
            let has_unrecovered_isolation: bool = sqlx::query_scalar(
                "SELECT niu_vendor_cooldown_isolated($1) OR EXISTS(\
                    SELECT 1 FROM vendor_model_health mh \
                    WHERE mh.vendor_id = $1 \
                      AND niu_vendor_model_health_isolated($1, mh.model_alias)\
                )",
            )
            .bind(id)
            .fetch_one(&mut *transaction)
            .await?;
            sqlx::query(
                "UPDATE vendor_credential_metadata \
                 SET credential_secret_revision = CASE WHEN $4 THEN credential_secret_revision ELSE $2 END, \
                     active_vendor_revision = CASE WHEN $4 THEN active_vendor_revision ELSE $2 END, \
                     credential_hmac_sha256 = COALESCE($3, credential_hmac_sha256), \
                     retired_at = NULL, \
                     last_rotated_at = clock_timestamp(), \
                     updated_at = clock_timestamp() \
                 WHERE vendor_id = $1",
            )
            .bind(vendor.id)
            .bind(vendor.revision)
            .bind(new_credential_hmac)
            .bind(has_unrecovered_isolation)
            .execute(&mut *transaction)
            .await?;
        }

        // Direct PUT never silently re-authorizes commercial offers without
        // verified candidate execution evidence (`reauthorized = 0`).
        self.commit_route_write(transaction).await?;
        Ok((vendor, 0))
    }

    /// Compatibility list: return every mapping; this contract has no continuation cursor.
    pub async fn vendor_models(&self, id: Uuid) -> Result<Vec<VendorModelView>, StoreError> {
        let query =
            format!("SELECT {MODEL_COLUMNS} FROM vendor_models WHERE vendor_id=$1 ORDER BY alias");
        Ok(sqlx::query_as::<_, VendorModelView>(&query)
            .bind(id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Candidate mappings for an explicit verification. This lookup does not
    /// authorize a key for inference.
    pub async fn vendor_pool_models(&self, id: Uuid) -> Result<Vec<VendorModelView>, StoreError> {
        let query = format!(
            "SELECT {MODEL_COLUMNS} FROM vendor_models WHERE niu_vendor_matches_model_pool($1, alias) ORDER BY alias"
        );
        Ok(sqlx::query_as::<_, VendorModelView>(&query)
            .bind(id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Return all models served by this connection, including pooled sibling
    /// keys that serve routes registered under another key on the same Provider.
    pub async fn vendor_served_models(&self, id: Uuid) -> Result<Vec<VendorModelView>, StoreError> {
        let query = format!(
            "SELECT {MODEL_COLUMNS} FROM vendor_models WHERE niu_vendor_serves_model($1, alias) ORDER BY alias"
        );
        Ok(sqlx::query_as::<_, VendorModelView>(&query)
            .bind(id)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Management read: availability uses the same eligibility checks as dispatch.
    /// Keep this read-only field out of model configuration writes.
    /// Return all mappings: a silent row cap makes saved configuration inaccessible.
    pub async fn vendor_models_with_availability(
        &self,
        id: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        Ok(sqlx::query_scalar::<_, Value>(concat!(
            "WITH model_scope AS MATERIALIZED (SELECT alias FROM vendor_models WHERE vendor_id=$1)",
            include_str!("provider_model_health.sql"),
            include_str!("provider_offer_state.sql"),
            "SELECT jsonb_build_object(
                'alias',m.alias,'vendor_id',m.vendor_id,'upstream_model',m.upstream_model,
                'public_model_id',CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id)
                    AND NOT (m.capabilities ? 'video_schema') THEN COALESCE(
                        niu_public_model_id(v.api_base,m.upstream_model),
                        (SELECT p.alias
                         FROM model_route_pools p
                         WHERE p.organization_id IS NULL
                           AND p.provider_managed
                           AND p.enabled
                           AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias, 'enabled', true))
                         ORDER BY p.alias ASC
                         LIMIT 1)
                    ) END,
                'public_catalog',m.public_catalog,'enabled',m.enabled,
                'owner_funded',EXISTS (SELECT 1 FROM personal_vendor_ownership o WHERE o.vendor_id=v.id),
                'has_text_offer',",include_str!("route_has_text_offer.sql"),",
                'capabilities',m.capabilities,'pricing',m.pricing,'revision',m.revision,
                'configured_enabled',m.enabled AND h.has_key,
                'upstream_isolated',m.enabled AND h.has_key AND NOT h.healthy,
                'health_issue',CASE WHEN m.enabled AND h.has_key AND NOT h.healthy THEN h.isolation_reason END,
                'available',m.enabled AND h.healthy
                    AND (EXISTS (SELECT 1 FROM personal_vendor_ownership o WHERE o.vendor_id=v.id)
                         OR (state.id IS NULL OR (state.active AND state.qualified AND state.vendor_id=m.vendor_id))))
             FROM vendor_models m JOIN model_health h ON h.alias=m.alias JOIN vendors v ON v.id=m.vendor_id
             LEFT JOIN offer_state state ON state.model_alias=m.alias
             WHERE m.vendor_id=$1 ORDER BY m.alias",
        ))
        .bind(id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn upsert_vendor_model(
        &self,
        vendor_id: Uuid,
        mut input: VendorModelInput,
    ) -> Result<VendorModelView, StoreError> {
        // The marker is derived from the locked mapping, never from a client flag.
        if let Some(catalog) = input
            .capabilities
            .get_mut("catalog")
            .and_then(Value::as_object_mut)
        {
            catalog.remove("name_pinned");
        }
        validate_model(&input)?;
        let mut transaction = self.begin_route_write().await?;
        // Serialize the ownership check with personal-owner assignment, including
        // initial model creation. Conflicting configuration must fail at save.
        sqlx::query("SELECT id FROM vendors WHERE id=$1 FOR SHARE")
            .bind(vendor_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(StoreError::Conflict)?;
        if input.pricing.is_some() {
            let personal: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=$1)",
            )
            .bind(vendor_id)
            .fetch_one(&mut *transaction)
            .await?;
            if personal {
                return Err(StoreError::InvalidVendor);
            }
        }
        let (model, action) = match input.expected_revision {
            None => {
                let query = format!(
                    "INSERT INTO vendor_models(alias,vendor_id,upstream_model,public_catalog,enabled,capabilities,pricing) \
                     VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING {MODEL_COLUMNS}"
                );
                let model = sqlx::query_as::<_, VendorModelView>(&query)
                    .bind(&input.alias)
                    .bind(vendor_id)
                    .bind(&input.upstream_model)
                    .bind(input.public_catalog)
                    .bind(input.enabled)
                    .bind(&input.capabilities)
                    .bind(&input.pricing)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(map_vendor_write_error)?;
                (model, "vendor_model_created")
            }
            Some(expected_revision) => {
                let previous = sqlx::query_as::<_, VendorModelView>(&format!(
                    "SELECT {MODEL_COLUMNS} FROM vendor_models WHERE alias=$1 AND vendor_id=$2 AND revision=$3 FOR UPDATE"
                ))
                .bind(&input.alias)
                .bind(vendor_id)
                .bind(expected_revision)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(StoreError::Conflict)?;
                let name_only = apply_catalog_name(&previous, &mut input)?;
                if name_only {
                    // Reuse the descriptive refresh guard only for an exact name edit.
                    sqlx::query(
                        "SELECT set_config('niu.capability_backfill', 'catalog_refresh', true)",
                    )
                    .execute(&mut *transaction)
                    .await?;
                } else if previous.upstream_model == input.upstream_model
                    && previous.pricing == input.pricing
                    && previous.enabled == input.enabled
                    && previous.public_catalog == input.public_catalog
                    && only_gemini_output_flags_changed(&previous.capabilities, &input.capabilities)
                    && sqlx::query_scalar::<_, bool>(
                        "SELECT adapter='gemini' FROM vendors WHERE id=$1",
                    )
                    .bind(vendor_id)
                    .fetch_one(&mut *transaction)
                    .await?
                {
                    // The database independently checks the same three keys.
                    sqlx::query("SELECT set_config('niu.capability_backfill', 'v2', true)")
                        .execute(&mut *transaction)
                        .await?;
                } else if previous.upstream_model == input.upstream_model
                    && previous.pricing == input.pricing
                    && only_native_text_protocol_capabilities_changed(
                        &previous.capabilities,
                        &input.capabilities,
                    )
                {
                    sqlx::query("SELECT set_config('niu.protocol_qualification', 'v1', true)")
                        .execute(&mut *transaction)
                        .await?;
                }
                let query = format!(
                    "UPDATE vendor_models SET upstream_model=$1,public_catalog=$2,enabled=$3, \
                     capabilities=$4,pricing=$5,revision=revision+1,updated_at=now() \
                     WHERE alias=$6 AND vendor_id=$7 AND revision=$8 RETURNING {MODEL_COLUMNS}"
                );
                let model = sqlx::query_as::<_, VendorModelView>(&query)
                    .bind(&input.upstream_model)
                    .bind(input.public_catalog)
                    .bind(input.enabled)
                    .bind(&input.capabilities)
                    .bind(&input.pricing)
                    .bind(&input.alias)
                    .bind(vendor_id)
                    .bind(expected_revision)
                    .fetch_optional(&mut *transaction)
                    .await
                    .map_err(map_vendor_write_error)?
                    .ok_or(StoreError::Conflict)?;
                (model, "vendor_model_updated")
            }
        };
        insert_audit(
            &mut transaction,
            vendor_id,
            Some(&model.alias),
            action,
            model.revision,
        )
        .await?;
        self.commit_route_write(transaction).await?;
        Ok(model)
    }

    /// Persist verified native text protocol capability flags (`supports_responses`,
    /// `supports_messages*`) without invalidating active supplier offers or forcing
    /// procurement agreements to be re-signed.
    pub async fn update_vendor_model_native_protocols(
        &self,
        vendor_id: Uuid,
        expected_vendor_revision: i64,
        alias: &str,
        capabilities: Value,
        expected_revision: Option<i64>,
    ) -> Result<VendorModelView, StoreError> {
        let mut transaction = self.begin_route_write().await?;
        sqlx::query("SELECT id FROM vendors WHERE id=$1 AND revision=$2 FOR SHARE")
            .bind(vendor_id)
            .bind(expected_vendor_revision)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(StoreError::Conflict)?;
        let current: Option<(i64, Value)> = sqlx::query_as(
            "SELECT revision, capabilities FROM vendor_models \
             WHERE alias=$1 AND vendor_id=$2 FOR UPDATE",
        )
        .bind(alias)
        .bind(vendor_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((current_revision, current_caps)) = current else {
            return Err(StoreError::Conflict);
        };
        if let Some(expected) = expected_revision
            && current_revision != expected
        {
            return Err(StoreError::Conflict);
        }
        if !only_native_text_protocol_capabilities_changed(&current_caps, &capabilities) {
            return Err(StoreError::InvalidVendor);
        }
        sqlx::query("SELECT set_config('niu.protocol_qualification', 'v1', true)")
            .execute(&mut *transaction)
            .await?;
        let query = format!(
            "UPDATE vendor_models SET capabilities=$1, revision=revision+1, updated_at=now() \
             WHERE alias=$2 AND vendor_id=$3 AND revision=$4 RETURNING {MODEL_COLUMNS}"
        );
        let model = sqlx::query_as::<_, VendorModelView>(&query)
            .bind(&capabilities)
            .bind(alias)
            .bind(vendor_id)
            .bind(current_revision)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(map_vendor_write_error)?
            .ok_or(StoreError::Conflict)?;
        insert_audit(
            &mut transaction,
            vendor_id,
            Some(&model.alias),
            "vendor_model_protocols_qualified",
            model.revision,
        )
        .await?;
        self.commit_route_write(transaction).await?;
        Ok(model)
    }

    /// Resolve stored database routes whether enabled or disabled. Callers must
    /// inspect both enabled flags before dispatch; retaining disabled records
    /// prevents an older static alias from silently becoming active again.
    pub async fn vendor_route(&self, alias: &str) -> Result<Option<VendorRoute>, StoreError> {
        let query = route_query("WHERE m.alias=$1");
        Ok(sqlx::query_as::<_, VendorRouteRow>(&query)
            .bind(alias)
            .fetch_optional(&self.pool)
            .await?
            .map(VendorRouteRow::into_route))
    }

    /// Keep disabled and personal mappings present so they cannot fall back to
    /// static aliases. Ownership, offer kind and availability share the route read.
    pub async fn shared_vendor_route(
        &self,
        alias: &str,
    ) -> Result<Option<SharedVendorRoute>, StoreError> {
        let query = format!(
            "SELECT route.*,niu_supplier_model_route_available(route.alias) AS supplier_available, \
             EXISTS(SELECT 1 FROM provider_offers o JOIN provider_offer_revisions r ON r.id=o.current_revision \
             WHERE o.model_alias=route.alias AND r.rate_kind='media') AS uses_media_offer, \
             niu_vendor_cooldown_isolated(route.vendor_id) AS cooling_down \
             FROM ({}) route",
            route_query("WHERE m.alias=$1")
        );
        Ok(sqlx::query_as::<_, SharedVendorRouteRow>(&query)
            .bind(alias)
            .fetch_optional(&self.pool)
            .await?
            .map(|row| SharedVendorRoute {
                route: row.route.into_route(),
                supplier_available: row.supplier_available,
                uses_media_offer: row.uses_media_offer,
                cooling_down: row.cooling_down,
            }))
    }

    /// Resolve a managed model alias with automatic same-Provider multi-key pooling.
    /// Enabled API keys belonging to the same Provider, adapter, normalized api_base,
    /// and ownership/access scope are load-balanced via round-robin while skipping
    /// disabled, excluded, cooling-down, and currently RPM-saturated credentials.
    pub async fn resolve_pooled_vendor_route(
        &self,
        alias: &str,
        excluded_vendors: &[Uuid],
    ) -> Result<Option<PooledRouteSelection>, StoreError> {
        let has_model_health = self.has_vendor_model_health_table().await?;
        Self::resolve_pooled_vendor_route_with_executor(
            &self.pool,
            has_model_health,
            alias,
            excluded_vendors,
        )
        .await
    }

    async fn resolve_pooled_vendor_route_with_executor<'e>(
        executor: impl sqlx::Executor<'e, Database = Postgres>,
        has_model_health: bool,
        alias: &str,
        excluded_vendors: &[Uuid],
    ) -> Result<Option<PooledRouteSelection>, StoreError> {
        let unhealthy_select = if has_model_health {
            "niu_vendor_model_health_isolated(v.id, pr.alias) AS unhealthy, \
             mh_live.status AS unhealthy_status, \
             mh_live.http_status AS unhealthy_http_status, \
             CASE WHEN mh_live.unhealthy_until IS NOT NULL THEN to_char(mh_live.unhealthy_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS unhealthy_until, \
             COALESCE(mh_live.unhealthy_until > statement_timestamp(), FALSE) AS unhealthy_cooling_down, \
             CASE WHEN mh_live.unhealthy_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh_live.unhealthy_until - statement_timestamp())))::int) ELSE NULL END AS unhealthy_retry_after, \
             CASE WHEN mh_live.retry_after_until IS NOT NULL THEN to_char(mh_live.retry_after_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS unhealthy_retry_after_until, \
             CASE WHEN mh_live.retry_after_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh_live.retry_after_until - statement_timestamp())))::int) ELSE NULL END AS unhealthy_retry_after_remaining, \
             mh_live.auto_recheck_state AS unhealthy_auto_state, \
             mh_live.auto_recheck_blocked_reason AS unhealthy_auto_reason"
        } else {
            "false AS unhealthy, \
             NULL::text AS unhealthy_status, \
             NULL::int AS unhealthy_http_status, \
             NULL::text AS unhealthy_until, \
             false AS unhealthy_cooling_down, \
             NULL::int AS unhealthy_retry_after, \
             NULL::text AS unhealthy_retry_after_until, \
             NULL::int AS unhealthy_retry_after_remaining, \
             NULL::text AS unhealthy_auto_state, \
             NULL::text AS unhealthy_auto_reason"
        };
        let unhealthy_join = if has_model_health {
            "LEFT JOIN vendor_model_health mh_live ON mh_live.vendor_id = v.id AND mh_live.model_alias = pr.alias AND niu_vendor_model_health_isolated(v.id, pr.alias)"
        } else {
            ""
        };
        let query = format!(
            "WITH primary_route AS (\
                SELECT route.*, \
                       niu_supplier_model_route_available(route.alias) AS supplier_available, \
                       EXISTS(SELECT 1 FROM provider_offers o \
                              JOIN provider_offer_revisions r ON r.id = o.current_revision \
                              WHERE o.model_alias = route.alias AND r.rate_kind = 'media') AS uses_media_offer, \
                       niu_vendor_cooldown_isolated(route.vendor_id) AS cooling_down \
                FROM ({}) route\
             ) \
             SELECT pr.*, \
                    offer_price.currency AS offer_currency, \
                    offer_price.prompt_rate AS offer_prompt_rate, \
                    offer_price.completion_rate AS offer_completion_rate, \
                    retail_price.currency AS retail_currency, \
                    retail_price.prompt_rate AS retail_prompt_rate, \
                    retail_price.completion_rate AS retail_completion_rate, \
                    cand.id AS cand_id, \
                    cand.name AS cand_name, \
                    cand.adapter AS cand_adapter, \
                    cand.api_base AS cand_api_base, \
                    cand.enabled AS cand_enabled, \
                    cand.revision AS cand_revision, \
                    cand.has_credential AS cand_has_credential, \
                    cand.credential_ciphertext AS cand_credential_ciphertext, \
                    cand.cooling_down AS cand_cooling_down, \
                    cand.cooldown_retry_after AS cand_cooldown_retry_after, \
                    cand.rate_limited AS cand_rate_limited, \
                    cand.unhealthy AS cand_unhealthy, \
                    cand.unhealthy_status AS cand_unhealthy_status, \
                    cand.unhealthy_http_status AS cand_unhealthy_http_status, \
                    cand.unhealthy_until AS cand_unhealthy_until, \
                    cand.unhealthy_cooling_down AS cand_unhealthy_cooling_down, \
                    cand.unhealthy_retry_after AS cand_unhealthy_retry_after, \
                    cand.unhealthy_retry_after_until AS cand_unhealthy_retry_after_until, \
                    cand.unhealthy_retry_after_remaining AS cand_unhealthy_retry_after_remaining, \
                    cand.unhealthy_auto_state AS cand_unhealthy_auto_state, \
                    cand.unhealthy_auto_reason AS cand_unhealthy_auto_reason \
             FROM primary_route pr \
             LEFT JOIN LATERAL (\
                SELECT r.currency, r.prompt_rate, r.completion_rate \
                FROM provider_offers o \
                JOIN provider_offer_revisions r ON r.id = o.current_revision \
                WHERE pr.pricing IS NULL \
                  AND pr.personal_organization_id IS NULL \
                  AND pr.supplier_available \
                  AND o.model_alias = pr.alias \
                  AND r.rate_kind = 'text' \
                  AND o.active \
                  AND (\
                    NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                    OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency)\
                  ) \
                ORDER BY o.id \
                LIMIT 1\
             ) offer_price ON true \
             LEFT JOIN LATERAL (\
                SELECT h.currency, \
                       (r.schedule->>'prompt_rate')::bigint AS prompt_rate, \
                       (r.schedule->>'completion_rate')::bigint AS completion_rate \
                FROM platform_retail_price_heads h \
                JOIN platform_retail_standard_revisions r ON r.id = h.current_revision \
                WHERE pr.pricing IS NULL \
                  AND pr.personal_organization_id IS NULL \
                  AND offer_price.currency IS NULL \
                  AND h.model_alias = pr.alias \
                  AND h.rate_kind = 'text' \
                  AND (\
                    NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                    OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = h.currency)\
                  ) \
                ORDER BY h.id \
                LIMIT 1\
             ) retail_price ON true \
             LEFT JOIN LATERAL (\
                SELECT v.id, v.name, v.adapter, v.api_base, v.enabled, v.revision, \
                       (octet_length(v.credential_ciphertext) > 0) AS has_credential, \
                       v.credential_ciphertext, \
                       niu_vendor_cooldown_isolated(v.id) AS cooling_down, \
                       (SELECT CASE WHEN c.cooldown_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (c.cooldown_until - statement_timestamp())))::int) END FROM vendor_cooldowns c WHERE c.vendor_id = v.id) AS cooldown_retry_after, \
                       EXISTS(SELECT 1 FROM vendor_request_rate_limits rl \
                              WHERE rl.vendor_id = v.id AND rl.requests_per_minute IS NOT NULL \
                                AND (SELECT count(*) FROM vendor_request_rate_admissions ra \
                                     WHERE ra.vendor_id = v.id \
                                       AND ra.admitted_at > statement_timestamp() - INTERVAL '60 seconds') \
                                    >= rl.requests_per_minute) AS rate_limited, \
                       {unhealthy_select} \
                FROM vendors v \
                LEFT JOIN personal_vendor_ownership po_v ON po_v.vendor_id = v.id \
                LEFT JOIN vendor_credential_metadata meta_v ON meta_v.vendor_id = v.id \
                {unhealthy_join} \
                WHERE v.enabled \
                  AND octet_length(v.credential_ciphertext) > 0 \
                  AND meta_v.paused_at IS NULL \
                  AND meta_v.retired_at IS NULL \
                  AND (\
                      v.id = pr.vendor_id \
                      OR (\
                          pr.provider_id IS NOT NULL \
                          AND niu_vendor_serves_model(v.id, pr.alias) \
                          AND v.adapter = pr.adapter \
                          AND rtrim(v.api_base, '/') = rtrim(pr.api_base, '/') \
                          AND EXISTS (\
                              SELECT 1 FROM vendor_supplier_ownership own \
                              WHERE own.vendor_id = v.id AND own.provider_id = pr.provider_id\
                          ) \
                          AND po_v.organization_id IS NOT DISTINCT FROM pr.personal_organization_id \
                          AND po_v.access_scope IS NOT DISTINCT FROM \
                              CASE WHEN pr.personal_organization_id IS NULL THEN NULL \
                                   ELSE COALESCE(pr.access_scope, 'personal') END\
                      )\
                  ) \
                ORDER BY v.id\
             ) cand ON true",
            route_query("WHERE m.alias=$1")
        );
        let rows = sqlx::query_as::<_, PooledRouteJoinedRow>(&query)
            .bind(alias)
            .fetch_all(executor)
            .await?;
        let mut iter = rows.into_iter();
        let Some(first) = iter.next() else {
            return Ok(None);
        };
        let mut first = first;
        let supplier_available = first.base.supplier_available;
        let uses_media_offer = first.base.uses_media_offer;
        let active_offer_text_pricing = first
            .offer_currency
            .take()
            .zip(first.offer_prompt_rate.take())
            .zip(first.offer_completion_rate.take())
            .map(|((c, p), comp)| (c, p, comp));
        let platform_retail_text_pricing = first
            .retail_currency
            .take()
            .zip(first.retail_prompt_rate.take())
            .zip(first.retail_completion_rate.take())
            .map(|((c, p), comp)| (c, p, comp));

        let mut candidates = Vec::new();
        let mut push_candidate = |row: &mut PooledRouteJoinedRow| {
            if let (
                Some(id),
                Some(name),
                Some(adapter),
                Some(api_base),
                Some(enabled),
                Some(revision),
                Some(has_credential),
                Some(credential_ciphertext),
                Some(cooling_down),
                Some(rate_limited),
                Some(is_unhealthy),
            ) = (
                row.cand_id.take(),
                row.cand_name.take(),
                row.cand_adapter.take(),
                row.cand_api_base.take(),
                row.cand_enabled.take(),
                row.cand_revision.take(),
                row.cand_has_credential.take(),
                row.cand_credential_ciphertext.take(),
                row.cand_cooling_down.take(),
                row.cand_rate_limited.take(),
                row.cand_unhealthy.take(),
            ) {
                let unhealthy = if is_unhealthy {
                    let cd = row.cand_unhealthy_cooling_down.take().unwrap_or(false);
                    Some(crate::ModelHealthExclusion {
                        status: row
                            .cand_unhealthy_status
                            .take()
                            .unwrap_or_else(|| "refused".to_owned()),
                        http_status: row.cand_unhealthy_http_status.take(),
                        unhealthy_until: row.cand_unhealthy_until.take(),
                        cooling_down: cd,
                        awaiting_verification: !cd,
                        retry_after_seconds: row.cand_unhealthy_retry_after.take(),
                        retry_after_until: row.cand_unhealthy_retry_after_until.take(),
                        retry_after_remaining_seconds: row
                            .cand_unhealthy_retry_after_remaining
                            .take(),
                        auto_recheck_state: row
                            .cand_unhealthy_auto_state
                            .take()
                            .unwrap_or_else(|| "idle".to_owned()),
                        auto_recheck_blocked_reason: row.cand_unhealthy_auto_reason.take(),
                    })
                } else {
                    None
                };
                candidates.push(PooledCandidateRow {
                    id,
                    name,
                    adapter,
                    api_base,
                    enabled,
                    revision,
                    has_credential,
                    credential_ciphertext,
                    cooling_down,
                    cooldown_retry_after: row.cand_cooldown_retry_after.take(),
                    rate_limited,
                    unhealthy,
                });
            }
        };
        push_candidate(&mut first);
        let mut route = first.base.route.into_route();
        let primary_vendor_id = route.vendor.id;
        let primary_vendor_revision = route.vendor.revision;
        for mut row in iter {
            push_candidate(&mut row);
        }

        let pool_size = candidates.len();
        if candidates.is_empty() {
            return Ok(Some(PooledRouteSelection {
                route,
                primary_vendor_id,
                primary_vendor_revision,
                pool_size: 0,
                supplier_available,
                uses_media_offer,
                all_disabled: true,
                all_excluded: false,
                all_cooling_down: false,
                all_unhealthy: None,
                cooldown_retry_after_seconds: None,
                active_offer_text_pricing,
                platform_retail_text_pricing,
            }));
        }

        let non_excluded: Vec<PooledCandidateRow> = candidates
            .into_iter()
            .filter(|candidate| !excluded_vendors.contains(&candidate.id))
            .collect();
        if non_excluded.is_empty() {
            return Ok(Some(PooledRouteSelection {
                route,
                primary_vendor_id,
                primary_vendor_revision,
                pool_size,
                supplier_available,
                uses_media_offer,
                all_disabled: false,
                all_excluded: true,
                all_cooling_down: false,
                all_unhealthy: None,
                cooldown_retry_after_seconds: None,
                active_offer_text_pricing,
                platform_retail_text_pricing,
            }));
        }

        let min_cooldown_retry_after = non_excluded
            .iter()
            .filter_map(|c| c.cooldown_retry_after)
            .min();
        let non_cooling: Vec<PooledCandidateRow> = non_excluded
            .into_iter()
            .filter(|candidate| !candidate.cooling_down)
            .collect();
        if non_cooling.is_empty() {
            return Ok(Some(PooledRouteSelection {
                route,
                primary_vendor_id,
                primary_vendor_revision,
                pool_size,
                supplier_available,
                uses_media_offer,
                all_disabled: false,
                all_excluded: false,
                all_cooling_down: true,
                all_unhealthy: None,
                cooldown_retry_after_seconds: min_cooldown_retry_after,
                active_offer_text_pricing,
                platform_retail_text_pricing,
            }));
        }

        let first_unhealthy = non_cooling
            .iter()
            .filter_map(|candidate| candidate.unhealthy.as_ref())
            .min_by_key(|excl| {
                let rank = match excl.status.as_str() {
                    "rate_limited" => 1,
                    "region_unavailable" => 2,
                    "refused" => 3,
                    "not_found" => 4,
                    _ => 5,
                };
                let wait = excl
                    .retry_after_remaining_seconds
                    .or(excl.retry_after_seconds)
                    .unwrap_or(i32::MAX);
                (rank, wait)
            })
            .cloned();
        let healthy_non_cooling: Vec<PooledCandidateRow> = non_cooling
            .into_iter()
            .filter(|candidate| candidate.unhealthy.is_none())
            .collect();
        if healthy_non_cooling.is_empty() {
            return Ok(Some(PooledRouteSelection {
                route,
                primary_vendor_id,
                primary_vendor_revision,
                pool_size,
                supplier_available,
                uses_media_offer,
                all_disabled: false,
                all_excluded: false,
                all_cooling_down: false,
                all_unhealthy: first_unhealthy,
                cooldown_retry_after_seconds: None,
                active_offer_text_pricing,
                platform_retail_text_pricing,
            }));
        }

        let has_unthrottled = healthy_non_cooling
            .iter()
            .any(|candidate| !candidate.rate_limited);
        let mut choices: Vec<PooledCandidateRow> = if has_unthrottled {
            healthy_non_cooling
                .into_iter()
                .filter(|candidate| !candidate.rate_limited)
                .collect()
        } else {
            healthy_non_cooling
        };
        let index =
            POOL_ROUND_ROBIN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % choices.len();
        let chosen = choices.swap_remove(index);
        route.vendor = VendorView {
            id: chosen.id,
            name: chosen.name,
            adapter: chosen.adapter,
            api_base: chosen.api_base,
            enabled: chosen.enabled,
            revision: chosen.revision,
            has_credential: chosen.has_credential,
        };
        route.credential_ciphertext = chosen.credential_ciphertext;

        Ok(Some(PooledRouteSelection {
            route,
            primary_vendor_id,
            primary_vendor_revision,
            pool_size,
            supplier_available,
            uses_media_offer,
            all_disabled: false,
            all_excluded: false,
            all_cooling_down: false,
            all_unhealthy: None,
            cooldown_retry_after_seconds: None,
            active_offer_text_pricing,
            platform_retail_text_pricing,
        }))
    }

    pub(crate) async fn has_pooled_sibling_vendor_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        model_alias: &str,
        vendor_id: Uuid,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS ( \
                 SELECT 1 FROM vendors v \
                 WHERE v.id <> $2 \
                   AND v.enabled \
                   AND octet_length(v.credential_ciphertext) > 0 \
                   AND niu_vendor_serves_model(v.id, $1) \
             )",
        )
        .bind(model_alias)
        .bind(vendor_id)
        .fetch_one(&mut **tx)
        .await?)
    }

    /// List ALL enabled commercial model aliases matching one canonical public model ID
    /// (or exact alias) across all Providers and credentials, ranked by:
    ///   1. Active qualified commercial offer readiness
    ///   2. Lowest effective agreement-adjusted cost score (`prompt + completion` after active
    ///      `procurement_agreements` rational multiplier)
    ///   3. Exact alias match tie-breaker
    ///   4. Deterministic alias order
    ///
    /// Used by runtime multi-source routing so pausing, cooling down, or failing source #1
    /// seamlessly routes the EXACT same calling model name to source #2 without 404.
    pub async fn list_canonical_commercial_aliases(
        &self,
        canonical_or_alias: &str,
    ) -> Result<Vec<String>, StoreError> {
        let rows: Vec<String> = sqlx::query_scalar(
            "WITH matched AS (
                SELECT m.alias,
                       m.vendor_id,
                       v.revision AS vendor_revision,
                       meta.account_scope_key,
                       o.provider_id,
                       COALESCE(
                           o.active
                           AND niu_offer_qualification_current(o.provider_id, o.id, o.current_revision),
                           FALSE
                       ) AS offer_ready,
                       r.currency,
                       r.prompt_rate,
                       r.completion_rate
                FROM vendor_models m
                JOIN vendors v ON v.id = m.vendor_id
                LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = m.vendor_id
                LEFT JOIN provider_offers o ON o.model_alias = m.alias AND o.vendor_id = m.vendor_id
                LEFT JOIN provider_offer_revisions r ON r.id = o.current_revision AND r.rate_kind = 'text'
                WHERE m.enabled
                  AND NOT EXISTS (
                      SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = m.vendor_id
                  )
                  AND NOT (m.capabilities ? 'video_schema')
                  AND (
                      m.alias = $1
                      OR niu_public_model_id(v.api_base, m.upstream_model) = $1
                      OR EXISTS (
                          SELECT 1
                          FROM model_route_pools p
                          WHERE p.alias = $1
                            AND p.organization_id IS NULL
                            AND p.provider_managed
                            AND p.enabled
                            AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias, 'enabled', true))
                      )
                  )
            ), scored AS (
                SELECT mt.alias,
                       mt.offer_ready,
                       CASE
                           WHEN mt.prompt_rate IS NULL OR mt.completion_rate IS NULL THEN NULL
                           ELSE (
                               (mt.prompt_rate::numeric + mt.completion_rate::numeric)
                               * COALESCE((
                                   SELECT (
                                       SELECT COALESCE(
                                           (elem->>'multiplier_num')::numeric / NULLIF((elem->>'multiplier_den')::numeric, 0),
                                           1
                                       )
                                       FROM jsonb_array_elements(a.terms_json) elem
                                       WHERE elem->>'term_kind' IN ('multiplier', 'free_allowance', 'tiered_cap')
                                         AND elem->>'applies_to_dimension' IS NULL
                                       LIMIT 1
                                   )
                                   FROM procurement_agreements a
                                   WHERE a.provider_id = mt.provider_id
                                     AND a.status IN ('active', 'scheduled')
                                     AND a.parse_status = 'deterministic'
                                     AND a.currency = mt.currency
                                     AND a.effective_from <= clock_timestamp()
                                     AND (a.effective_until IS NULL OR a.effective_until > clock_timestamp())
                                     AND (cardinality(a.model_aliases) = 0 OR mt.alias = ANY(a.model_aliases))
                                     AND (
                                         (a.scope_kind = 'credential' AND a.vendor_id = mt.vendor_id
                                             AND (a.vendor_revision IS NULL OR a.vendor_revision = mt.vendor_revision))
                                         OR (a.scope_kind = 'account' AND mt.account_scope_key IS NOT NULL
                                             AND a.account_scope_key IS NOT NULL
                                             AND a.account_scope_key = mt.account_scope_key)
                                         OR (a.scope_kind = 'model' AND mt.alias = ANY(a.model_aliases)
                                             AND (a.vendor_id IS NULL OR a.vendor_id = mt.vendor_id)
                                             AND (a.vendor_revision IS NULL OR a.vendor_revision = mt.vendor_revision)
                                             AND (a.account_scope_key IS NULL OR (mt.account_scope_key IS NOT NULL AND a.account_scope_key = mt.account_scope_key)))
                                     )
                                   ORDER BY CASE
                                       WHEN a.scope_kind = 'credential' AND a.vendor_revision IS NOT NULL THEN 1
                                       WHEN a.scope_kind = 'credential' THEN 2
                                       WHEN a.scope_kind = 'account' THEN 3
                                       ELSE 4
                                   END ASC,
                                   a.effective_from DESC,
                                   a.revision DESC
                                   LIMIT 1
                               ), 1)
                           )
                       END AS effective_cost_score
                FROM matched mt
            )
            SELECT alias
            FROM scored
            ORDER BY offer_ready DESC,
                     effective_cost_score ASC NULLS LAST,
                     (alias = $1) DESC,
                     alias ASC
            LIMIT 32",
        )
        .bind(canonical_or_alias)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Read the bounded pool's eligible mappings in one database statement.
    /// This is resolution evidence, not a replacement for dispatch-time locks.
    pub async fn eligible_pool_routes(
        &self,
        pool: &crate::ModelRoutePool,
    ) -> Result<Vec<VendorRoute>, StoreError> {
        self.eligible_pool_routes_excluding(pool, false, &[]).await
    }

    /// Internal scope is honored only when the caller's operating mode permits
    /// it. Resale mode preserves the personal organization-bound behavior.
    pub async fn eligible_pool_routes_for(
        &self,
        pool: &crate::ModelRoutePool,
        allow_internal_scope: bool,
    ) -> Result<Vec<VendorRoute>, StoreError> {
        self.eligible_pool_routes_excluding(pool, allow_internal_scope, &[])
            .await
    }

    pub async fn eligible_pool_routes_excluding(
        &self,
        pool: &crate::ModelRoutePool,
        allow_internal_scope: bool,
        excluded_vendors: &[Uuid],
    ) -> Result<Vec<VendorRoute>, StoreError> {
        if pool.candidates.len() > 64 {
            return Err(StoreError::InvalidVendor);
        }
        let mut enabled_rule_aliases = std::collections::BTreeSet::new();
        for rule in &pool.rules {
            if rule.enabled {
                for candidate in &rule.candidates {
                    if candidate.enabled {
                        enabled_rule_aliases.insert(candidate.alias.as_str());
                    }
                }
            }
        }
        let aliases: Vec<&str> = pool
            .candidates
            .iter()
            .filter(|candidate| {
                candidate.enabled || enabled_rule_aliases.contains(candidate.alias.as_str())
            })
            .map(|candidate| candidate.alias.as_str())
            .collect();
        if aliases.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let candidate_aliases: Vec<String> = sqlx::query_scalar(
            "SELECT m.alias FROM vendor_models m JOIN vendors v ON v.id=m.vendor_id \
             WHERE m.alias=ANY($1) AND m.enabled AND niu_model_has_enabled_vendor(m.alias) \
             AND NOT (m.capabilities ? 'video_schema') \
             AND (($2::uuid IS NOT NULL AND EXISTS ( \
                 SELECT 1 FROM personal_vendor_ownership o WHERE o.vendor_id=v.id \
                     AND (o.organization_id=$2 OR ($3::boolean AND o.access_scope='internal')))) \
                 OR ($2::uuid IS NULL \
                     AND (m.pricing IS NOT NULL \
                         OR EXISTS ( \
                             SELECT 1 FROM provider_offers po \
                             JOIN provider_offer_revisions por ON por.id = po.current_revision \
                             WHERE po.model_alias = m.alias \
                               AND po.vendor_id = m.vendor_id \
                               AND por.rate_kind = 'text' \
                               AND po.active \
                         )) \
                     AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership o WHERE o.vendor_id=v.id) \
                     AND niu_supplier_model_route_available(m.alias))) \
             ORDER BY m.alias",
        )
        .bind(aliases)
        .bind(pool.organization_id)
        .bind(allow_internal_scope)
        .fetch_all(&mut *tx)
        .await?;

        let has_model_health = self.has_vendor_model_health_table().await?;
        let mut routes = Vec::with_capacity(candidate_aliases.len());
        for candidate_alias in candidate_aliases {
            if let Some(selection) = Self::resolve_pooled_vendor_route_with_executor(
                &mut *tx,
                has_model_health,
                &candidate_alias,
                excluded_vendors,
            )
            .await?
                && !selection.all_disabled
                && !selection.all_excluded
                && !selection.all_cooling_down
                && selection.all_unhealthy.is_none()
            {
                routes.push(selection.route);
            }
        }
        crate::commit_tx(tx).await?;
        Ok(routes)
    }

    /// Read an enabled personal route only for its immutable owning account.
    /// Ownership and both enabled flags are checked in the same database query;
    /// callers must still pin these revisions at admission before dispatch.
    pub async fn personal_vendor_route(
        &self,
        organization_id: Uuid,
        alias: &str,
    ) -> Result<Option<VendorRoute>, StoreError> {
        self.accessible_vendor_route(organization_id, alias, false)
            .await
    }

    /// Read an enabled owner-funded route visible to this organization. Internal
    /// scope is included only when the deployment operating mode permits shared
    /// internal credentials. Ownership and both enabled flags share one query.
    pub async fn accessible_vendor_route(
        &self,
        organization_id: Uuid,
        alias: &str,
        allow_internal_scope: bool,
    ) -> Result<Option<VendorRoute>, StoreError> {
        let query = route_query(
            "WHERE m.alias=$1 AND m.enabled AND v.enabled AND EXISTS \
             (SELECT 1 FROM personal_vendor_ownership o \
              WHERE o.vendor_id=v.id AND (o.organization_id=$2 \
                OR ($3::boolean AND o.access_scope='internal')))",
        );
        Ok(sqlx::query_as::<_, VendorRouteRow>(&query)
            .bind(alias)
            .bind(organization_id)
            .bind(allow_internal_scope)
            .fetch_optional(&self.pool)
            .await?
            .map(VendorRouteRow::into_route))
    }

    pub async fn personal_vendor_routes(
        &self,
        organization_id: Uuid,
    ) -> Result<Vec<VendorRoute>, StoreError> {
        self.accessible_vendor_routes(organization_id, false).await
    }

    pub async fn accessible_vendor_routes(
        &self,
        organization_id: Uuid,
        allow_internal_scope: bool,
    ) -> Result<Vec<VendorRoute>, StoreError> {
        let query = route_query(
            "WHERE m.enabled AND v.enabled AND EXISTS \
             (SELECT 1 FROM personal_vendor_ownership o \
              WHERE o.vendor_id=v.id AND (o.organization_id=$1 \
                OR ($2::boolean AND o.access_scope='internal')))",
        );
        Ok(sqlx::query_as::<_, VendorRouteRow>(&query)
            .bind(organization_id)
            .bind(allow_internal_scope)
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(VendorRouteRow::into_route)
            .collect())
    }

    /// Pin personal credential and model revisions on an undispatched attempt.
    /// This records ownership evidence; it does not itself authorize dispatch.
    pub async fn bind_personal_attempt_route(
        &self,
        scope: crate::TenantScope,
        attempt_id: Uuid,
        route: &VendorRoute,
    ) -> Result<(), StoreError> {
        Self::bind_personal_attempt_route_with(&self.pool, scope, attempt_id, route).await
    }

    pub(crate) async fn bind_personal_attempt_route_with<'e>(
        executor: impl sqlx::Executor<'e, Database = sqlx::Postgres>,
        scope: crate::TenantScope,
        attempt_id: Uuid,
        route: &VendorRoute,
    ) -> Result<(), StoreError> {
        let changed = sqlx::query(
            "INSERT INTO personal_attempt_routes \
             (attempt_id,vendor_id,vendor_revision,model_revision) \
             SELECT id,$4,$5,$6 FROM attempts \
             WHERE id=$1 AND organization_id=$2 AND project_id=$3",
        )
        .bind(attempt_id)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(route.vendor.id)
        .bind(route.vendor.revision)
        .bind(route.model.revision)
        .execute(executor)
        .await
        .map_err(map_vendor_write_error)?
        .rows_affected();
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        Ok(())
    }

    /// Return disabled routes too so the caller can shadow same-named static
    /// entries and make disabled database configuration fail closed.
    pub async fn all_vendor_routes(&self) -> Result<Vec<VendorRoute>, StoreError> {
        let query = route_query("");
        Ok(sqlx::query_as::<_, VendorRouteRow>(&query)
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(VendorRouteRow::into_route)
            .collect())
    }

    /// Read the shared catalog inputs from one MVCC snapshot. Disabled rows
    /// remain present to shadow static aliases. The transaction ends before
    /// compilation or network work; dispatch still checks live eligibility.
    ///
    /// Includes personal ownership, pool definitions and cooldown eligibility.
    /// This is a per-read snapshot, not a published registry generation.
    pub async fn vendor_catalog_inputs(&self) -> Result<VendorCatalogInputs, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let RouteRegistryInputs {
            routes,
            pools,
            offers,
            pooled_vendors,
        } = Self::routing_registry_inputs_in_tx(&mut tx).await?;
        let text_offer_aliases = offers
            .into_iter()
            .filter(|offer| offer.active && offer.rate_kind.as_deref() != Some("media"))
            .map(|offer| offer.model_alias)
            .collect();
        let unavailable: Vec<String> = sqlx::query_scalar(
            "SELECT model_alias FROM provider_offers WHERE NOT niu_supplier_model_route_available(model_alias)",
        )
        .fetch_all(&mut *tx)
        .await?;
        let cooling_down: Vec<Uuid> = sqlx::query_scalar(
            "SELECT v.id FROM vendors v WHERE niu_vendor_cooldown_isolated(v.id)",
        )
        .fetch_all(&mut *tx)
        .await?;
        let has_model_health: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('vendor_model_health')::text")
                .fetch_one(&mut *tx)
                .await?;
        let mut unhealthy_models = std::collections::BTreeMap::new();
        if has_model_health.is_some() {
            type HealthRow = (
                Uuid,
                String,
                String,
                Option<i32>,
                Option<String>,
                bool,
                bool,
                Option<i32>,
                Option<String>,
                Option<i32>,
                String,
                Option<String>,
            );
            let health_rows: Vec<HealthRow> = sqlx::query_as(
                "SELECT mh.vendor_id,
                        mh.model_alias,
                        mh.status,
                        mh.http_status,
                        CASE WHEN mh.unhealthy_until IS NOT NULL THEN to_char(mh.unhealthy_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                        COALESCE(mh.unhealthy_until > transaction_timestamp(), FALSE),
                        NOT COALESCE(mh.unhealthy_until > transaction_timestamp(), FALSE),
                        CASE WHEN mh.unhealthy_until > transaction_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh.unhealthy_until - transaction_timestamp())))::int) ELSE NULL END,
                        CASE WHEN mh.retry_after_until IS NOT NULL THEN to_char(mh.retry_after_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                        CASE WHEN mh.retry_after_until > transaction_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh.retry_after_until - transaction_timestamp())))::int) ELSE NULL END,
                        mh.auto_recheck_state,
                        mh.auto_recheck_blocked_reason
                 FROM vendor_model_health mh
                 WHERE niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias)",
            )
            .fetch_all(&mut *tx)
            .await?;
            for (
                vendor_id,
                model_alias,
                status,
                http_status,
                unhealthy_until,
                cooling_down,
                awaiting_verification,
                retry_after_seconds,
                retry_after_until,
                retry_after_remaining_seconds,
                auto_recheck_state,
                auto_recheck_blocked_reason,
            ) in health_rows
            {
                unhealthy_models.insert(
                    (vendor_id, model_alias),
                    crate::ModelHealthExclusion {
                        status,
                        http_status,
                        unhealthy_until,
                        cooling_down,
                        awaiting_verification,
                        retry_after_seconds,
                        retry_after_until,
                        retry_after_remaining_seconds,
                        auto_recheck_state,
                        auto_recheck_blocked_reason,
                    },
                );
            }
        }
        crate::commit_tx(tx).await?;
        Ok(VendorCatalogInputs {
            routes,
            unavailable: unavailable.into_iter().collect(),
            pools,
            cooling_down: cooling_down.into_iter().collect(),
            unhealthy_models,
            text_offer_aliases,
            pooled_vendors,
        })
    }

    /// Reuse an existing transaction: no nested transaction, pool acquisition,
    /// credential loading or live eligibility classification occurs here.
    pub(crate) async fn routing_registry_inputs_in_tx(
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<RouteRegistryInputs, StoreError> {
        let routes = sqlx::query_as::<_, VendorCatalogRow>(&catalog_query("", false))
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(VendorCatalogRow::into_catalog)
            .collect();
        let pool_rows: Vec<Value> =
            sqlx::query_scalar("SELECT to_jsonb(p) FROM model_route_pools p ORDER BY alias")
                .fetch_all(&mut **tx)
                .await?;
        let mut pools = Vec::with_capacity(pool_rows.len());
        for value in pool_rows {
            let pool: crate::ModelRoutePool =
                serde_json::from_value(value).map_err(|_| StoreError::Conflict)?;
            pools.push(pool);
        }
        let offers = sqlx::query_as::<_, RouteRegistryOffer>(
            "SELECT o.model_alias,o.vendor_id,o.provider_id,o.id AS offer_id,o.active,o.current_revision,o.current_qualification_review AS offer_review,p.current_qualification_review AS supplier_review,o.current_authorization AS offer_authorization,r.rate_kind FROM provider_offers o JOIN provider_businesses p ON p.id=o.provider_id LEFT JOIN provider_offer_revisions r ON r.id=o.current_revision ORDER BY o.model_alias"
        ).fetch_all(&mut **tx).await?;
        let pooled_vendors = sqlx::query_as::<_, VendorPoolMemberRow>(
            "SELECT v.id, own.provider_id, v.adapter, v.api_base, v.enabled, v.revision, \
                    (octet_length(v.credential_ciphertext) > 0) AS has_credential, \
                    personal_owner.organization_id AS personal_organization_id, \
                    personal_owner.access_scope AS access_scope \
             FROM vendors v \
             JOIN vendor_supplier_ownership own ON own.vendor_id = v.id \
             LEFT JOIN personal_vendor_ownership personal_owner ON personal_owner.vendor_id = v.id \
             ORDER BY own.provider_id, v.id",
        )
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .map(VendorPoolMemberRow::into_member)
        .collect();
        Ok(RouteRegistryInputs {
            routes,
            pools,
            offers,
            pooled_vendors,
        })
    }

    /// Import the initial shared vendor once. Its immutable bootstrap name
    /// survives administrative renames, so restarts never recreate or reset
    /// administrator-owned records or refill missing model aliases.
    pub async fn seed_vendor(
        &self,
        input: VendorInput,
        models: Vec<VendorModelInput>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_route_write().await?;
        Self::seed_vendor_in_tx(&mut tx, input, models).await?;
        self.commit_route_write(tx).await
    }

    pub(crate) async fn seed_vendor_in_tx(
        transaction: &mut Transaction<'_, Postgres>,
        input: VendorInput,
        models: Vec<VendorModelInput>,
    ) -> Result<bool, StoreError> {
        validate_vendor(&input)?;
        for model in &models {
            validate_model(model)?;
            if model.expected_revision.is_some() {
                return Err(StoreError::InvalidVendor);
            }
        }

        let query = format!(
            "INSERT INTO vendors(id,name,bootstrap_name,adapter,api_base,enabled,credential_ciphertext) \
             VALUES($1,$2,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING \
             RETURNING {VENDOR_COLUMNS}"
        );
        let vendor = sqlx::query_as::<_, VendorView>(&query)
            .bind(input.id)
            .bind(&input.name)
            .bind(&input.adapter)
            .bind(&input.api_base)
            .bind(input.enabled)
            .bind(&input.credential_ciphertext)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(map_vendor_write_error)?;

        let Some(vendor) = vendor else {
            let already_seeded: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM vendors WHERE name=$1 OR bootstrap_name=$1)",
            )
            .bind(&input.name)
            .fetch_one(&mut **transaction)
            .await?;
            if !already_seeded {
                return Err(StoreError::Conflict);
            }
            return Ok(false);
        };
        insert_audit(
            transaction,
            vendor.id,
            None,
            "vendor_seeded",
            vendor.revision,
        )
        .await?;

        Self::ensure_key_identity(transaction, vendor.id, None)
            .await?
            .ok_or(StoreError::Conflict)?;
        let insert_model = format!(
            "INSERT INTO vendor_models(alias,vendor_id,upstream_model,public_catalog,enabled,capabilities,pricing) \
             VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING {MODEL_COLUMNS}"
        );
        for input in models {
            let model = sqlx::query_as::<_, VendorModelView>(&insert_model)
                .bind(&input.alias)
                .bind(vendor.id)
                .bind(&input.upstream_model)
                .bind(input.public_catalog)
                .bind(input.enabled)
                .bind(&input.capabilities)
                .bind(&input.pricing)
                .fetch_one(&mut **transaction)
                .await
                .map_err(map_vendor_write_error)?;
            insert_audit(
                transaction,
                vendor.id,
                Some(&model.alias),
                "vendor_model_seeded",
                model.revision,
            )
            .await?;
        }

        Ok(true)
    }
}

async fn insert_audit(
    transaction: &mut Transaction<'_, Postgres>,
    vendor_id: Uuid,
    alias: Option<&str>,
    action: &str,
    revision: i64,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO vendor_audit_events(vendor_id,model_alias,action,revision,actor_kind,vendor_name) \
         VALUES($1,$2,$3,$4,'installation',(SELECT name FROM vendors WHERE id=$1))",
    )
    .bind(vendor_id)
    .bind(alias)
    .bind(action)
    .bind(revision)
    .execute(&mut **transaction)
    .await
    .map_err(map_vendor_write_error)?;
    Ok(())
}

fn route_query(filter: &str) -> String {
    catalog_query(filter, true)
}

fn catalog_query(filter: &str, include_credential: bool) -> String {
    let credential = if include_credential {
        "v.credential_ciphertext,"
    } else {
        ""
    };
    format!(
        "SELECT m.alias,m.vendor_id AS model_vendor_id,m.upstream_model, \
         m.public_catalog,m.enabled AS model_enabled,m.capabilities,m.pricing, \
         m.revision AS model_revision,v.id AS vendor_id,v.name AS vendor_name, \
         v.adapter,v.api_base,v.enabled AS vendor_enabled,v.revision AS vendor_revision, \
         (octet_length(v.credential_ciphertext) > 0) AS has_credential,{credential} \
         supplier_own.provider_id AS provider_id, \
         personal_owner.organization_id AS personal_organization_id, \
         personal_owner.access_scope AS access_scope \
         FROM vendor_models m JOIN vendors v ON v.id=m.vendor_id \
         LEFT JOIN vendor_supplier_ownership supplier_own ON supplier_own.vendor_id=v.id \
         LEFT JOIN personal_vendor_ownership personal_owner ON personal_owner.vendor_id=v.id \
         {filter} ORDER BY m.alias"
    )
}

fn validate_vendor(input: &VendorInput) -> Result<(), StoreError> {
    validate_vendor_fields(&input.name, &input.adapter, &input.api_base)?;
    if !(30..=16_384).contains(&input.credential_ciphertext.len()) {
        return Err(StoreError::InvalidVendor);
    }
    Ok(())
}

fn validate_vendor_update(update: &VendorUpdate) -> Result<(), StoreError> {
    validate_text(&update.name, 100)?;
    validate_api_base(&update.api_base)?;
    if update.expected_revision < 1
        || update
            .credential_ciphertext
            .as_ref()
            .is_some_and(|value| !(30..=16_384).contains(&value.len()))
    {
        return Err(StoreError::InvalidVendor);
    }
    Ok(())
}

fn validate_vendor_fields(name: &str, adapter: &str, api_base: &str) -> Result<(), StoreError> {
    validate_text(name, 100)?;
    if !matches!(
        adapter,
        "openrouter" | "openai" | "anthropic" | "gemini" | "ark"
    ) {
        return Err(StoreError::InvalidVendor);
    }
    validate_api_base(api_base)
}

fn validate_api_base(value: &str) -> Result<(), StoreError> {
    validate_text(value, 2048)?;
    let Ok(url) = Url::parse(value) else {
        return Err(StoreError::InvalidVendor);
    };
    let host = url.host_str().unwrap_or_default();
    let local_http = url.scheme() == "http" && is_loopback_host(host);
    if (url.scheme() != "https" && !local_http)
        || host.is_empty()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(StoreError::InvalidVendor);
    }
    Ok(())
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

// An explicit rename belongs to this mapping and upstream. Clearing the name
// releases it to catalog sync. All other catalog fields continue to refresh.
fn apply_catalog_name(
    previous: &VendorModelView,
    input: &mut VendorModelInput,
) -> Result<bool, StoreError> {
    if previous.upstream_model != input.upstream_model {
        return Ok(false);
    }
    let old = &previous.capabilities;
    let changed = old["catalog"]["name"] != input.capabilities["catalog"]["name"];
    if (changed || old["catalog"]["name_pinned"] == true)
        && let Some(name) = input.capabilities["catalog"]["name"].as_str()
        && !name.is_empty()
    {
        input.capabilities["catalog"]["name_pinned"] = Value::Bool(true);
        validate_model(input)?;
    }
    if !changed
        || previous.enabled != input.enabled
        || previous.public_catalog != input.public_catalog
        || previous.pricing != input.pricing
    {
        return Ok(false);
    }
    fn without_name(mut caps: Value) -> Value {
        if let Some(fields) = caps.as_object_mut()
            && let Some(catalog) = fields.get_mut("catalog").and_then(Value::as_object_mut)
        {
            catalog.remove("name");
            catalog.remove("name_pinned");
            if catalog.is_empty() {
                fields.remove("catalog");
            }
        }
        caps
    }
    Ok(without_name(old.clone()) == without_name(input.capabilities.clone()))
}

async fn occupied_import_aliases(
    tx: &mut Transaction<'_, Postgres>,
    candidates: &[String],
) -> Result<HashSet<String>, StoreError> {
    let aliases: Vec<String> = sqlx::query_scalar(
        "SELECT alias FROM vendor_models WHERE alias = ANY($1)
        UNION ALL SELECT alias FROM model_route_pools WHERE alias = ANY($1)",
    )
    .bind(candidates)
    .fetch_all(&mut **tx)
    .await?;
    Ok(aliases.into_iter().collect())
}

fn short_import_alias_hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn imported_alias_with_suffix(base: &str, suffix: usize, upstream: &str) -> String {
    let numeric = format!("-{suffix}");
    if base.len() + numeric.len() <= MAX_MODEL_ALIAS_CHARS
        && base.chars().count() + numeric.len() <= MAX_MODEL_ALIAS_CHARS
    {
        return format!("{base}{numeric}");
    }
    let tail = format!("{numeric}-{}", short_import_alias_hash(upstream));
    let max_head_chars = MAX_MODEL_ALIAS_CHARS.saturating_sub(tail.len());
    let mut head = String::new();
    for ch in base.chars() {
        if head.chars().count() + 1 > max_head_chars || head.len() + ch.len_utf8() > max_head_chars
        {
            break;
        }
        head.push(ch);
    }
    while head.ends_with(['-', '.', '_']) {
        head.pop();
    }
    if head.is_empty() {
        head.push_str("model");
    }
    format!("{head}{tail}")
}

fn resolve_available_import_alias(
    preferred: &str,
    upstream: &str,
    taken: &HashSet<String>,
) -> String {
    if !taken.contains(preferred) {
        return preferred.to_owned();
    }
    for suffix in 2usize.. {
        let candidate = imported_alias_with_suffix(preferred, suffix, upstream);
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!("unbounded suffix range always finds a free alias")
}

fn validate_model(input: &VendorModelInput) -> Result<(), StoreError> {
    validate_text(&input.alias, 200)?;
    validate_text(&input.upstream_model, 200)?;
    if !input.capabilities.is_object()
        || json_size(&input.capabilities) > MAX_JSON_BYTES
        || input
            .pricing
            .as_ref()
            .is_some_and(|value| !value.is_object() || json_size(value) > MAX_JSON_BYTES)
        || input.expected_revision.is_some_and(|revision| revision < 1)
    {
        return Err(StoreError::InvalidVendor);
    }
    if let Some(value) = input.capabilities.get("video_schema") {
        let schema: niu_media::VideoSchema =
            serde_json::from_value(value.clone()).map_err(|_| StoreError::InvalidVendor)?;
        schema.validate().map_err(|_| StoreError::InvalidVendor)?;
        if schema.model_alias != input.alias || schema.upstream_model != input.upstream_model {
            return Err(StoreError::InvalidVendor);
        }
    }
    Ok(())
}

const NATIVE_TEXT_PROTOCOL_CAPABILITY_KEYS: &[&str] = &[
    "supports_responses",
    "supports_messages",
    "supports_messages_streaming",
    "supports_messages_tools",
    "supports_messages_streaming_tools",
];

fn only_gemini_output_flags_changed(old: &Value, new: &Value) -> bool {
    if old["supports_generate_content"] != true || old == new {
        return false;
    }
    let strip = |caps: &Value| {
        let mut fields = caps.as_object()?.clone();
        for key in [
            "supports_tool_calls",
            "supports_streaming_tool_calls",
            "supports_structured_output",
        ] {
            if fields.remove(key).is_some_and(|v| !v.is_boolean()) {
                return None;
            }
        }
        Some(fields)
    };
    matches!((strip(old), strip(new)), (Some(a),Some(b)) if a==b)
}

fn only_native_text_protocol_capabilities_changed(old: &Value, new: &Value) -> bool {
    let (Some(old_obj), Some(new_obj)) = (old.as_object(), new.as_object()) else {
        return false;
    };
    let strip = |obj: &serde_json::Map<String, Value>| {
        obj.iter()
            .filter(|(key, _)| !NATIVE_TEXT_PROTOCOL_CAPABILITY_KEYS.contains(&key.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<serde_json::Map<String, Value>>()
    };
    strip(old_obj) == strip(new_obj)
}

fn validate_text(value: &str, max_chars: usize) -> Result<(), StoreError> {
    if value.trim().is_empty()
        || value.trim() != value
        || value.chars().count() > max_chars
        || value.chars().any(char::is_control)
    {
        return Err(StoreError::InvalidVendor);
    }
    Ok(())
}

fn json_size(value: &Value) -> usize {
    value.to_string().len()
}

fn map_vendor_write_error(error: sqlx::Error) -> StoreError {
    // Catalog writes translate a missing budget (P0008) into a generic conflict;
    // every other trigger code keeps its table-driven meaning.
    let conflict = error.as_database_error().is_some_and(|database_error| {
        database_error
            .code()
            .is_some_and(|code| matches!(code.as_ref(), "23503" | "23505" | "P0008"))
    });
    if conflict {
        StoreError::Conflict
    } else {
        crate::trigger_error::map(error)
    }
}

fn plain_text_identifier(id: &str) -> bool {
    !niu_media::has_non_chat_modality_token(id)
        && !niu_media::has_image_generation_modality_token(id)
}

impl Store {
    /// Return enabled, non-retired vendors with stored credentials eligible for
    /// descriptive catalog metadata refresh. When `missing_supported_parameters_only`
    /// is true, returns only vendors with at least one enabled text/chat model
    /// whose stored `capabilities->'catalog'->'supported_parameters'` is absent or empty.
    pub async fn vendors_for_catalog_sync(
        &self,
        missing_supported_parameters_only: bool,
    ) -> Result<Vec<Uuid>, StoreError> {
        let rows: Vec<Uuid> = if missing_supported_parameters_only {
            sqlx::query_scalar(
                "SELECT v.id \
                 FROM vendors v \
                 WHERE v.enabled = TRUE \
                   AND octet_length(v.credential_ciphertext) >= 30 \
                   AND v.adapter IN ('openrouter', 'qiniu', 'openai', 'deepseek') \
                   AND EXISTS ( \
                       SELECT 1 FROM vendor_models m \
                       WHERE m.vendor_id = v.id \
                         AND m.enabled = TRUE \
                         AND (m.capabilities->'video_schema') IS NULL \
                         AND ( \
                             m.capabilities->'catalog'->'supported_parameters' IS NULL \
                             OR jsonb_typeof(m.capabilities->'catalog'->'supported_parameters') <> 'array' \
                             OR jsonb_array_length(m.capabilities->'catalog'->'supported_parameters') = 0 \
                         ) \
                   ) \
                 ORDER BY v.id \
                 LIMIT 64",
            )
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query_scalar(
                "SELECT v.id \
                 FROM vendors v \
                 WHERE v.enabled = TRUE \
                   AND octet_length(v.credential_ciphertext) >= 30 \
                   AND v.adapter IN ('openrouter', 'qiniu') \
                   AND EXISTS ( \
                       SELECT 1 FROM vendor_models m \
                       WHERE m.vendor_id = v.id AND m.enabled = TRUE \
                   ) \
                 ORDER BY v.id \
                 LIMIT 64",
            )
            .fetch_all(&self.pool)
            .await?
        };
        Ok(rows)
    }

    /// Update only descriptive catalog metadata for existing mappings, preserving billing and routing.
    pub async fn refresh_vendor_catalog(
        &self,
        vendor_id: Uuid,
        expected_revision: i64,
        mut entries: Vec<(String, Value)>,
    ) -> Result<u64, StoreError> {
        let mut seen = std::collections::HashSet::with_capacity(entries.len());
        let mut has_duplicates = false;
        for (upstream, metadata) in &mut entries {
            if json_size(metadata) > MAX_JSON_BYTES {
                return Err(StoreError::InvalidVendor);
            }
            let fields = metadata.as_object_mut().ok_or(StoreError::InvalidVendor)?;
            // Missing limits are serialized as null even for catalogs
            // containing only model IDs. They cannot clear a configured cap.
            fields.retain(|key, value| {
                !value.is_null()
                    || !matches!(key.as_str(), "context_length" | "max_completion_tokens")
            });
            if !seen.insert(upstream.as_str()) {
                has_duplicates = true;
            }
        }

        let mut tx = self.begin_route_write().await?;
        // Acquire this only after upstream I/O; serialize the revision check with
        // configuration edits until all matching metadata updates commit.
        let revision: Option<i64> =
            sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1 FOR UPDATE")
                .bind(vendor_id)
                .fetch_optional(&mut *tx)
                .await?;
        if revision != Some(expected_revision) {
            return Err(StoreError::Conflict);
        }

        // A running job checks each model revision after upstream I/O. Descriptive
        // refreshes can wait until the next pass instead of invalidating those checks.
        if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM vendor_onboarding_jobs WHERE vendor_id=$1 AND status IN ('queued','running'))")
            .bind(vendor_id).fetch_one(&mut *tx).await? {
            return Ok(0);
        }

        // Preserve active commercial offers when refreshing descriptive-only
        // `capabilities->'catalog'` metadata (migration 0464 trigger guard).
        sqlx::query("SELECT set_config('niu.capability_backfill', 'catalog_refresh', true)")
            .execute(&mut *tx)
            .await?;

        // The catalog trigger can carry a text verification across an initial
        // explicit text declaration. Both identifiers must be plain chat models:
        // an alias can imply an image route even when its upstream name does not.
        let text_only = serde_json::json!(["text"]);
        let text_upstreams: Vec<&str> = entries
            .iter()
            .filter_map(|(id, metadata)| {
                (metadata["input_modalities"] == text_only
                    && metadata["output_modalities"] == text_only
                    && plain_text_identifier(id))
                .then_some(id.as_str())
            })
            .collect();
        if !text_upstreams.is_empty() {
            let mut aliases = sqlx::query_scalar::<_, String>(
                "SELECT alias FROM vendor_models WHERE vendor_id=$1 AND upstream_model=ANY($2)",
            )
            .bind(vendor_id)
            .bind(text_upstreams)
            .fetch_all(&mut *tx)
            .await?;
            aliases.retain(|alias| plain_text_identifier(alias));
            sqlx::query("SELECT set_config('niu.text_catalog_aliases', $1, true)")
                .bind(serde_json::json!(aliases).to_string())
                .execute(&mut *tx)
                .await?;
        }

        // Apply the override per alias. Two aliases for one upstream may have
        // different operator names. Compare the merged result for idempotence.
        let batch_size = if has_duplicates {
            1
        } else {
            entries.len().max(1)
        };
        let mut updated = 0;
        for batch in entries.chunks(batch_size) {
            let (upstreams, metadatas): (Vec<_>, Vec<_>) =
                batch.iter().map(|(id, data)| (id, data)).unzip();
            updated += sqlx::query(
                "WITH incoming AS (
                    SELECT vm.alias,
                      (CASE WHEN jsonb_typeof(vm.capabilities->'catalog') = 'object'
                        THEN (vm.capabilities->'catalog') - ARRAY[
                            'name','name_pinned','description','created','input_price','output_price'
                        ]
                        ELSE '{}'::jsonb END)
                      || CASE WHEN vm.capabilities->'catalog'->'name_pinned' = 'true'::jsonb
                        THEN u.metadata || jsonb_build_object('name',vm.capabilities->'catalog'->'name','name_pinned',true)
                        ELSE u.metadata - 'name_pinned' END AS metadata
                    FROM vendor_models vm
                    JOIN UNNEST($2::text[], $3::jsonb[]) AS u(upstream, metadata)
                      ON vm.upstream_model=u.upstream
                    WHERE vm.vendor_id=$1
                )
                UPDATE vendor_models m
                SET capabilities=jsonb_set(m.capabilities, '{catalog}', i.metadata),
                    revision=m.revision+1, updated_at=clock_timestamp()
                FROM incoming i
                WHERE m.vendor_id=$1 AND m.alias=i.alias
                  AND m.capabilities->'catalog' IS DISTINCT FROM i.metadata",
            )
            .bind(vendor_id)
            .bind(upstreams)
            .bind(metadatas)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        }
        self.commit_route_write(tx).await?;
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OperatorAuditActor;

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn personal_attempt_binding_pins_owner_and_revisions(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool.clone());
        let scope = store.default_prepaid_workspace().await.unwrap();
        let vendor = Uuid::new_v4();
        sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'personal binding fixture','openai','https://example.com/v1',$2)")
            .bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('personal-bind',$1,'upstream',$2)")
            .bind(vendor).bind(serde_json::json!({})).execute(&pool).await.unwrap();
        let revision: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
            .bind(vendor)
            .fetch_one(&pool)
            .await
            .unwrap();
        store
            .assign_personal_vendor_owner(vendor, scope.organization_id, revision)
            .await
            .unwrap();
        let route = store
            .personal_vendor_route(scope.organization_id, "personal-bind")
            .await
            .unwrap()
            .unwrap();
        let (_, attempt) = store
            .prepare_gateway_attempt(scope, "personal-bind", None, "fixture")
            .await
            .unwrap();
        store
            .bind_personal_attempt_route(scope, attempt, &route)
            .await
            .unwrap();
        assert!(
            store
                .bind_personal_attempt_route(scope, attempt, &route)
                .await
                .is_err()
        );
        assert!(
            sqlx::query("DELETE FROM personal_attempt_routes WHERE attempt_id=$1")
                .bind(attempt)
                .execute(&pool)
                .await
                .is_err()
        );
        // Deliberately unknown commercial references prove the personal guard
        // rejects before foreign-key validation, without fabricating funding.
        for statement in [
            "INSERT INTO customer_attempt_tariffs(attempt_id,revision_id) VALUES($1,$2)",
            "INSERT INTO provider_attempt_offers(attempt_id,provider_id,offer_id,revision_id) VALUES($1,$2,$2,$2)",
            "INSERT INTO customer_attempt_balance_accounts(attempt_id,organization_id,project_id,account_id,currency) SELECT id,organization_id,project_id,$2,'USD' FROM attempts WHERE id=$1",
        ] {
            let error = sqlx::query(statement)
                .bind(attempt)
                .bind(Uuid::new_v4())
                .execute(&pool)
                .await
                .unwrap_err();
            assert_eq!(
                error.as_database_error().unwrap().code().as_deref(),
                Some("P0008")
            );
        }
        let (_, stale) = store
            .prepare_gateway_attempt(scope, "personal-bind", None, "fixture")
            .await
            .unwrap();
        sqlx::query("UPDATE vendors SET revision=revision+1 WHERE id=$1")
            .bind(vendor)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            store
                .bind_personal_attempt_route(scope, stale, &route)
                .await
                .is_err()
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM personal_attempt_routes")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let execution: String = sqlx::query_scalar("SELECT execution FROM attempts WHERE id=$1")
            .bind(attempt)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(execution, "not_sent");
        let key = store
            .issue_key(scope, "Personal dispatch", &["personal-bind".into()], 3600)
            .await
            .unwrap();
        let principal = store.authenticate(&key.token).await.unwrap();
        let snapshot = store
            .guardrail_snapshot(scope, key.id)
            .await
            .unwrap()
            .unwrap();
        store
            .bind_inspected_guardrails(scope, attempt, key.id, &snapshot)
            .await
            .unwrap();
        store
            .set_attempt_dispatch_provider(scope, attempt, "openai")
            .await
            .unwrap();
        // The existing binding predates the rotation above and cannot dispatch.
        assert!(matches!(
            store.mark_dispatched(&principal, attempt).await,
            Err(StoreError::Conflict)
        ));
        let current = store
            .personal_vendor_route(scope.organization_id, "personal-bind")
            .await
            .unwrap()
            .unwrap();
        let (_, ready) = store
            .prepare_gateway_attempt(scope, "personal-bind", None, "fixture")
            .await
            .unwrap();
        store
            .bind_personal_attempt_route(scope, ready, &current)
            .await
            .unwrap();
        store
            .set_attempt_dispatch_provider(scope, ready, "openai")
            .await
            .unwrap();
        // Personal dispatch must carry the policy inspection evidence.
        assert!(matches!(
            store.mark_dispatched(&principal, ready).await,
            Err(StoreError::Conflict)
        ));
        store
            .bind_inspected_guardrails(scope, ready, key.id, &snapshot)
            .await
            .unwrap();
        store.mark_dispatched(&principal, ready).await.unwrap();
        assert!(store.mark_dispatched(&principal, ready).await.is_err());
        let reservations: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customer_balance_reservations")
                .fetch_one(&pool)
                .await
                .unwrap();
        let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((reservations, entries), (0, 0));
        let (_, disabled) = store
            .prepare_gateway_attempt(scope, "personal-bind", None, "fixture")
            .await
            .unwrap();
        store
            .bind_personal_attempt_route(scope, disabled, &current)
            .await
            .unwrap();
        store
            .bind_inspected_guardrails(scope, disabled, key.id, &snapshot)
            .await
            .unwrap();
        store
            .set_attempt_dispatch_provider(scope, disabled, "openai")
            .await
            .unwrap();
        sqlx::query("UPDATE vendor_models SET enabled=false WHERE alias='personal-bind'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            store.mark_dispatched(&principal, disabled).await,
            Err(StoreError::Conflict)
        ));
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn personal_route_reads_require_owner_and_enabled_configuration(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool.clone());
        let owner = store
            .create_prepaid_organization("Owner", "USD")
            .await
            .unwrap();
        let foreign = store
            .create_prepaid_organization("Foreign", "USD")
            .await
            .unwrap();
        let vendor = Uuid::new_v4();
        sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'personal read fixture','openai','https://example.com/v1',$2)")
            .bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('personal-read',$1,'upstream',$2)")
            .bind(vendor).bind(serde_json::json!({})).execute(&pool).await.unwrap();
        assert!(
            store
                .personal_vendor_route(owner, "personal-read")
                .await
                .unwrap()
                .is_none()
        );
        let revision: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
            .bind(vendor)
            .fetch_one(&pool)
            .await
            .unwrap();
        store
            .assign_personal_vendor_owner(vendor, owner, revision)
            .await
            .unwrap();
        let reopened = Store::from_pool(pool.clone());
        let listed = store.vendors_with_supplier(None).await.unwrap();
        assert_eq!(
            listed
                .iter()
                .find(|value| value["id"] == vendor.to_string())
                .unwrap()["owner_funded"],
            true
        );
        assert_eq!(
            reopened
                .vendor_models_with_availability(vendor)
                .await
                .unwrap()[0]["available"],
            true
        );
        assert_eq!(
            reopened
                .vendor_models_with_availability(vendor)
                .await
                .unwrap()[0]["owner_funded"],
            true
        );
        let route = reopened
            .personal_vendor_route(owner, "personal-read")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(route.vendor.id, vendor);
        assert_eq!(route.model.upstream_model, "upstream");
        assert!(
            reopened
                .personal_vendor_route(foreign, "personal-read")
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            reopened
                .personal_vendor_route(owner, "missing")
                .await
                .unwrap()
                .is_none()
        );
        sqlx::query("UPDATE vendor_models SET enabled=false WHERE alias='personal-read'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            reopened
                .personal_vendor_route(owner, "personal-read")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reopened
                .vendor_models_with_availability(vendor)
                .await
                .unwrap()[0]["available"],
            false
        );
        sqlx::query("UPDATE vendor_models SET enabled=true WHERE alias='personal-read'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE vendors SET enabled=false WHERE id=$1")
            .bind(vendor)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            reopened
                .personal_vendor_route(owner, "personal-read")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reopened
                .vendor_models_with_availability(vendor)
                .await
                .unwrap()[0]["available"],
            false
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn personal_owner_is_durable_immutable_and_never_grants_funds(pool: sqlx::PgPool) {
        let store = Store::from_pool(pool.clone());
        let owner = store
            .create_prepaid_organization("Personal owner", "USD")
            .await
            .unwrap();
        let other = store
            .create_prepaid_organization("Other owner", "USD")
            .await
            .unwrap();
        let vendor = store
            .create_vendor(VendorInput {
                id: Uuid::new_v4(),
                name: "Owned key".into(),
                adapter: "openrouter".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                credential_ciphertext: vec![1; 32],
            })
            .await
            .unwrap();
        assert!(
            store
                .assign_personal_vendor_owner(vendor.id, owner, vendor.revision + 1)
                .await
                .is_err()
        );
        assert_eq!(
            store.personal_vendor_organization(vendor.id).await.unwrap(),
            None
        );
        store
            .assign_personal_vendor_owner(vendor.id, owner, vendor.revision)
            .await
            .unwrap();
        store
            .assign_personal_vendor_owner(vendor.id, owner, vendor.revision)
            .await
            .unwrap();
        let reopened = Store::from_pool(pool.clone());
        assert_eq!(
            reopened
                .personal_vendor_organization(vendor.id)
                .await
                .unwrap(),
            Some(owner)
        );
        assert!(
            reopened
                .assign_personal_vendor_owner(vendor.id, other, vendor.revision + 1)
                .await
                .is_err()
        );
        assert!(
            sqlx::query(
                "UPDATE personal_vendor_ownership SET organization_id=$2 WHERE vendor_id=$1"
            )
            .bind(vendor.id)
            .bind(other)
            .execute(&pool)
            .await
            .is_err()
        );
        assert!(
            sqlx::query("DELETE FROM personal_vendor_ownership WHERE vendor_id=$1")
                .bind(vendor.id)
                .execute(&pool)
                .await
                .is_err()
        );
        let audit:i64=sqlx::query_scalar("SELECT count(*) FROM vendor_audit_events WHERE vendor_id=$1 AND action='personal_owner_assigned'").bind(vendor.id).fetch_one(&pool).await.unwrap();
        assert_eq!(audit, 1);
        let funds: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1",
        )
        .bind(owner)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(funds, 0);
        let concurrent = store
            .create_vendor(VendorInput {
                id: Uuid::new_v4(),
                name: "Concurrent owner".into(),
                adapter: "openrouter".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                credential_ciphertext: vec![1; 32],
            })
            .await
            .unwrap();
        let (first, second) = tokio::join!(
            store.assign_personal_vendor_owner(concurrent.id, owner, concurrent.revision),
            reopened.assign_personal_vendor_owner(concurrent.id, other, concurrent.revision),
        );
        assert_ne!(first.is_ok(), second.is_ok());
        let assigned = store
            .personal_vendor_organization(concurrent.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(assigned, if first.is_ok() { owner } else { other });
        assert_eq!(
            store.vendor(concurrent.id).await.unwrap().unwrap().revision,
            concurrent.revision + 1
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires PostgreSQL"]
    async fn personal_credentials_and_commercial_offer_authorizations_are_exclusive(
        pool: sqlx::PgPool,
    ) {
        let store = Store::from_pool(pool.clone());
        let owner = store
            .create_prepaid_organization("Personal owner", "USD")
            .await
            .unwrap();
        let supplier = store
            .create_provider_business("Commercial fixture")
            .await
            .unwrap();
        for personal in [true, false] {
            let vendor = store
                .create_vendor(VendorInput {
                    id: Uuid::new_v4(),
                    name: if personal {
                        "Personal fixture"
                    } else {
                        "Commercial fixture"
                    }
                    .into(),
                    adapter: "openrouter".into(),
                    api_base: "https://openrouter.ai/api/v1".into(),
                    enabled: true,
                    credential_ciphertext: vec![1; 32],
                })
                .await
                .unwrap();
            let alias = if personal {
                "personal-fixture"
            } else {
                "commercial-fixture"
            };
            store
                .upsert_vendor_model(
                    vendor.id,
                    VendorModelInput {
                        alias: alias.into(),
                        upstream_model: "fixture".into(),
                        public_catalog: false,
                        enabled: true,
                        capabilities: serde_json::json!({}),
                        pricing: None,
                        expected_revision: None,
                    },
                )
                .await
                .unwrap();
            let revision = store
                .publish_provider_offer(
                    supplier,
                    &crate::ProviderOfferInput {
                        model_alias: alias.into(),
                        currency: "USD".into(),
                        prompt_rate: "1".into(),
                        completion_rate: "1".into(),
                        expected_revision: None,
                    },
                )
                .await
                .unwrap();
            let offer: Uuid =
                sqlx::query_scalar("SELECT id FROM provider_offers WHERE model_alias=$1")
                    .bind(alias)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            store
                .associate_vendor_supplier(vendor.id, supplier, vendor.revision)
                .await
                .unwrap();
            let current_revision = store.vendor(vendor.id).await.unwrap().unwrap().revision;
            if personal {
                store
                    .assign_personal_vendor_owner(vendor.id, owner, current_revision)
                    .await
                    .unwrap();
                assert!(
                    store
                        .enable_authorized_provider_offer(
                            supplier,
                            offer,
                            revision,
                            OperatorAuditActor::Installation,
                        )
                        .await
                        .is_err()
                );
                assert!(
                    sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
                        .bind(offer)
                        .execute(&pool)
                        .await
                        .is_err()
                );
            } else {
                store
                    .enable_authorized_provider_offer(
                        supplier,
                        offer,
                        revision,
                        OperatorAuditActor::Installation,
                    )
                    .await
                    .unwrap();
                // A paused offer keeps its exact authorization, so the
                // credential still cannot be converted to personal supply.
                sqlx::query("UPDATE provider_offers SET active=FALSE WHERE id=$1")
                    .bind(offer)
                    .execute(&pool)
                    .await
                    .unwrap();
                assert!(
                    store
                        .assign_personal_vendor_owner(vendor.id, owner, current_revision)
                        .await
                        .is_err()
                );
                sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
                    .bind(offer)
                    .execute(&pool)
                    .await
                    .unwrap();
                assert!(
                    store
                        .assign_personal_vendor_owner(vendor.id, owner, current_revision)
                        .await
                        .is_err()
                );
                assert_eq!(
                    store.personal_vendor_organization(vendor.id).await.unwrap(),
                    None
                );
            }
        }
    }

    #[test]
    fn api_base_accepts_https_and_loopback_http_only() {
        for value in [
            "https://openrouter.ai/api/v1",
            "http://localhost:4010/v1",
            "http://127.0.0.1:4010/v1",
            "http://[::1]:4010/v1",
        ] {
            assert!(validate_api_base(value).is_ok(), "rejected {value}");
        }

        for value in [
            "http://api.example.test/v1",
            "http://192.0.2.1/v1",
            "ftp://localhost/file",
            "https://user:secret@example.test/v1",
            "https://example.test/v1?token=secret",
            "https://example.test/v1#fragment",
        ] {
            assert!(validate_api_base(value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn credential_ciphertext_matches_crypto_envelope_bounds() {
        assert!(
            validate_vendor(&VendorInput {
                id: Uuid::nil(),
                name: "OpenRouter".to_owned(),
                adapter: "openrouter".to_owned(),
                api_base: "https://openrouter.ai/api/v1".to_owned(),
                enabled: true,
                credential_ciphertext: vec![0; 30],
            })
            .is_ok()
        );
        assert!(
            validate_vendor(&VendorInput {
                id: Uuid::nil(),
                name: "OpenRouter".to_owned(),
                adapter: "openrouter".to_owned(),
                api_base: "https://openrouter.ai/api/v1".to_owned(),
                enabled: true,
                credential_ciphertext: vec![0; 29],
            })
            .is_err()
        );
    }

    #[test]
    fn import_alias_disambiguation_handles_collisions_and_long_ids() {
        let mut taken = HashSet::from([
            "openai/gpt-4.1-mini".to_owned(),
            "openai/gpt-4.1-mini-2".to_owned(),
        ]);
        assert_eq!(
            resolve_available_import_alias("openai/gpt-4o", "gpt-4o", &taken),
            "openai/gpt-4o"
        );
        assert_eq!(
            resolve_available_import_alias("openai/gpt-4.1-mini", "gpt-4.1-mini", &taken),
            "openai/gpt-4.1-mini-3"
        );
        let long_alias = format!("openai/{}", "a".repeat(193));
        assert_eq!(long_alias.len(), MAX_MODEL_ALIAS_CHARS);
        taken.insert(long_alias.clone());
        let resolved = resolve_available_import_alias(&long_alias, "upstream-long-model", &taken);
        assert_ne!(resolved, long_alias);
        assert!(resolved.len() <= MAX_MODEL_ALIAS_CHARS);
        assert!(resolved.chars().count() <= MAX_MODEL_ALIAS_CHARS);
        assert!(validate_text(&resolved, MAX_MODEL_ALIAS_CHARS).is_ok());
    }
}
