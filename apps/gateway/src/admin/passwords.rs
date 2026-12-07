//! Password exchange for existing scoped member sessions. No installation
//! identity is created or granted through this public authentication route.
use super::{audit_actor, authorize_operator_management};
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use niu_storage::{PasswordWorkError, PasswordWorkers};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) struct Runtime {
    origin: String,
    workers: PasswordWorkers,
    unknown_identity_permits: std::sync::Arc<tokio::sync::Semaphore>,
    dummy_hash: String,
    local_development: bool,
    demo_login: Option<LoginInput>,
}

impl Runtime {
    pub(crate) async fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        match std::env::var("NIU_AUTH_PUBLIC_ORIGIN") {
            Ok(origin) => Self::from_setting(&origin).await,
            Err(std::env::VarError::NotPresent) => Ok(None),
            Err(_) => Err("NIU_AUTH_PUBLIC_ORIGIN is invalid".into()),
        }
    }

    pub(crate) async fn from_setting(
        origin: &str,
    ) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        if origin.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self::new(origin).await?))
    }

    pub(crate) async fn new(origin: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let url = url::Url::parse(origin)
            .map_err(|_| "NIU_AUTH_PUBLIC_ORIGIN must be an HTTPS origin")?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("NIU_AUTH_PUBLIC_ORIGIN must be an HTTPS origin without credentials, path, query or fragment".into());
        }
        let workers = PasswordWorkers::new(4)?;
        let dummy_hash = workers.hash(Uuid::new_v4().to_string()).await?;
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            workers,
            unknown_identity_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
            dummy_hash,
            local_development: false,
            demo_login: None,
        })
    }

    /// Explicit loopback development only; production still requires HTTPS.
    pub(crate) async fn local(origin: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let url = url::Url::parse(origin)?;
        if url.scheme() != "http"
            || !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Development member origin must be a loopback HTTP origin".into());
        }
        let workers = PasswordWorkers::new(4)?;
        let dummy_hash = workers.hash(Uuid::new_v4().to_string()).await?;
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            workers,
            unknown_identity_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
            dummy_hash,
            local_development: true,
            demo_login: None,
        })
    }

    pub(crate) fn configure_demo_from_env(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let email = std::env::var("NIU_DEMO_LOGIN_EMAIL");
        let password = std::env::var("NIU_DEMO_LOGIN_PASSWORD");
        match (email, password) {
            (Err(std::env::VarError::NotPresent), Err(std::env::VarError::NotPresent)) => {}
            (Ok(email), Ok(password))
                if !email.trim().is_empty()
                    && email.len() <= 254
                    && !password.is_empty()
                    && password.len() <= 1024 =>
            {
                self.demo_login = Some(LoginInput { email, password });
            }
            _ => return Err(
                "Set both NIU_DEMO_LOGIN_EMAIL and NIU_DEMO_LOGIN_PASSWORD to enable demo sign-in"
                    .into(),
            ),
        }
        Ok(())
    }

    pub(crate) fn is_local(&self) -> bool {
        self.local_development
    }

    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }

    pub(crate) async fn provision_local_account(
        &self,
        store: &niu_storage::Store,
        email: &str,
        password: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let hash = self
            .workers
            .hash_development_seed(password.to_owned())
            .await?;
        store.provision_development_member(email, &hash).await?;
        Ok(())
    }

    fn cookie_name(&self) -> &'static str {
        if self.local_development {
            "niu_dev_member_session"
        } else {
            MEMBER_COOKIE
        }
    }
    pub(super) fn cookie_header(&self, token: &str, max_age: u32) -> Result<HeaderValue, ApiError> {
        if token.len() > 256
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ApiError::storage_unavailable());
        }
        let secure = if self.local_development {
            ""
        } else {
            "; Secure"
        };
        HeaderValue::from_str(&format!(
            "{}={token}; Path=/{secure}; HttpOnly; SameSite=Lax; Max-Age={max_age}",
            self.cookie_name()
        ))
        .map_err(|_| ApiError::storage_unavailable())
    }

    pub(crate) fn check_origin(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        let mut origins = headers.get_all("origin").iter();
        if let Some(origin) = origins.next() {
            if origins.next().is_some() {
                return Err(ApiError::forbidden());
            }
            let origin = origin.to_str().map_err(|_| ApiError::forbidden())?;
            if origin != self.origin {
                // Support localhost and 127.0.0.1 on the same development port,
                // while still requiring the browser's exact request host.
                let candidate = url::Url::parse(origin).map_err(|_| ApiError::forbidden())?;
                let configured =
                    url::Url::parse(&self.origin).map_err(|_| ApiError::forbidden())?;
                let host = headers.get("host").and_then(|value| value.to_str().ok());
                if !self.local_development
                    || candidate.scheme() != "http"
                    || !matches!(
                        candidate.host_str(),
                        Some("localhost" | "127.0.0.1" | "[::1]")
                    )
                    || candidate.port_or_known_default() != configured.port_or_known_default()
                    || candidate.origin().ascii_serialization() != origin
                    || host.map(|host| format!("http://{host}")).as_deref() != Some(origin)
                {
                    return Err(ApiError::forbidden());
                }
            }
        }
        Ok(())
    }
}

pub(crate) const MEMBER_COOKIE: &str = "__Host-niu_member_session";

pub(crate) fn member_cookie(
    headers: &HeaderMap,
    runtime: &Runtime,
) -> Result<Option<String>, ApiError> {
    let mut found = None;
    for header in headers.get_all("cookie") {
        let value = header.to_str().map_err(|_| ApiError::unauthorized())?;
        for item in value.split(';') {
            let Some((name, value)) = item.trim().split_once('=') else {
                continue;
            };
            if name != runtime.cookie_name() {
                continue;
            }
            if found.is_some()
                || value.is_empty()
                || value.len() > 256
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(ApiError::unauthorized());
            }
            found = Some(value.to_owned());
        }
    }
    Ok(found)
}

impl Runtime {
    /// Browser cookies are accepted only with a matching Origin or browser-owned
    /// same-origin Fetch Metadata. A cross-site header never overrides Origin.
    pub(crate) fn check_cookie_request(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        self.check_origin(headers)?;
        let mut sites = headers.get_all("sec-fetch-site").iter();
        let site = sites.next();
        if sites.next().is_some()
            || site.is_some_and(|value| value.to_str().ok() != Some("same-origin"))
            || (site.is_none() && !headers.contains_key("origin"))
        {
            return Err(ApiError::forbidden());
        }
        Ok(())
    }
    pub(crate) fn require_origin(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        if !headers.contains_key("origin") {
            return Err(ApiError::forbidden());
        }
        self.check_cookie_request(headers)
    }

    pub(super) async fn hash_password_bounded(&self, password: String) -> Result<String, ApiError> {
        let _permit = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            self.unknown_identity_permits.clone().acquire_owned(),
        )
        .await
        .map_err(|_| ApiError::registration_rate_limited())?
        .map_err(|_| ApiError::storage_unavailable())?;
        self.workers.hash(password).await.map_err(worker_error)
    }

    pub(super) async fn verify_operator_password(
        &self,
        store: &niu_storage::Store,
        operator_id: Uuid,
        current_password: &str,
        rate_limit_prefix: &str,
    ) -> Result<(), ApiError> {
        if current_password.is_empty() || current_password.len() > 1024 {
            return Err(ApiError::password_confirmation_failed());
        }
        let (_email, credential) = store
            .member_password_change_credential(operator_id)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(ApiError::password_confirmation_failed)?;
        if !store
            .admit_member_password_login(&format!("{rate_limit_prefix}:{operator_id}@niu.internal"))
            .await
            .map_err(ApiError::from_store)?
        {
            return Err(ApiError::sign_in_limited());
        }
        self.workers
            .verify(credential, current_password.to_owned())
            .await
            .map_err(worker_error)?
            .ok_or_else(ApiError::password_confirmation_failed)?;
        Ok(())
    }
}

pub async fn browser_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<LoginInput>, JsonRejection>,
) -> Result<Response, ApiError> {
    runtime(&state)?.require_origin(&headers)?;
    let Json(value) = login(State(state.clone()), headers, input).await?;
    let token = value["token"]
        .as_str()
        .ok_or_else(ApiError::storage_unavailable)?;
    let cookie = runtime(&state)?.cookie_header(token, 28800)?;
    let mut response = Json(json!({"session":value["session"]})).into_response();
    response.headers_mut().insert("set-cookie", cookie);
    Ok(response)
}

/// # OpenAPI
/// ```openapi
/// {
///   "path": "/api/v1/auth/browser/demo",
///   "method": "post",
///   "operation": {
///     "operationId": "createDemoBrowserSession",
///     "tags": ["Authentication"],
///     "summary": "Sign in to the configured shared demo account",
///     "description": "Available only when NIU_DEMO_LOGIN_EMAIL and NIU_DEMO_LOGIN_PASSWORD are explicitly configured. Requires the configured browser Origin. Verifies the existing account password with ordinary sign-in admission and revocation checks, then issues an HttpOnly browser session cookie. Credentials are never returned. Existing account permissions apply; no account is provisioned. Disabled demo sign-in returns 404. Responses are not cached.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {"description": "Browser session established."},
///       "401": {"description": "Demo credentials unavailable or revoked."},
///       "403": {"description": "Browser origin rejected."},
///       "404": {"description": "Demo sign-in disabled."},
///       "429": {"description": "Sign-in admission limit reached."}
///     }
///   }
/// }
/// ```
/// Explicitly configured shared demo account; uses the ordinary password
/// verification, admission limits, revocation checks and HttpOnly session cookie.
pub async fn browser_demo_login(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let auth = runtime(&state)?;
    auth.require_origin(&headers)?;
    let demo = auth.demo_login.as_ref().ok_or_else(ApiError::not_found)?;
    let input = LoginInput {
        email: demo.email.clone(),
        password: demo.password.clone(),
    };
    browser_login(State(state), headers, Ok(Json(input))).await
}

pub async fn browser_logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    runtime(&state)?.require_origin(&headers)?;
    let token = member_cookie(&headers, runtime(&state)?)?.ok_or_else(ApiError::unauthorized)?;
    match state.store.revoke_current_member_session(&token).await {
        Ok(()) | Err(niu_storage::StoreError::Unauthorized) => {}
        Err(error) => return Err(ApiError::from_store(error)),
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert("set-cookie", runtime(&state)?.cookie_header("", 0)?);
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginInput {
    email: String,
    password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordInput {
    email: String,
    password: String,
    expected_revision: Option<i64>,
}

pub(super) fn worker_error(error: PasswordWorkError) -> ApiError {
    match error {
        PasswordWorkError::Capacity => ApiError::sign_in_limited(),
        PasswordWorkError::Credential(niu_storage::passwords::PasswordError::InvalidPassword) => {
            ApiError::invalid_request(
                "Password must contain at least 8 characters and at most 1024 bytes",
            )
        }
        _ => ApiError::storage_unavailable(),
    }
}

pub(crate) async fn hash_member_password_for_admin(
    state: &AppState,
    headers: &HeaderMap,
    password: String,
) -> Result<String, ApiError> {
    if password.len() > 1024
        || password.chars().count() < niu_storage::passwords::MIN_PASSWORD_CHARACTERS
    {
        return Err(ApiError::invalid_request(
            "Password must contain at least 8 characters and at most 1024 bytes",
        ));
    }
    if let Some(rt) = state.password_auth.as_deref() {
        rt.check_origin(headers)?;
        rt.workers.hash(password).await.map_err(worker_error)
    } else {
        tokio::task::spawn_blocking(move || niu_storage::passwords::hash_password(&password))
            .await
            .map_err(|_| ApiError::storage_unavailable())?
            .map_err(|err| match err {
                niu_storage::passwords::PasswordError::InvalidPassword => {
                    ApiError::invalid_request(
                        "Password must contain at least 8 characters and at most 1024 bytes",
                    )
                }
                niu_storage::passwords::PasswordError::Unavailable => {
                    ApiError::storage_unavailable()
                }
            })
    }
}

pub(super) fn runtime(state: &AppState) -> Result<&Runtime, ApiError> {
    state.password_auth.as_deref().ok_or_else(|| {
        ApiError::unsupported_message(
            "Ask the installation administrator to set NIU_AUTH_PUBLIC_ORIGIN to the trusted HTTPS origin for browser authentication",
        )
    })
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<LoginInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let runtime = runtime(&state)?;
    runtime.check_origin(&headers)?;
    let Json(input) = input.map_err(|_| ApiError::invalid_request("Invalid sign-in request"))?;
    if input.email.len() > 254
        || input.password.len() > 1024
        || !niu_storage::is_valid_email_address(&input.email)
    {
        return Err(ApiError::invalid_request("Invalid sign-in request"));
    }
    let client_ip = crate::request_source::current_ip().map(|ip| ip.to_string());
    if !state
        .store
        .admit_member_password_login_with_ip(&input.email, client_ip.as_deref())
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::sign_in_limited());
    }
    let credential = state
        .store
        .member_password_credential(&input.email)
        .await
        .map_err(ApiError::from_store)?;
    let pending_approval = if let Some(credential) = credential {
        let verified = runtime
            .workers
            .verify(credential, input.password)
            .await
            .map_err(worker_error)?;
        let Some(verified) = verified else {
            return Err(ApiError::sign_in_failed());
        };
        let issued = state
            .store
            .issue_password_login_session(verified)
            .await
            .map_err(|error| {
                if matches!(error, niu_storage::StoreError::Unauthorized) {
                    ApiError::sign_in_failed()
                } else {
                    ApiError::from_store(error)
                }
            })?;
        return Ok(Json(json!({"token":issued.token,"session":issued.session})));
    } else {
        let pending_hash = state
            .store
            .pending_registration_password_hash(&input.email)
            .await
            .map_err(ApiError::from_store)?;
        let _unknown_permit = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            runtime.unknown_identity_permits.clone().acquire_owned(),
        )
        .await
        .map_err(|_| ApiError::sign_in_limited())?
        .map_err(|_| ApiError::storage_unavailable())?;
        let candidate = pending_hash
            .as_deref()
            .unwrap_or(runtime.dummy_hash.as_str())
            .to_string();
        let matched = runtime
            .workers
            .verify_encoded(candidate, input.password)
            .await
            .map_err(worker_error)?;
        pending_hash.is_some() && matched
    };
    if pending_approval {
        return Err(ApiError::registration_pending_approval());
    }
    Err(ApiError::sign_in_failed())
}

/// Read only non-secret metadata under the same boundary as password reset.
/// A configured credential does not establish that browser sign-in is enabled
/// or that a newly submitted password was saved after an uncertain response.
pub async fn password_configuration(
    State(state): State<AppState>,
    Path(operator): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize_operator_management(&state, &headers, operator).await?;
    let member = state
        .store
        .operator(operator)
        .await
        .map_err(ApiError::from_store)?;
    if member.is_none_or(|member| member.revoked) {
        return Err(ApiError::not_found());
    }
    let saved = state
        .store
        .member_password_configuration(operator)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(match saved {
        Some((email, revision)) => json!({"configured":true,"email":email,"revision":revision}),
        None => json!({"configured":false,"email":null,"revision":null}),
    }))
}

pub async fn set_password(
    State(state): State<AppState>,
    Path(operator): Path<Uuid>,
    headers: HeaderMap,
    input: Result<Json<PasswordInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let authorization = authorize_operator_management(&state, &headers, operator).await?;
    let runtime = runtime(&state)?;
    runtime.check_origin(&headers)?;
    let Json(input) =
        input.map_err(|_| ApiError::invalid_request("Invalid password configuration"))?;
    if input.email.len() > 254 {
        return Err(ApiError::invalid_request("Invalid password configuration"));
    }
    let hash = if runtime.is_local()
        && input.email.trim().eq_ignore_ascii_case("demo@niu.io")
        && input.password == "Hello123"
    {
        runtime
            .workers
            .hash_development_seed(input.password)
            .await
            .map_err(worker_error)?
    } else {
        runtime
            .workers
            .hash(input.password)
            .await
            .map_err(worker_error)?
    };
    let revision = state
        .store
        .set_member_password(
            operator,
            &input.email,
            &hash,
            input.expected_revision,
            audit_actor(authorization),
        )
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({"revision":revision})))
}

/// Member sign-out does not grant installation or member-management privileges.
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    if let Some(runtime) = state.password_auth.as_deref() {
        runtime.check_origin(&headers)?;
    }
    let mut values = headers.get_all("authorization").iter();
    let token = values
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| {
            !token.is_empty()
                && token.len() <= 256
                && !token.bytes().any(|b| b.is_ascii_whitespace())
        });
    if values.next().is_some() {
        return Err(ApiError::unauthorized());
    }
    state
        .store
        .revoke_current_member_session(token.ok_or_else(ApiError::unauthorized)?)
        .await
        .map_err(ApiError::from_store)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Public capability discovery; never disclose configured identities or credentials.
/// ```openapi
/// {
///   "path": "/api/v1/auth/config",
///   "method": "get",
///   "operation": {
///     "operationId": "getMemberAuthenticationConfiguration",
///     "summary": "Discover member sign-in availability",
///     "description": "Public capability discovery only. password_login and browser_token_login advertise the configured password and existing user-token browser sign-in transports. A missing browser_token_login field on an older Gateway does not establish support. This response does not disclose identities, credentials or upstream merchant status, and is not proof of deployed HTTPS/browser acceptance. Response carries Cache-Control: no-store.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Local password sign-in capability.",
///         "headers": {
///           "Cache-Control": {
///             "schema": {
///               "type": "string",
///               "const": "no-store"
///             }
///           }
///         },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "password_login",
///                 "browser_token_login",
///                 "registration_mode"
///               ],
///               "properties": {
///                 "password_login": {
///                   "type": "boolean"
///                 },
///                 "browser_token_login": {
///                   "type": "boolean"
///                 },
///                 "demo_login": {
///                   "type": "boolean"
///                 },
///                 "setup_required": {
///                   "type": "boolean",
///                   "description": "Live deployment state: true when browser password authentication is configured and no active password-enabled platform administrator account exists yet, so initial setup at /setup is required."
///                 },
///                 "registration_mode": {
///                   "type": "string",
///                   "enum": [
///                     "disabled",
///                     "approval_required",
///                     "open"
///                   ],
///                   "description": "Public registration capability: disabled (invite/admin setup only), approval_required (Limited Preview), or open (instant self-serve account creation)."
///                 },
///                 "oauth_providers": {
///                   "type": "array",
///                   "items": { "type": "string", "enum": ["github", "google"] },
///                   "description": "Configured OAuth2 sign-in providers available on this deployment."
///                 }
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub async fn configuration(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let password_login = state.password_auth.is_some();
    let (setup_required, registration_mode) = if password_login {
        let has_admin = state
            .store
            .has_platform_admin_password_account()
            .await
            .map_err(ApiError::from_store)?;
        let registration_mode = state
            .store
            .registration_policy()
            .await
            .map_err(ApiError::from_store)?
            .mode;
        (!has_admin, registration_mode)
    } else {
        (false, niu_storage::RegistrationMode::Disabled)
    };
    let oauth_providers: Vec<&'static str> = if password_login {
        state.oauth.enabled_providers()
    } else {
        Vec::new()
    };
    Ok(Json(json!({
        "password_login": password_login,
        "browser_token_login": password_login,
        "demo_login": state.password_auth.as_ref().is_some_and(|auth| auth.demo_login.is_some()),
        "password_reset_email": password_login && state.email.is_some(),
        "setup_required": setup_required,
        "registration_mode": registration_mode.as_str(),
        "oauth_providers": oauth_providers,
    })))
}

/// ```openapi
/// {
///   "path": "/api/v1/public/config",
///   "method": "get",
///   "operation": {
///     "operationId": "getPublicConfig",
///     "summary": "Read public instance configuration, branding, currency, and sign-in capabilities",
///     "description": "Public safe projection combining authentication capabilities, initial setup state, registration mode, branding defaults, and configured platform currency in a single request. No credentials, actors, or commercial rates are exposed.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Public instance configuration in data.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "password_login",
///                     "browser_token_login",
///                     "demo_login",
///                     "password_reset_email",
///                     "setup_required",
///                     "registration_mode",
///                     "branding",
///                     "currency",
///                     "billing_mode",
///                     "unit"
///                   ],
///                   "properties": {
///                     "password_login": { "type": "boolean" },
///                     "browser_token_login": { "type": "boolean" },
///                     "demo_login": { "type": "boolean" },
///                     "password_reset_email": { "type": "boolean" },
///                     "setup_required": { "type": "boolean" },
///                     "registration_mode": { "type": "string", "enum": ["disabled", "approval_required", "open"] },
///                     "oauth_providers": {
///                       "type": "array",
///                       "items": { "type": "string", "enum": ["github", "google"] }
///                     },
///                     "branding": {
///                       "type": "object",
///                       "required": ["revision", "settings"],
///                       "properties": {
///                         "revision": { "type": "string" },
///                         "settings": { "$ref": "#/components/schemas/BrandingSettings" }
///                       }
///                     },
///                     "currency": { "type": ["string", "null"] },
///                     "billing_mode": { "type": "string" },
///                     "unit": { "type": ["object", "null"] }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Durable storage unavailable."
///       }
///     }
///   }
/// }
/// ```
pub async fn public_config(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let password_login = state.password_auth.is_some();
    let (setup_required, registration_mode) = if password_login {
        let has_admin = state
            .store
            .has_platform_admin_password_account()
            .await
            .map_err(ApiError::from_store)?;
        let registration_mode = state
            .store
            .registration_policy()
            .await
            .map_err(ApiError::from_store)?
            .mode;
        (!has_admin, registration_mode)
    } else {
        (false, niu_storage::RegistrationMode::Disabled)
    };
    let (branding_revision, branding_settings) = state
        .store
        .branding_configuration_snapshot()
        .await
        .map_err(ApiError::from_store)?;
    let (currency, billing_mode, unit) = state
        .store
        .platform_billing_summary()
        .await
        .map_err(ApiError::from_store)?;
    let oauth_providers: Vec<&'static str> = if password_login {
        state.oauth.enabled_providers()
    } else {
        Vec::new()
    };
    Ok(Json(json!({
        "data": {
            "password_login": password_login,
            "browser_token_login": password_login,
            "demo_login": state.password_auth.as_ref().is_some_and(|auth| auth.demo_login.is_some()),
            "password_reset_email": password_login && state.email.is_some(),
            "setup_required": setup_required,
            "registration_mode": registration_mode.as_str(),
            "oauth_providers": oauth_providers,
            "branding": {
                "revision": branding_revision.to_string(),
                "settings": branding_settings.as_ref(),
            },
            "currency": currency,
            "billing_mode": billing_mode,
            "unit": unit,
        }
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallationSetupInput {
    email: String,
    password: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    currency: Option<String>,
}

/// # OpenAPI
/// ```openapi
/// {
///   "path": "/api/v1/setup",
///   "method": "post",
///   "operation": {
///     "operationId": "completeSetup",
///     "tags": ["Authentication"],
///     "summary": "Create the first platform administrator account during initial setup",
///     "description": "One-time first-run bootstrap for a blank deployment where password authentication is configured and no active password-enabled platform administrator exists yet. Checks initialization state first and immediately returns 409 Conflict once initialized. Authenticates the deployment's NIU_ADMIN_TOKENS credential via Authorization: Bearer. Initializes the installation currency (defaulting to USD when omitted), grants the initial organization unlimited credit for self-use, creates the first owner account with platform administration enabled in the default workspace, establishes an eight-hour HttpOnly browser cookie when called from the trusted browser Origin, and also supports headless CLI/automation callers without an Origin header. Responses are not cached.",
///     "security": [{"bearerAuth": []}],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": ["email", "password"],
///             "additionalProperties": false,
///             "properties": {
///               "name": {
///                 "type": "string",
///                 "maxLength": 100,
///                 "description": "Optional display name for the initial platform administrator."
///               },
///               "email": {
///                 "type": "string",
///                 "format": "email"
///               },
///               "password": {
///                 "type": "string",
///                 "minLength": 8,
///                 "description": "Account password (at least 8 characters and at most 1024 bytes)."
///               },
///               "currency": {
///                 "type": "string",
///                 "pattern": "^[A-Z]{3}$",
///                 "description": "Optional three-letter ISO 4217 billing currency (defaults to USD when omitted)."
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Initial platform administrator created and browser session established.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": ["session"],
///                   "properties": {
///                     "session": {
///                       "type": "object",
///                       "required": ["id", "operator_id", "expires_at_unix", "revoked"],
///                       "properties": {
///                         "id": { "type": "string", "format": "uuid" },
///                         "operator_id": { "type": "string", "format": "uuid" },
///                         "expires_at_unix": { "type": "integer", "format": "int64" },
///                         "revoked": { "type": "boolean" }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {"description": "Invalid email, display name, or password policy violation."},
///       "401": {"description": "Configured NIU_ADMIN_TOKENS Bearer credential did not match."},
///       "403": {"description": "Cross-origin browser request rejected."},
///       "409": {"description": "Initial administrator setup has already been completed or the email is already in use."},
///       "429": {"description": "Setup admission limit reached."},
///       "501": {"description": "Password authentication is not configured."}
///     }
///   }
/// }
/// ```
pub async fn complete_installation_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<InstallationSetupInput>, JsonRejection>,
) -> Result<Response, ApiError> {
    let auth = runtime(&state)?;
    auth.check_origin(&headers)?;
    let client_ip = crate::request_source::current_ip().map(|ip| ip.to_string());
    if !state
        .store
        .admit_member_password_login_with_ip("installation-setup@niu.local", client_ip.as_deref())
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::sign_in_limited());
    }
    // Check initialization state BEFORE verifying NIU_ADMIN_TOKENS so completed
    // deployments never act as a token-validation oracle.
    if state
        .store
        .has_platform_admin_password_account()
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::installation_already_initialized());
    }
    let auth_header = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::trim);
    if !state.admin_tokens.matches(auth_header) {
        return Err(ApiError::invalid_installation_token());
    }
    let Json(input) =
        input.map_err(|_| ApiError::invalid_request("Invalid installation setup request"))?;
    if input.email.len() > 254 || !niu_storage::is_valid_email_address(&input.email) {
        return Err(ApiError::invalid_request("Enter a valid email address"));
    }
    if let Some(name) = input.name.as_deref().map(str::trim)
        && (name.chars().count() > 100 || name.chars().any(char::is_control))
    {
        return Err(ApiError::invalid_request(
            "Display name must be at most 100 characters without control characters",
        ));
    }
    let hash = auth.hash_password_bounded(input.password).await?;
    let issued = state
        .store
        .complete_initial_installation_with_currency(
            &input.email,
            input.name.as_deref(),
            &hash,
            input.currency.as_deref(),
        )
        .await
        .map_err(|error| match error {
            niu_storage::StoreError::Conflict => ApiError::installation_already_initialized(),
            niu_storage::StoreError::RegistrationEmailExists => {
                ApiError::registration_email_exists()
            }
            niu_storage::StoreError::InvalidOperator => {
                ApiError::invalid_request("Invalid installation setup request")
            }
            other => ApiError::from_store(other),
        })?;
    let mut response = (
        StatusCode::CREATED,
        Json(json!({ "data": { "session": issued.session } })),
    )
        .into_response();
    if headers.contains_key("origin") {
        let cookie = auth.cookie_header(&issued.token, 28800)?;
        response.headers_mut().insert("set-cookie", cookie);
    }
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordInput {
    current_password: String,
    password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<ChangePasswordInput>, JsonRejection>,
) -> Result<Response, ApiError> {
    let runtime = runtime(&state)?;
    let authorization = state
        .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let crate::state::AdminAuthorization::Operator(member) = authorization else {
        return Err(ApiError::forbidden());
    };
    let browser = !headers.contains_key("authorization")
        || headers.get("authorization").and_then(|v| v.to_str().ok())
            == Some("Bearer niu-browser-member-session");
    if browser {
        runtime.require_origin(&headers)?;
    } else {
        runtime.check_origin(&headers)?;
    }
    let Json(input) = input.map_err(|_| ApiError::invalid_request("Invalid password change"))?;
    if input.current_password.len() > 1024 || input.password.len() > 1024 {
        return Err(ApiError::invalid_request("Invalid password change"));
    }
    let (_email, credential) = state
        .store
        .member_password_change_credential(member.id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::sign_in_failed)?;
    if !state
        .store
        .admit_member_password_login(&format!("password-change:{}@niu.internal", member.id))
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::sign_in_limited());
    }
    let verified = runtime
        .workers
        .verify(credential, input.current_password)
        .await
        .map_err(worker_error)?
        .ok_or_else(ApiError::sign_in_failed)?;
    let hash = runtime
        .workers
        .hash(input.password)
        .await
        .map_err(worker_error)?;
    let revision = state
        .store
        .change_verified_member_password(verified, &hash)
        .await
        .map_err(ApiError::from_store)?;
    let mut response = Json(json!({"revision":revision,"sign_in_required":true})).into_response();
    if browser {
        response
            .headers_mut()
            .insert("set-cookie", runtime.cookie_header("", 0)?);
    }
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetPasswordInput {
    token: String,
    password: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct IssuePasswordResetInput {
    #[serde(default)]
    send_email: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgotPasswordInput {
    email: String,
}

pub(crate) async fn brand_display_name(state: &AppState) -> String {
    state
        .store
        .branding_configuration_snapshot()
        .await
        .ok()
        .map(|(_, settings)| settings.display_name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Niu".to_owned())
}

/// # OpenAPI
/// ```openapi
/// {
///   "path": "/api/v1/members/{operator}/password/reset",
///   "method": "post",
///   "operation": {
///     "operationId": "issueMemberPasswordReset",
///     "tags": ["Authentication"],
///     "summary": "Issue a one-time password reset link for a member",
///     "description": "Requires installation administration or an owner permitted to manage the target member's scope. The member must already have password sign-in; otherwise set an initial password instead. Returns a single-use secret that expires in one hour and replaces any earlier unredeemed link for the member. Pass `{ \"send_email\": true }` when transactional email delivery is configured to email the reset link directly to the member's saved email address. Redeeming it signs the member out everywhere. Issuance is recorded as password_reset_issued in the member's access activity. Responses are not cached.",
///     "security": [{ "bearerAuth": [] }],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       { "in": "path", "name": "operator", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": false,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "properties": {
///               "send_email": { "type": "boolean", "default": false }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Reset secret issued (and emailed when send_email was true).",
///         "headers": { "Cache-Control": { "schema": { "type": "string", "const": "no-store" } } },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["token", "expires_at_unix", "emailed"],
///               "properties": {
///                 "token": { "type": "string", "writeOnly": true },
///                 "expires_at_unix": { "type": "integer", "format": "int64" },
///                 "emailed": { "type": "boolean" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid JSON body." },
///       "401": { "description": "Missing, expired or revoked administrative session." },
///       "403": { "description": "Role or supplied Origin is not permitted." },
///       "404": { "description": "Member is outside the caller's scope." },
///       "409": { "description": "The member has no password sign-in, was revoked, or shares an account identity across organizations." },
///       "501": { "description": "Password sign-in or outbound email delivery has not been configured." },
///       "503": { "description": "Durable storage or outbound email delivery is unavailable." }
///     }
///   }
/// }
/// ```
pub async fn issue_password_reset(
    State(state): State<AppState>,
    Path(operator): Path<Uuid>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, ApiError> {
    let authorization = authorize_operator_management(&state, &headers, operator).await?;
    let auth = runtime(&state)?;
    auth.check_origin(&headers)?;
    let input: IssuePasswordResetInput = if body.is_empty() || body.as_ref() == b"null" {
        IssuePasswordResetInput::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| ApiError::invalid_request("Invalid password reset request"))?
    };
    let mailer = if input.send_email {
        Some(state.email.as_deref().ok_or_else(|| {
            ApiError::unsupported_message(
                "Password reset email delivery is not configured on this deployment",
            )
        })?)
    } else {
        None
    };
    let issued = state
        .store
        .issue_member_password_reset(operator, audit_actor(authorization))
        .await
        .map_err(ApiError::from_store)?;
    if let Some(mailer) = mailer {
        let brand = brand_display_name(&state).await;
        let reset_url = format!("{}/reset-password#token={}", auth.origin, issued.token);
        if mailer
            .send_password_reset(&issued.email, &reset_url, &brand)
            .await
            .is_err()
        {
            let _ = state
                .store
                .revoke_member_password_reset(&issued.token)
                .await;
            return Err(ApiError::storage_unavailable());
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "token": issued.token,
            "expires_at_unix": issued.expires_at_unix,
            "emailed": input.send_email,
        })),
    )
        .into_response())
}

/// # OpenAPI
/// ```openapi
/// {
///   "path": "/api/v1/auth/password/forgot",
///   "method": "post",
///   "operation": {
///     "operationId": "requestPasswordReset",
///     "tags": ["Authentication"],
///     "summary": "Request a one-time password reset email",
///     "description": "Public. Available when password authentication and transactional email delivery are configured. Accepts an email address and, if an active password-enabled member matches, emails a single-use reset link valid for one hour (replacing any earlier unredeemed link). Unknown and revoked addresses return the exact same 202 response so accounts cannot be enumerated. Attempts share the sign-in admission limits. Responses are not cached.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["email"],
///             "properties": {
///               "email": { "type": "string", "maxLength": 254 }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "202": {
///         "description": "Request accepted; an email is sent if an active matching account exists.",
///         "headers": { "Cache-Control": { "schema": { "type": "string", "const": "no-store" } } },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["status"],
///               "properties": { "status": { "type": "string", "const": "accepted" } }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid email address or malformed request body." },
///       "403": { "description": "Browser Origin is not permitted." },
///       "429": {
///         "description": "Sign-in admission limit reached.",
///         "headers": { "Retry-After": { "schema": { "type": "string", "const": "60" } } }
///       },
///       "501": { "description": "Password sign-in or outbound email delivery has not been configured." },
///       "503": { "description": "Durable storage or outbound email delivery is unavailable." }
///     }
///   }
/// }
/// ```
pub async fn forgot_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<ForgotPasswordInput>, JsonRejection>,
) -> Result<Response, ApiError> {
    use sha2::{Digest, Sha256};
    let auth = runtime(&state)?;
    let mailer = state.email.as_deref().ok_or_else(|| {
        ApiError::unsupported_message(
            "Password reset email delivery is not configured on this deployment",
        )
    })?;
    auth.check_origin(&headers)?;
    let Json(input) =
        input.map_err(|_| ApiError::invalid_request("Enter a valid email address"))?;
    if input.email.len() > 254 || !niu_storage::is_valid_email_address(&input.email) {
        return Err(ApiError::invalid_request("Enter a valid email address"));
    }
    let normalized = input.email.trim().to_ascii_lowercase();
    let bucket: String = Sha256::digest(normalized.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let client_ip = crate::request_source::current_ip().map(|ip| ip.to_string());
    if !state
        .store
        .admit_member_password_login_with_ip(
            &format!("password-forgot-{bucket}@niu.internal"),
            client_ip.as_deref(),
        )
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::sign_in_limited());
    }
    if let Some(issued) = state
        .store
        .issue_self_service_password_reset(&normalized)
        .await
        .map_err(ApiError::from_store)?
    {
        let brand = brand_display_name(&state).await;
        let reset_url = format!("{}/reset-password#token={}", auth.origin, issued.token);
        if mailer
            .send_password_reset(&issued.email, &reset_url, &brand)
            .await
            .is_err()
        {
            let _ = state
                .store
                .revoke_member_password_reset(&issued.token)
                .await;
            return Err(ApiError::storage_unavailable());
        }
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "status": "accepted" }))).into_response())
}

/// # OpenAPI
/// ```openapi
/// {
///   "path": "/api/v1/auth/password/reset",
///   "method": "post",
///   "operation": {
///     "operationId": "resetPassword",
///     "tags": ["Authentication"],
///     "summary": "Set a new password with a one-time reset link",
///     "description": "Public. Redeems the single-use secret issued by an administrator or owner, saves the new password and signs the member out of every session; no session is created, so sign in again afterwards. Unknown, malformed, expired and already used secrets return the same 400. Attempts share the sign-in admission limits. Passwords must contain at least 8 characters and at most 1024 bytes. Responses are not cached.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": ["token", "password"],
///             "properties": {
///               "token": { "type": "string", "maxLength": 128, "writeOnly": true },
///               "password": { "type": "string", "minLength": 8, "maxLength": 1024, "writeOnly": true }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Password saved; every session of the member was revoked.",
///         "headers": { "Cache-Control": { "schema": { "type": "string", "const": "no-store" } } },
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": ["sign_in_required"],
///               "properties": { "sign_in_required": { "type": "boolean", "const": true } }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid request, password policy failure, or the reset link is invalid or expired." },
///       "403": { "description": "Browser Origin is not permitted." },
///       "429": {
///         "description": "Sign-in admission limit or bounded password-worker capacity reached.",
///         "headers": { "Retry-After": { "schema": { "type": "string", "const": "60" } } }
///       },
///       "501": { "description": "Password sign-in has not been configured." },
///       "503": { "description": "Durable storage or credential processing is unavailable." }
///     }
///   }
/// }
/// ```
pub async fn reset_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<ResetPasswordInput>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    use sha2::{Digest, Sha256};
    let runtime = runtime(&state)?;
    runtime.check_origin(&headers)?;
    let Json(input) = input.map_err(|_| ApiError::invalid_request("Invalid password reset"))?;
    if input.token.len() > 128 {
        return Err(ApiError::invalid_request("Invalid password reset"));
    }
    // Attempts per secret and per client share the sign-in budget; the secret is never logged.
    let bucket: String = Sha256::digest(input.token.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let client_ip = crate::request_source::current_ip().map(|ip| ip.to_string());
    if !state
        .store
        .admit_member_password_login_with_ip(
            &format!("password-reset-{bucket}@niu.internal"),
            client_ip.as_deref(),
        )
        .await
        .map_err(ApiError::from_store)?
    {
        return Err(ApiError::sign_in_limited());
    }
    let hash = hash_member_password_for_admin(&state, &headers, input.password).await?;
    state
        .store
        .redeem_member_password_reset(&input.token, &hash)
        .await
        .map_err(|error| match error {
            niu_storage::StoreError::Unauthorized => ApiError::invalid_request(
                "This reset link is invalid or has expired. Request a new link or ask your administrator.",
            ),
            other => ApiError::from_store(other),
        })?;
    Ok(Json(json!({"sign_in_required":true})))
}

#[cfg(test)]
mod development_tests {
    use super::*;
    #[tokio::test]
    async fn development_transport_does_not_relax_production_authentication() {
        assert!(Runtime::new("http://localhost:2566").await.is_err());
        for origin in [
            "http://example.com",
            "http://localhost:2566/path",
            "http://user@localhost:2566",
            "http://localhost:2566?query=yes",
        ] {
            assert!(Runtime::local(origin).await.is_err());
        }
        let local = Runtime::local("http://localhost:2566").await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("origin", HeaderValue::from_static("http://localhost:2566"));
        assert!(local.require_origin(&headers).is_ok());
        headers.insert("origin", HeaderValue::from_static("http://evil.example"));
        assert!(local.require_origin(&headers).is_err());
        headers.insert(
            "cookie",
            HeaderValue::from_static("__Host-niu_member_session=production_token"),
        );
        assert!(member_cookie(&headers, &local).unwrap().is_none());
        headers.insert(
            "cookie",
            HeaderValue::from_static("niu_dev_member_session=development_token"),
        );
        assert_eq!(
            member_cookie(&headers, &local).unwrap().as_deref(),
            Some("development_token")
        );
        assert!(
            !local
                .cookie_header("token", 28800)
                .unwrap()
                .to_str()
                .unwrap()
                .contains("Secure")
        );
        let production = Runtime::new("https://niu.example").await.unwrap();
        assert!(member_cookie(&headers, &production).unwrap().is_none());
        assert!(
            production
                .cookie_header("token", 28800)
                .unwrap()
                .to_str()
                .unwrap()
                .contains("Secure")
        );
        assert!(
            production
                .cookie_header("invalid;token\r\n", 28800)
                .is_err()
        );
    }
}
