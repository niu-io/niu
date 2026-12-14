use std::{
    collections::HashMap,
    env,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize},
    },
};

use axum::http::HeaderMap;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{config::AppConfig, error::ApiError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    Internal,
    Resale,
}
impl OperatingMode {
    fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value.map(str::trim) {
            // Self-use and commercial deployments share the single unified pricing,
            // workspace, and ledger workflow (with self-use organizations granted
            // unlimited_credit). Accept legacy `internal` env values seamlessly so
            // existing Compose / .env deployments upgrade without startup failure.
            None | Some("") | Some("internal") | Some("resale") => Ok(Self::Resale),
            _ => Err("NIU_OPERATING_MODE must be internal or resale"),
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub(crate) operating_mode: OperatingMode,
    pub(crate) route_registry:
        Arc<tokio::sync::RwLock<Option<Arc<crate::vendors::publication::Published>>>>,
    pub(crate) route_registry_reload: Arc<tokio::sync::Mutex<()>>,
    pub(crate) trusted_proxies: Arc<Vec<ipnet::IpNet>>,
    pub(crate) password_auth: Option<Arc<crate::admin::passwords::Runtime>>,
    pub(crate) oauth: Arc<crate::admin::oauth::OAuthRuntime>,
    pub(crate) email: Option<Arc<crate::email::Mailer>>,
    pub(crate) payments: Option<Arc<crate::payments::Runtime>>,
    pub(crate) epay_payments: Option<Arc<crate::payments::EPayRuntime>>,
    #[allow(clippy::type_complexity)]
    pub(crate) epay_runtime_cache: Arc<
        std::sync::Mutex<
            Option<(
                i64,
                usize,
                Vec<u8>,
                Option<Arc<crate::payments::EPayRuntime>>,
            )>,
        >,
    >,
    pub(crate) payment_configuration_guard: Arc<tokio::sync::RwLock<()>>,
    pub(crate) stripe_payments: Option<Arc<crate::payments::StripeRuntime>>,
    pub(crate) codex: Arc<crate::codex::Runtime>,
    pub config: Arc<AppConfig>,
    pub(crate) detectors: Arc<HashMap<String, crate::guardrails::detector::Runtime>>,
    pub(crate) image_detectors: Arc<HashMap<String, niu_media::image_detector::Runtime>>,
    pub(crate) media_detectors: Arc<HashMap<String, niu_media::media_detector::Runtime>>,
    pub(crate) vendor_cipher: Option<Arc<crate::vendors::crypto::CredentialCipher>>,
    pub(crate) discovery_notify: Arc<tokio::sync::Notify>,
    pub enterprise: Option<Arc<crate::enterprise::EnterpriseRuntime>>,
    provider_keys: Arc<HashMap<String, String>>,
    pub store: niu_storage::Store,
    pub(crate) gateway_writes: crate::admission::GatewayWrites,
    pub(crate) diagnostic_writes: tokio_util::task::TaskTracker,
    price_revisions: Arc<tokio::sync::RwLock<PriceRevisionCache>>,
    pub admin_tokens: Arc<TokenSet>,
    pub requests: Arc<AtomicU64>,
    pub failures: Arc<AtomicU64>,
    pub(crate) inference_in_flight: Arc<AtomicUsize>,
    pub usage: Arc<crate::usage::UsageMetrics>,
    #[cfg(test)]
    pub(crate) preset_endpoint_overrides: std::collections::BTreeMap<String, String>,
}

const MAX_CACHED_PRICE_REVISIONS: usize = 4096;

#[derive(Default)]
struct PriceRevisionCache {
    entries: HashMap<PriceRevisionKey, uuid::Uuid>,
    order: std::collections::VecDeque<PriceRevisionKey>,
}

impl PriceRevisionCache {
    fn get(
        &self,
        scope: niu_storage::TenantScope,
        resource_id: &str,
        offer_revision: &str,
    ) -> Option<uuid::Uuid> {
        let lookup = BorrowedPriceRevisionKey {
            organization_id: scope.organization_id,
            project_id: scope.project_id,
            resource_id,
            offer_revision,
        };
        self.entries
            .get(&lookup as &dyn PriceRevisionLookup)
            .copied()
    }

    fn insert(&mut self, key: PriceRevisionKey, id: uuid::Uuid) {
        if self.entries.contains_key(&key) {
            return;
        }
        while self.entries.len() >= MAX_CACHED_PRICE_REVISIONS {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, id);
    }
}

#[derive(Clone, Debug, Eq)]
struct PriceRevisionKey {
    organization_id: uuid::Uuid,
    project_id: uuid::Uuid,
    resource_id: String,
    offer_revision: String,
}

impl PartialEq for PriceRevisionKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_tuple() == other.as_tuple()
    }
}

impl std::hash::Hash for PriceRevisionKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_tuple().hash(state);
    }
}

trait PriceRevisionLookup {
    fn as_tuple(&self) -> (uuid::Uuid, uuid::Uuid, &str, &str);
}

impl PriceRevisionLookup for PriceRevisionKey {
    fn as_tuple(&self) -> (uuid::Uuid, uuid::Uuid, &str, &str) {
        (
            self.organization_id,
            self.project_id,
            &self.resource_id,
            &self.offer_revision,
        )
    }
}

struct BorrowedPriceRevisionKey<'a> {
    organization_id: uuid::Uuid,
    project_id: uuid::Uuid,
    resource_id: &'a str,
    offer_revision: &'a str,
}

impl PriceRevisionLookup for BorrowedPriceRevisionKey<'_> {
    fn as_tuple(&self) -> (uuid::Uuid, uuid::Uuid, &str, &str) {
        (
            self.organization_id,
            self.project_id,
            self.resource_id,
            self.offer_revision,
        )
    }
}

impl PartialEq for dyn PriceRevisionLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_tuple() == other.as_tuple()
    }
}

impl Eq for dyn PriceRevisionLookup + '_ {}

impl std::hash::Hash for dyn PriceRevisionLookup + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_tuple().hash(state);
    }
}

impl<'a> std::borrow::Borrow<dyn PriceRevisionLookup + 'a> for PriceRevisionKey {
    fn borrow(&self) -> &(dyn PriceRevisionLookup + 'a) {
        self
    }
}

fn require_demo_account_loopback_bind(
    niu_bind: Option<&str>,
    port: Option<&str>,
    auth_public_origin: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    if auth_public_origin
        .map(str::trim)
        .is_some_and(|origin| origin.starts_with("https://"))
    {
        return Ok(());
    }
    let bind = niu_bind
        .map(str::to_owned)
        .unwrap_or_else(|| format!("0.0.0.0:{}", port.unwrap_or("2555")));
    let addr: std::net::SocketAddr = bind.parse()?;
    if !addr.ip().is_loopback() {
        return Err(
            "NIU_DEMO_ACCOUNT_ENABLED requires a loopback bind or an https:// NIU_AUTH_PUBLIC_ORIGIN"
                .into(),
        );
    }
    Ok(())
}

fn resolve_demo_account_password(raw: Option<&str>) -> Result<String, Box<dyn std::error::Error>> {
    let password = raw
        .filter(|value| !value.trim().is_empty())
        .ok_or("NIU_DEMO_ACCOUNT_ENABLED requires an explicit NIU_DEMO_ACCOUNT_PASSWORD")?;
    if password.eq_ignore_ascii_case("Hello123") {
        return Err(
            "NIU_DEMO_ACCOUNT_PASSWORD must not use the well-known development password".into(),
        );
    }
    Ok(password.to_owned())
}

impl AppState {
    pub async fn load_from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let mode_value = match env::var("NIU_OPERATING_MODE") {
            Ok(value) => Some(value),
            Err(env::VarError::NotPresent) => None,
            Err(_) => return Err("NIU_OPERATING_MODE must be valid text".into()),
        };
        let operating_mode = OperatingMode::parse(mode_value.as_deref())?;
        let config = AppConfig::load()?;
        let enterprise = crate::enterprise::EnterpriseRuntime::from_env().await?;
        let database_url =
            env::var("NIU_DATABASE_URL").map_err(|_| "NIU_DATABASE_URL is required")?;
        let max_connections = match env::var("NIU_DATABASE_MAX_CONNECTIONS") {
            Ok(value) => value
                .parse::<u32>()
                .map_err(|_| "NIU_DATABASE_MAX_CONNECTIONS must be an integer from 1 to 256")?,
            Err(env::VarError::NotPresent) => 32,
            Err(_) => {
                return Err("NIU_DATABASE_MAX_CONNECTIONS must be an integer from 1 to 256".into());
            }
        };
        if !(1..=256).contains(&max_connections) {
            return Err("NIU_DATABASE_MAX_CONNECTIONS must be an integer from 1 to 256".into());
        }
        let store =
            niu_storage::Store::connect_with_max_connections(&database_url, max_connections)
                .await
                .map_err(|_| "Cannot initialize gateway database")?;
        let provider_keys: HashMap<String, String> = config
            .models
            .values()
            .filter_map(|model| {
                env::var(&model.api_key_env)
                    .ok()
                    .filter(|secret| !secret.is_empty() && !secret.starts_with("replace-"))
                    .map(|secret| (model.api_key_env.clone(), secret))
            })
            .collect();
        let store =
            store.with_route_compiler(Arc::new(crate::vendors::publication::Compiler::new(
                config.models.clone(),
                provider_keys.keys().cloned().collect(),
            )?));
        if store
            .encryption_rotation_active()
            .await
            .map_err(|_| "Cannot inspect encryption maintenance state")?
        {
            return Err("Encryption rotation is incomplete; finish offline maintenance before starting the Gateway".into());
        }
        let vendor_cipher = env::var("NIU_VENDOR_ENCRYPTION_KEY")
            .ok()
            .map(|key| crate::vendors::crypto::CredentialCipher::new(&key))
            .transpose()?
            .map(Arc::new);
        crate::vendors::validate_saved_codex_credentials(&store, vendor_cipher.as_deref()).await?;
        let seeds =
            crate::vendors::collect_seeds_from_env(&store, vendor_cipher.as_deref()).await?;
        let expected_generation = match env::var("NIU_ROUTING_EXPECTED_GENERATION") {
            Ok(value) => Some(
                value
                    .parse::<i64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or("NIU_ROUTING_EXPECTED_GENERATION must be a positive generation")?,
            ),
            Err(env::VarError::NotPresent) => None,
            Err(_) => return Err("Invalid NIU_ROUTING_EXPECTED_GENERATION".into()),
        };
        crate::vendors::validate_saved_credentials(&store, vendor_cipher.as_deref()).await?;
        crate::vendors::credential_lifecycle::backfill_all_credentials(
            &store,
            vendor_cipher.as_deref(),
        )
        .await;
        crate::payments::validate_saved_configuration(&store, vendor_cipher.as_deref()).await?;
        crate::resource_events::validate_saved_signing_credentials(
            &store,
            vendor_cipher.as_deref(),
        )
        .await?;
        crate::admin::validate_saved_api_key_secrets(&store, vendor_cipher.as_deref()).await?;
        crate::vendors::validate_retained_content(&store, vendor_cipher.as_deref()).await?;
        let admin_tokens = TokenSet::parse(
            "NIU_ADMIN_TOKENS",
            env::var("NIU_ADMIN_TOKENS").unwrap_or_default(),
        )?;
        let mut state =
            Self::new(config, store, admin_tokens, provider_keys).with_enterprise(enterprise);
        state.operating_mode = operating_mode;
        state.vendor_cipher = vendor_cipher;
        state.payments = crate::payments::Runtime::from_env().await?.map(Arc::new);
        state.epay_payments = crate::payments::EPayRuntime::from_env()?.map(Arc::new);
        state.stripe_payments = crate::payments::StripeRuntime::from_env(
            state.store.platform_currency().await?.as_deref(),
        )?
        .map(Arc::new);
        crate::payments::validate_mock_integrations(&state).await?;
        state.password_auth = crate::admin::passwords::Runtime::from_env()
            .await?
            .map(Arc::new);
        state.oauth = Arc::new(crate::admin::oauth::OAuthRuntime::from_env()?);
        state.email = crate::email::Mailer::from_env()?.map(Arc::new);
        if let Some(ref runtime) = state.password_auth
            && env::var("NIU_DEMO_ACCOUNT_ENABLED").as_deref() == Ok("1")
        {
            require_demo_account_loopback_bind(
                env::var("NIU_BIND").ok().as_deref(),
                env::var("PORT").ok().as_deref(),
                env::var("NIU_AUTH_PUBLIC_ORIGIN").ok().as_deref(),
            )?;
            let demo_password = resolve_demo_account_password(
                env::var("NIU_DEMO_ACCOUNT_PASSWORD").ok().as_deref(),
            )?;
            runtime
                .provision_local_account(&state.store, "demo@niu.io", &demo_password)
                .await?;
            if env::var("NIU_DEMO_PLATFORM_ADMIN").as_deref() == Ok("1") {
                state.store.grant_demo_platform_administration().await?;
            }
        }
        if let Ok(origin) = env::var("NIU_DEV_MEMBER_ORIGIN") {
            if state.password_auth.is_some() {
                return Err(
                    "Development member origin cannot override production authentication".into(),
                );
            }
            let email = env::var("NIU_DEV_USERNAME")?;
            let password = env::var("NIU_DEV_PASSWORD")?;
            let bind: std::net::SocketAddr = env::var("NIU_BIND")?.parse()?;
            if !bind.ip().is_loopback() {
                return Err("Development member login requires a loopback bind".into());
            }
            let runtime = crate::admin::passwords::Runtime::local(&origin).await?;
            runtime
                .provision_local_account(&state.store, &email, &password)
                .await?;
            state.password_auth = Some(Arc::new(runtime));
        }
        if let Some(auth) = state.password_auth.as_mut() {
            let Some(auth) = Arc::get_mut(auth) else {
                return Err("Authentication runtime is already shared during setup".into());
            };
            auth.configure_demo_from_env()?;
        } else if env::var_os("NIU_DEMO_LOGIN_EMAIL").is_some()
            || env::var_os("NIU_DEMO_LOGIN_PASSWORD").is_some()
        {
            return Err("Demo sign-in requires member authentication to be configured".into());
        }
        state.trusted_proxies = Arc::new(crate::request_source::trusted_proxies()?);
        state.store.bootstrap_route_registry(seeds, expected_generation).await
            .map_err(|_| "Cannot publish routing configuration; inspect static credentials and the expected current generation")?;
        Ok(state)
    }

    pub(crate) fn new(
        config: AppConfig,
        store: niu_storage::Store,
        admin_tokens: TokenSet,
        provider_keys: HashMap<String, String>,
    ) -> Self {
        let inference_in_flight = Arc::new(AtomicUsize::new(0));
        let gateway_writes =
            crate::admission::GatewayWrites::new(store.clone(), inference_in_flight.clone());
        let detectors = config
            .detectors
            .iter()
            .map(|(name, config)| {
                (
                    name.clone(),
                    crate::guardrails::detector::Runtime::new(config.clone()),
                )
            })
            .collect();
        let image_detectors = config
            .image_detectors
            .iter()
            .filter_map(|(name, config)| {
                niu_media::image_detector::Runtime::new(config.clone())
                    .ok()
                    .map(|runtime| (name.clone(), runtime))
            })
            .collect();
        let media_detectors = config
            .media_detectors
            .iter()
            .filter_map(|(name, config)| {
                niu_media::media_detector::Runtime::new(config.clone())
                    .ok()
                    .map(|runtime| (name.clone(), runtime))
            })
            .collect();
        Self {
            // Internal constructor preserves existing programmatic fixtures; runtime always
            // sets the explicit deployment policy parsed above (default Internal).
            operating_mode: OperatingMode::Resale,
            route_registry: Arc::new(tokio::sync::RwLock::new(None)),
            route_registry_reload: Arc::new(tokio::sync::Mutex::new(())),
            trusted_proxies: Arc::new(Vec::new()),
            image_detectors: Arc::new(image_detectors),
            media_detectors: Arc::new(media_detectors),
            password_auth: None,
            oauth: Arc::new(crate::admin::oauth::OAuthRuntime::empty()),
            email: None,
            detectors: Arc::new(detectors),
            payments: None,
            stripe_payments: None,
            epay_payments: None,
            epay_runtime_cache: Arc::new(std::sync::Mutex::new(None)),
            payment_configuration_guard: Arc::new(tokio::sync::RwLock::new(())),
            codex: Arc::new(crate::codex::Runtime::default()),
            config: Arc::new(config),
            enterprise: None,
            vendor_cipher: None,
            discovery_notify: Arc::new(tokio::sync::Notify::new()),
            provider_keys: Arc::new(provider_keys),
            store,
            gateway_writes,
            diagnostic_writes: tokio_util::task::TaskTracker::new(),
            price_revisions: Arc::new(tokio::sync::RwLock::new(PriceRevisionCache::default())),
            admin_tokens: Arc::new(admin_tokens),
            requests: Arc::new(AtomicU64::new(0)),
            failures: Arc::new(AtomicU64::new(0)),
            inference_in_flight,
            usage: Arc::new(crate::usage::UsageMetrics::default()),
            #[cfg(test)]
            preset_endpoint_overrides: std::collections::BTreeMap::new(),
        }
    }

    fn with_enterprise(
        mut self,
        enterprise: Option<Arc<crate::enterprise::EnterpriseRuntime>>,
    ) -> Self {
        self.enterprise = enterprise;
        self
    }

    pub fn provider_key(&self, name: &str) -> Option<&str> {
        self.provider_keys.get(name).map(String::as_str)
    }

    pub(crate) async fn publish_price_revision(
        &self,
        scope: niu_storage::TenantScope,
        resource_id: &str,
        offer_revision: &str,
        input: niu_storage::PriceInput<'_>,
    ) -> Result<uuid::Uuid, niu_storage::StoreError> {
        if let Some(id) = self
            .price_revisions
            .read()
            .await
            .get(scope, resource_id, offer_revision)
        {
            return Ok(id);
        }

        // Price revisions are immutable. Publish once per workspace and route
        // revision, then avoid a serialized project-row lookup on every call.
        let id = self.store.publish_price(scope, input).await?;
        let mut revisions = self.price_revisions.write().await;
        if let Some(id) = revisions.get(scope, resource_id, offer_revision) {
            return Ok(id);
        }
        let key = PriceRevisionKey {
            organization_id: scope.organization_id,
            project_id: scope.project_id,
            resource_id: resource_id.to_owned(),
            offer_revision: offer_revision.to_owned(),
        };
        revisions.insert(key, id);
        Ok(id)
    }

    pub(crate) fn track_inference(&self) -> InferenceRequestGuard {
        self.inference_in_flight
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        InferenceRequestGuard(self.inference_in_flight.clone())
    }

    pub async fn authorize_api(
        &self,
        header: Option<&str>,
    ) -> Result<niu_storage::Principal, ApiError> {
        let token = header
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(ApiError::unauthorized)?;
        self.store
            .authenticate_with_ip(token, crate::request_source::current_ip())
            .await
            .map_err(ApiError::from_store)
    }

    /// Authorize an inference request using Niu's separate credential header
    /// when present. This lets clients retain a provider Authorization header
    /// without making it the Niu project credential.
    pub async fn authorize_api_headers(
        &self,
        headers: &HeaderMap,
    ) -> Result<niu_storage::Principal, ApiError> {
        self.authorize_api_headers_with_permission(headers, niu_storage::AdminPermission::Write)
            .await
    }

    async fn authenticate_header_token(
        &self,
        headers: &HeaderMap,
        header_name: &str,
    ) -> Result<niu_storage::Principal, ApiError> {
        let values = headers.get_all(header_name).iter().collect::<Vec<_>>();
        if values.len() != 1 {
            return Err(ApiError::unauthorized());
        }
        let token = values[0].to_str().map_err(|_| ApiError::unauthorized())?;
        if token.is_empty() || token.trim() != token {
            return Err(ApiError::unauthorized());
        }
        self.store
            .authenticate_with_ip(token, crate::request_source::current_ip())
            .await
            .map_err(ApiError::from_store)
    }

    pub async fn authorize_invocation_headers(
        &self,
        headers: &HeaderMap,
        protocol: &str,
    ) -> Result<niu_storage::Principal, ApiError> {
        let has_explicit_niu_auth = headers.contains_key("x-niu-api-key")
            || headers.contains_key("x-niu-key-id")
            || headers.contains_key("x-niu-workspace-id");
        let native_header = match protocol {
            "messages" => Some("x-api-key"),
            "content" => Some("x-goog-api-key"),
            _ => None,
        };
        let principal = if has_explicit_niu_auth {
            self.authorize_api_headers_with_permission(headers, niu_storage::AdminPermission::Write)
                .await?
        } else {
            let has_auth = headers.contains_key(axum::http::header::AUTHORIZATION);
            let has_native = native_header.is_some_and(|name| headers.contains_key(name));
            match (has_auth, has_native, native_header) {
                (true, true, Some(native_name)) => {
                    // Reject conflicting distinct credentials when both Authorization
                    // and a protocol-native API key header are supplied without x-niu-api-key.
                    let auth_values = headers
                        .get_all(axum::http::header::AUTHORIZATION)
                        .iter()
                        .collect::<Vec<_>>();
                    let native_values = headers.get_all(native_name).iter().collect::<Vec<_>>();
                    if auth_values.len() != 1 || native_values.len() != 1 {
                        return Err(ApiError::unauthorized());
                    }
                    let auth_token = auth_values[0]
                        .to_str()
                        .ok()
                        .and_then(|v| v.strip_prefix("Bearer "))
                        .ok_or_else(ApiError::unauthorized)?;
                    let native_token = native_values[0]
                        .to_str()
                        .map_err(|_| ApiError::unauthorized())?;
                    if native_token.is_empty()
                        || native_token.trim() != native_token
                        || auth_token != native_token
                    {
                        return Err(ApiError::unauthorized());
                    }
                    self.authorize_api_headers_with_permission(
                        headers,
                        niu_storage::AdminPermission::Write,
                    )
                    .await?
                }
                (false, true, Some(native_name)) => {
                    self.authenticate_header_token(headers, native_name).await?
                }
                _ => {
                    if headers
                        .get_all(axum::http::header::AUTHORIZATION)
                        .iter()
                        .count()
                        > 1
                    {
                        return Err(ApiError::unauthorized());
                    }
                    self.authorize_api_headers_with_permission(
                        headers,
                        niu_storage::AdminPermission::Write,
                    )
                    .await?
                }
            }
        };
        if !principal.invocation_allowed() {
            return Err(ApiError::from_store(
                niu_storage::StoreError::InvocationDenied,
            ));
        }
        if !principal.allows_invocation_protocol(protocol) {
            return Err(ApiError::invocation_protocol_not_authorized());
        }
        Ok(principal)
    }

    /// Authorize read-only model discovery and key/credits introspection
    /// endpoints (`/v1/models`, `/v1/models/{id}`, `/v1/key`, `/v1/auth/key`,
    /// `/v1/credits`, `/v1beta/models`, `/v1beta/models/{id}`) accepting
    /// standard Niu/Bearer credentials as well as native Anthropic (`x-api-key`)
    /// and Google GenAI (`x-goog-api-key`) headers so official multi-protocol
    /// SDKs can discover models and inspect credentials without changing headers.
    ///
    /// Rejects duplicate headers or conflicting distinct tokens when multiple
    /// auth headers are supplied without an explicit `x-niu-api-key` / `x-niu-key-id`.
    pub async fn authorize_discovery_api_headers(
        &self,
        headers: &HeaderMap,
        dashboard_permission: niu_storage::AdminPermission,
    ) -> Result<niu_storage::Principal, ApiError> {
        if headers.contains_key("x-niu-api-key")
            || headers.contains_key("x-niu-key-id")
            || headers.contains_key("x-niu-workspace-id")
        {
            return self
                .authorize_api_headers_with_permission(headers, dashboard_permission)
                .await;
        }
        let mut tokens: Vec<&str> = Vec::new();
        let auth_values = headers
            .get_all(axum::http::header::AUTHORIZATION)
            .iter()
            .collect::<Vec<_>>();
        if auth_values.len() > 1 {
            return Err(ApiError::unauthorized());
        }
        if let Some(value) = auth_values.first() {
            let token = value
                .to_str()
                .ok()
                .and_then(|v| v.strip_prefix("Bearer "))
                .filter(|t| !t.is_empty() && t.trim() == *t)
                .ok_or_else(ApiError::unauthorized)?;
            tokens.push(token);
        }
        for header_name in ["x-api-key", "x-goog-api-key"] {
            let values = headers.get_all(header_name).iter().collect::<Vec<_>>();
            if values.len() > 1 {
                return Err(ApiError::unauthorized());
            }
            if let Some(value) = values.first() {
                let token = value
                    .to_str()
                    .ok()
                    .filter(|t| !t.is_empty() && t.trim() == *t)
                    .ok_or_else(ApiError::unauthorized)?;
                tokens.push(token);
            }
        }
        let Some(&agreed) = tokens.first() else {
            return Err(ApiError::unauthorized());
        };
        if tokens.iter().any(|&t| t != agreed) {
            return Err(ApiError::unauthorized());
        }
        self.store
            .authenticate_with_ip(agreed, crate::request_source::current_ip())
            .await
            .map_err(ApiError::from_store)
    }

    pub async fn authorize_api_headers_with_permission(
        &self,
        headers: &HeaderMap,
        dashboard_permission: niu_storage::AdminPermission,
    ) -> Result<niu_storage::Principal, ApiError> {
        let niu_keys = headers.get_all("x-niu-api-key").iter().collect::<Vec<_>>();
        let key_ids = headers.get_all("x-niu-key-id").iter().collect::<Vec<_>>();
        let workspace_ids = headers
            .get_all("x-niu-workspace-id")
            .iter()
            .collect::<Vec<_>>();
        if niu_keys.len() > 1 || key_ids.len() > 1 || workspace_ids.len() > 1 {
            return Err(ApiError::unauthorized());
        }
        let explicit_header_kinds = usize::from(!niu_keys.is_empty())
            + usize::from(!key_ids.is_empty())
            + usize::from(!workspace_ids.is_empty());
        if explicit_header_kinds > 1 {
            return Err(ApiError::invalid_request(
                "Supply at most one of X-Niu-Api-Key, X-Niu-Key-Id, or X-Niu-Workspace-Id.",
            ));
        }
        if let Some(value) = niu_keys.first() {
            let token = value.to_str().map_err(|_| ApiError::unauthorized())?;
            if token.is_empty() || token.trim() != token {
                return Err(ApiError::unauthorized());
            }
            return self
                .store
                .authenticate_with_ip(token, crate::request_source::current_ip())
                .await
                .map_err(ApiError::from_store);
        }
        if let Some(value) = key_ids.first() {
            let raw = value.to_str().map_err(|_| ApiError::unauthorized())?.trim();
            let key_id = uuid::Uuid::parse_str(raw)
                .map_err(|_| ApiError::invalid_request("Invalid X-Niu-Key-Id header"))?;
            let authorization = self
                .authorize_admin_headers(headers, dashboard_permission)
                .await?;
            let (principal, ip_allowed) = self
                .store
                .dashboard_key_by_id_with_ip(key_id, crate::request_source::current_ip())
                .await
                .map_err(ApiError::from_store)?;
            if !authorization.permits_project(principal.scope()) {
                return Err(ApiError::forbidden());
            }
            if !ip_allowed {
                return Err(ApiError::from_store(niu_storage::StoreError::KeyIpDenied));
            }
            return Ok(principal);
        }
        if let Some(value) = workspace_ids.first() {
            let raw = value.to_str().map_err(|_| ApiError::unauthorized())?.trim();
            let workspace_id = uuid::Uuid::parse_str(raw)
                .map_err(|_| ApiError::invalid_request("Invalid X-Niu-Workspace-Id header"))?;
            let authorization = self
                .authorize_admin_headers(headers, dashboard_permission)
                .await?;
            let scope = self
                .store
                .workspace_scope_by_id(workspace_id)
                .await
                .map_err(ApiError::from_store)?
                .ok_or_else(ApiError::forbidden)?;
            if !authorization.permits_project(scope) {
                return Err(ApiError::forbidden());
            }
            let session_auth = match authorization {
                AdminAuthorization::Installation => niu_storage::SessionInvocationAuth {
                    operator_id: None,
                    session_id: None,
                    actor_label: "installation".to_owned(),
                },
                AdminAuthorization::Operator(op) => niu_storage::SessionInvocationAuth {
                    operator_id: Some(op.id),
                    session_id: Some(op.session_id),
                    actor_label: format!("operator:{}", op.id),
                },
            };
            return Ok(niu_storage::Principal::for_workspace_session(
                scope,
                session_auth,
            ));
        }
        self.authorize_api(
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|h| h.to_str().ok()),
        )
        .await
    }

    /// Resolve a selected workspace key through existing session/role checks.
    /// Dashboard callers never receive the key secret. Dispatch still revalidates
    /// the selected key and policy in its transaction.
    pub(crate) async fn authorize_dashboard_key(
        &self,
        headers: &HeaderMap,
        scope: niu_storage::TenantScope,
        key: uuid::Uuid,
        permission: niu_storage::AdminPermission,
    ) -> Result<niu_storage::Principal, ApiError> {
        let authorization = self.authorize_admin_headers(headers, permission).await?;
        if !authorization.permits_project(scope) {
            return Err(ApiError::forbidden());
        }
        self.store
            .dashboard_key_with_ip(scope, key, crate::request_source::current_ip())
            .await
            .map_err(ApiError::from_store)
    }

    #[allow(dead_code)]
    pub(crate) async fn authorize_key_source(
        &self,
        principal: niu_storage::Principal,
    ) -> Result<niu_storage::Principal, ApiError> {
        self.store
            .check_key_ip(
                principal.scope(),
                principal.key_id(),
                crate::request_source::current_ip(),
            )
            .await
            .map_err(ApiError::from_store)?;
        Ok(principal)
    }

    pub async fn authorize_admin(
        &self,
        header: Option<&str>,
        permission: niu_storage::AdminPermission,
    ) -> Result<AdminAuthorization, ApiError> {
        if self.admin_tokens.matches(header) {
            return Ok(AdminAuthorization::Installation);
        }
        let token = header
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(ApiError::unauthorized)?;
        let operator = self
            .store
            .authenticate_operator(token)
            .await
            .map_err(ApiError::from_store)?;
        if operator.role.permits(permission) {
            Ok(AdminAuthorization::Operator(operator))
        } else {
            Err(ApiError::forbidden())
        }
    }

    /// Platform grants are independent of the member's customer role. This
    /// authenticates a session without granting any additional tenant access.
    pub(crate) async fn authorize_platform_headers(
        &self,
        headers: &HeaderMap,
    ) -> Result<AdminAuthorization, ApiError> {
        let authorization = self
            .authorize_admin_headers(headers, niu_storage::AdminPermission::Read)
            .await?;
        if authorization.can_manage_platform() {
            Ok(authorization)
        } else {
            Err(ApiError::forbidden())
        }
    }

    pub(crate) async fn authorize_admin_headers(
        &self,
        headers: &HeaderMap,
        permission: niu_storage::AdminPermission,
    ) -> Result<AdminAuthorization, ApiError> {
        if headers.get_all("authorization").iter().count() > 1 {
            return Err(ApiError::unauthorized());
        }
        let browser_marker = headers.get("authorization").and_then(|v| v.to_str().ok())
            == Some("Bearer niu-browser-member-session");
        if (!headers.contains_key("authorization") || browser_marker)
            && let Some(runtime) = self.password_auth.as_deref()
            && let Some(token) = crate::admin::passwords::member_cookie(headers, runtime)?
        {
            let runtime = self
                .password_auth
                .as_deref()
                .ok_or_else(ApiError::unauthorized)?;
            runtime.check_cookie_request(headers)?;
            // Never compare a browser cookie against installation credentials.
            let member = self
                .store
                .authenticate_operator(&token)
                .await
                .map_err(ApiError::from_store)?;
            return if member.role.permits(permission) {
                Ok(AdminAuthorization::Operator(member))
            } else {
                Err(ApiError::forbidden())
            };
        }
        if browser_marker {
            return Err(ApiError::unauthorized());
        }
        self.authorize_admin(
            headers.get("authorization").and_then(|h| h.to_str().ok()),
            permission,
        )
        .await
    }

    pub(crate) fn development_member_enabled(&self) -> bool {
        self.password_auth
            .as_deref()
            .is_some_and(|runtime| runtime.is_local())
    }
}

pub(crate) struct InferenceRequestGuard(Arc<AtomicUsize>);

impl Drop for InferenceRequestGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug)]
pub enum AdminAuthorization {
    /// Installation credentials may administer all tenants and provision the
    /// first workspace-scoped operators.
    Installation,
    /// Durable operator sessions are limited to their configured tenant scope.
    Operator(niu_storage::OperatorPrincipal),
}

impl AdminAuthorization {
    pub fn is_installation(self) -> bool {
        matches!(self, Self::Installation)
    }

    pub fn can_manage_platform(self) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(member) => member.platform_admin,
        }
    }

    pub fn can_manage_administrators(self) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(member) => member.root_admin && member.platform_admin,
        }
    }

    pub fn permits_organization(self, organization_id: uuid::Uuid) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(operator) => operator.scope.organization_id == organization_id,
        }
    }

    /// Shared company funds require organization-wide financial access.
    pub fn permits_billing_account(self, organization_id: uuid::Uuid) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(operator) => {
                operator.scope.organization_id == organization_id
                    && operator.scope.project_id.is_none()
                    && matches!(
                        operator.role,
                        niu_storage::OperatorRole::Owner | niu_storage::OperatorRole::Admin
                    )
            }
        }
    }

    pub fn permits_project(self, scope: niu_storage::TenantScope) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(operator) => operator.scope.permits_project(scope),
        }
    }

    pub fn permits_project_creation(self, organization_id: uuid::Uuid) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(operator) => {
                operator.scope.organization_id == organization_id
                    && operator.scope.project_id.is_none()
            }
        }
    }

    pub fn permits_operator_scope(self, scope: niu_storage::OperatorScope) -> bool {
        match self {
            Self::Installation => true,
            Self::Operator(operator) => {
                operator.role == niu_storage::OperatorRole::Owner
                    && operator.scope.organization_id == scope.organization_id
                    && operator
                        .scope
                        .project_id
                        .is_none_or(|project_id| scope.project_id == Some(project_id))
            }
        }
    }
}

pub struct TokenSet(Vec<[u8; 32]>);

impl TokenSet {
    pub(crate) fn parse(name: &str, tokens: String) -> Result<Self, Box<dyn std::error::Error>> {
        let tokens: Vec<_> = tokens
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .collect();
        if tokens.is_empty() {
            return Err(format!("{name} must contain at least one high-entropy token").into());
        }
        if tokens.iter().any(|token| token.starts_with("replace-")) {
            return Err(format!("replace placeholder values in {name} before startup").into());
        }
        if tokens.iter().any(|token| token.len() < 32) {
            return Err(format!("each token in {name} must be at least 32 bytes").into());
        }
        Ok(Self(tokens.iter().map(|token| hash(token)).collect()))
    }

    pub fn matches(&self, header: Option<&str>) -> bool {
        let Some(token) = header
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|token| !token.is_empty())
        else {
            return false;
        };
        let candidate = hash(token);
        self.0.iter().fold(0_u8, |matched, expected| {
            matched | expected.ct_eq(&candidate).unwrap_u8()
        }) != 0
    }
}

fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::{AdminAuthorization, TokenSet};
    use niu_storage::{
        AdminPermission, OperatorPrincipal, OperatorRole, OperatorScope, TenantScope,
    };
    use uuid::Uuid;

    #[test]
    fn bearer_auth_requires_a_configured_full_token() {
        let tokens = TokenSet(vec![super::hash("niu-test-key-with-enough-entropy-0001")]);

        assert!(tokens.matches(Some("Bearer niu-test-key-with-enough-entropy-0001")));
        assert!(!tokens.matches(Some("Bearer niu-test-key-with-enough-entropy-0002")));
        assert!(!tokens.matches(Some("niu-test-key-with-enough-entropy-0001")));
        assert!(!tokens.matches(None));
    }

    #[test]
    fn placeholder_tokens_cannot_be_used_at_startup() {
        assert!(
            TokenSet::parse(
                "NIU_API_KEYS",
                "replace-with-a-random-32-byte-or-longer-client-token".into()
            )
            .is_err()
        );
    }

    #[test]
    fn operator_roles_grant_only_their_declared_admin_permissions() {
        for role in [
            OperatorRole::Owner,
            OperatorRole::Admin,
            OperatorRole::Viewer,
        ] {
            assert!(role.permits(AdminPermission::Read));
        }
        for role in [OperatorRole::Owner, OperatorRole::Admin] {
            assert!(role.permits(AdminPermission::Write));
        }
        assert!(!OperatorRole::Viewer.permits(AdminPermission::Write));
        assert!(OperatorRole::Owner.permits(AdminPermission::ManageOperators));
        assert!(!OperatorRole::Admin.permits(AdminPermission::ManageOperators));
        assert!(!OperatorRole::Viewer.permits(AdminPermission::ManageOperators));
    }

    #[test]
    fn installation_authorization_covers_any_tenant_and_bootstrap_action() {
        let authorization = AdminAuthorization::Installation;
        let organization_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();

        assert!(authorization.permits_organization(organization_id));
        assert!(authorization.permits_project(TenantScope {
            organization_id,
            project_id,
        }));
        assert!(authorization.permits_project_creation(organization_id));
        assert!(authorization.permits_operator_scope(OperatorScope {
            organization_id,
            project_id: Some(project_id),
        }));
    }

    #[test]
    fn organization_owner_is_limited_to_its_organization() {
        let organization_id = Uuid::new_v4();
        let other_organization_id = Uuid::new_v4();
        let authorization = operator_authorization(organization_id, None, OperatorRole::Owner);

        assert!(authorization.permits_organization(organization_id));
        assert!(!authorization.permits_organization(other_organization_id));
        assert!(authorization.permits_project(TenantScope {
            organization_id,
            project_id: Uuid::new_v4(),
        }));
        assert!(authorization.permits_project_creation(organization_id));
        assert!(!authorization.permits_project_creation(other_organization_id));
        assert!(authorization.permits_operator_scope(OperatorScope {
            organization_id,
            project_id: Some(Uuid::new_v4()),
        }));
        assert!(!authorization.permits_operator_scope(OperatorScope {
            organization_id: other_organization_id,
            project_id: None,
        }));
    }

    #[test]
    fn project_owner_cannot_expand_operator_or_project_scope() {
        let organization_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let authorization =
            operator_authorization(organization_id, Some(project_id), OperatorRole::Owner);

        assert!(authorization.permits_organization(organization_id));
        assert!(!authorization.permits_project_creation(organization_id));
        assert!(authorization.permits_project(TenantScope {
            organization_id,
            project_id,
        }));
        assert!(!authorization.permits_project(TenantScope {
            organization_id,
            project_id: Uuid::new_v4(),
        }));
        assert!(authorization.permits_operator_scope(OperatorScope {
            organization_id,
            project_id: Some(project_id),
        }));
        assert!(!authorization.permits_operator_scope(OperatorScope {
            organization_id,
            project_id: None,
        }));
    }

    #[test]
    fn non_owner_roles_cannot_manage_operator_credentials() {
        let organization_id = Uuid::new_v4();
        for role in [OperatorRole::Admin, OperatorRole::Viewer] {
            let authorization = operator_authorization(organization_id, None, role);
            assert!(!authorization.permits_operator_scope(OperatorScope {
                organization_id,
                project_id: None,
            }));
        }
    }

    #[test]
    fn platform_administration_does_not_expand_customer_scope() {
        let organization_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let mut authorization =
            operator_authorization(organization_id, Some(project_id), OperatorRole::Owner);
        assert!(!authorization.can_manage_platform());
        let AdminAuthorization::Operator(ref mut member) = authorization else {
            unreachable!();
        };
        member.platform_admin = true;
        assert!(authorization.can_manage_platform());
        assert!(!authorization.is_installation());
        assert!(authorization.permits_project(TenantScope {
            organization_id,
            project_id
        }));
        assert!(!authorization.permits_organization(Uuid::new_v4()));
        assert!(!authorization.permits_project(TenantScope {
            organization_id,
            project_id: Uuid::new_v4(),
        }));
        assert!(!authorization.permits_project_creation(organization_id));
        assert!(AdminAuthorization::Installation.can_manage_platform());
    }

    #[test]
    fn demo_account_requires_loopback_bind() {
        assert!(
            super::require_demo_account_loopback_bind(Some("127.0.0.1:2555"), None, None).is_ok()
        );
        assert!(super::require_demo_account_loopback_bind(Some("[::1]:2555"), None, None).is_ok());
        assert!(
            super::require_demo_account_loopback_bind(None, Some("10000"), Some("https://niu.io"))
                .is_ok()
        );
        assert!(super::require_demo_account_loopback_bind(None, Some("2555"), None).is_err());
        assert!(
            super::require_demo_account_loopback_bind(
                Some("0.0.0.0:2555"),
                None,
                Some("http://niu.io")
            )
            .is_err()
        );
    }

    #[test]
    fn demo_account_requires_explicit_password() {
        assert!(super::resolve_demo_account_password(None).is_err());
        assert!(super::resolve_demo_account_password(Some("")).is_err());
        assert!(super::resolve_demo_account_password(Some("   ")).is_err());
        assert!(super::resolve_demo_account_password(Some("Hello123")).is_err());
        assert!(super::resolve_demo_account_password(Some("hello123")).is_err());
        assert_eq!(
            super::resolve_demo_account_password(Some("explicit-demo-password-15chars")).unwrap(),
            "explicit-demo-password-15chars"
        );
    }

    fn operator_authorization(
        organization_id: Uuid,
        project_id: Option<Uuid>,
        role: OperatorRole,
    ) -> AdminAuthorization {
        AdminAuthorization::Operator(OperatorPrincipal {
            session_id: Uuid::new_v4(),
            id: Uuid::new_v4(),
            platform_admin: false,
            root_admin: false,
            role,
            scope: OperatorScope {
                organization_id,
                project_id,
            },
        })
    }
}

#[cfg(test)]
mod operating_mode_tests {
    use super::OperatingMode;
    #[test]
    fn unifies_default_internal_and_resale_env_values() {
        assert_eq!(OperatingMode::parse(None).unwrap(), OperatingMode::Resale);
        assert_eq!(
            OperatingMode::parse(Some("")).unwrap(),
            OperatingMode::Resale
        );
        assert_eq!(
            OperatingMode::parse(Some("internal")).unwrap(),
            OperatingMode::Resale
        );
        assert_eq!(
            OperatingMode::parse(Some("resale")).unwrap(),
            OperatingMode::Resale
        );
        assert!(OperatingMode::parse(Some("true")).is_err());
    }
}
