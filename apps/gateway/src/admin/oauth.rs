//! OAuth2 + PKCE (S256) sign-in for GitHub and Google with server-side state
//! storage, HttpOnly state-cookie binding, verified-email enforcement, and
//! policy-gated self-serve provisioning.
use crate::{error::ApiError, state::AppState};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use niu_storage::{OAuthProvider, OAuthSignInOutcome, StoreError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

const OAUTH_STATE_COOKIE_PROD: &str = "__Host-niu_oauth_state";
const OAUTH_STATE_COOKIE_LOCAL: &str = "niu_dev_oauth_state";
const OAUTH_STATE_TTL_SECONDS: i64 = 600;
const OAUTH_SESSION_TTL_SECONDS: u32 = 28800;

#[derive(Clone, Debug)]
pub(crate) struct OAuthProviderConfig {
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) authorize_url: String,
    pub(crate) token_url: String,
    pub(crate) userinfo_url: String,
    pub(crate) emails_url: Option<String>,
}

#[derive(Clone)]
pub(crate) struct OAuthRuntime {
    github: Option<OAuthProviderConfig>,
    google: Option<OAuthProviderConfig>,
    client: reqwest::Client,
}

impl OAuthRuntime {
    pub(crate) fn empty() -> Self {
        Self {
            github: None,
            google: None,
            client: build_oauth_http_client(),
        }
    }

    pub(crate) fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let github = read_provider_pair(
            "NIU_OAUTH_GITHUB_CLIENT_ID",
            "NIU_OAUTH_GITHUB_CLIENT_SECRET",
        )?
        .map(|(client_id, client_secret)| OAuthProviderConfig {
            client_id,
            client_secret,
            authorize_url: "https://github.com/login/oauth/authorize".to_string(),
            token_url: "https://github.com/login/oauth/access_token".to_string(),
            userinfo_url: "https://api.github.com/user".to_string(),
            emails_url: Some("https://api.github.com/user/emails".to_string()),
        });

        let google = read_provider_pair(
            "NIU_OAUTH_GOOGLE_CLIENT_ID",
            "NIU_OAUTH_GOOGLE_CLIENT_SECRET",
        )?
        .map(|(client_id, client_secret)| OAuthProviderConfig {
            client_id,
            client_secret,
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            token_url: "https://oauth2.googleapis.com/token".to_string(),
            userinfo_url: "https://openidconnect.googleapis.com/v1/userinfo".to_string(),
            emails_url: None,
        });

        Ok(Self {
            github,
            google,
            client: build_oauth_http_client(),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        github: Option<OAuthProviderConfig>,
        google: Option<OAuthProviderConfig>,
    ) -> Self {
        Self {
            github,
            google,
            client: build_oauth_http_client(),
        }
    }

    pub(crate) fn enabled_providers(&self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(2);
        if self.github.is_some() {
            out.push("github");
        }
        if self.google.is_some() {
            out.push("google");
        }
        out
    }

    fn config(&self, provider: OAuthProvider) -> Option<&OAuthProviderConfig> {
        match provider {
            OAuthProvider::GitHub => self.github.as_ref(),
            OAuthProvider::Google => self.google.as_ref(),
        }
    }
}

fn build_oauth_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Niu-Gateway")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn read_provider_pair(
    id_var: &str,
    secret_var: &str,
) -> Result<Option<(String, String)>, Box<dyn std::error::Error>> {
    let id = std::env::var(id_var).ok().map(|v| v.trim().to_string());
    let secret = std::env::var(secret_var).ok().map(|v| v.trim().to_string());
    match (
        id.filter(|v| !v.is_empty()),
        secret.filter(|v| !v.is_empty()),
    ) {
        (None, None) => Ok(None),
        (Some(client_id), Some(client_secret)) => Ok(Some((client_id, client_secret))),
        _ => Err(format!("Set both {id_var} and {secret_var} to enable OAuth sign-in").into()),
    }
}

#[derive(Deserialize)]
pub struct OAuthStartQuery {
    #[serde(default)]
    return_to: Option<String>,
}

#[derive(Deserialize)]
pub struct OAuthCallbackQuery {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn safe_return_to(raw: Option<&str>) -> String {
    let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return "/workspaces/default/".to_string();
    };
    if candidate.len() > 512
        || !candidate.starts_with('/')
        || candidate.starts_with("//")
        || candidate.starts_with("/api/")
        || candidate == "/login"
        || candidate.starts_with("/login?")
        || candidate.chars().any(char::is_control)
        || candidate.contains('\\')
    {
        return "/workspaces/default/".to_string();
    }
    candidate.to_string()
}

fn random_token_bytes(chunks: usize) -> String {
    let mut bytes = Vec::with_capacity(chunks * 16);
    for _ in 0..chunks {
        bytes.extend_from_slice(Uuid::new_v4().as_bytes());
    }
    URL_SAFE_NO_PAD.encode(&bytes)
}

fn pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn state_cookie_name(is_local: bool) -> &'static str {
    if is_local {
        OAUTH_STATE_COOKIE_LOCAL
    } else {
        OAUTH_STATE_COOKIE_PROD
    }
}

fn state_cookie_header(is_local: bool, value: &str, max_age: u32) -> Result<HeaderValue, ApiError> {
    let secure = if is_local { "" } else { "; Secure" };
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/{secure}; HttpOnly; SameSite=Lax; Max-Age={max_age}",
        state_cookie_name(is_local)
    ))
    .map_err(|_| ApiError::storage_unavailable())
}

fn read_state_cookie(headers: &HeaderMap, is_local: bool) -> Option<String> {
    let target = state_cookie_name(is_local);
    let mut found: Option<String> = None;
    for header in headers.get_all("cookie") {
        let value = header.to_str().ok()?;
        for item in value.split(';') {
            let Some((name, val)) = item.trim().split_once('=') else {
                continue;
            };
            if name != target {
                continue;
            }
            if found.is_some()
                || val.is_empty()
                || val.len() > 256
                || !val
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return None;
            }
            found = Some(val.to_string());
        }
    }
    found
}

fn oauth_error_redirect(is_local: bool, code: &str) -> Result<Response, ApiError> {
    let location = HeaderValue::from_str(&format!("/login?oauth_error={code}"))
        .map_err(|_| ApiError::storage_unavailable())?;
    let clear_cookie = state_cookie_header(is_local, "", 0)?;
    let mut response = StatusCode::FOUND.into_response();
    response.headers_mut().insert(header::LOCATION, location);
    response
        .headers_mut()
        .append(header::SET_COOKIE, clear_cookie);
    Ok(response)
}

fn redirect_uri(origin: &str, provider: OAuthProvider) -> String {
    format!("{origin}/api/v1/auth/oauth/{}/callback", provider.as_str())
}

/// Begin an OAuth2 + PKCE browser sign-in flow with GitHub or Google.
///
/// ```openapi
/// {
///   "path": "/api/v1/auth/oauth/{provider}/start",
///   "method": "get",
///   "operation": {
///     "operationId": "startOAuthSignIn",
///     "summary": "Start GitHub or Google OAuth2 sign-in with PKCE",
///     "description": "Public browser redirect entrypoint for GitHub or Google OAuth2 sign-in. Requires NIU_AUTH_PUBLIC_ORIGIN and the provider's client credentials to be configured. Persists a short-lived SHA-256 hashed PKCE state record, sets an HttpOnly SameSite=Lax state-binding cookie, and redirects to the external provider authorization screen. Responses carry Cache-Control: no-store.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "provider",
///         "required": true,
///         "schema": { "type": "string", "enum": ["github", "google"] }
///       },
///       {
///         "in": "query",
///         "name": "return_to",
///         "required": false,
///         "schema": { "type": "string", "maxLength": 512 },
///         "description": "Optional relative path to redirect to after successful sign-in."
///       }
///     ],
///     "responses": {
///       "302": {
///         "description": "Redirect to the configured OAuth provider authorization endpoint."
///       },
///       "404": {
///         "description": "Unsupported OAuth provider."
///       },
///       "501": {
///         "description": "Authentication origin or OAuth provider credentials are not configured."
///       }
///     }
///   }
/// }
/// ```
pub async fn start(
    State(state): State<AppState>,
    Path(raw_provider): Path<String>,
    Query(query): Query<OAuthStartQuery>,
) -> Result<Response, ApiError> {
    let provider = OAuthProvider::parse(&raw_provider).ok_or_else(ApiError::not_found)?;
    let auth = super::passwords::runtime(&state)?;
    let Some(cfg) = state.oauth.config(provider) else {
        return Err(ApiError::unsupported_message(
            "OAuth sign-in is not configured for this provider",
        ));
    };

    let return_to = safe_return_to(query.return_to.as_deref());
    let state_token = random_token_bytes(2); // 32 bytes -> 43 base64url chars
    let pkce_verifier = random_token_bytes(3); // 48 bytes -> 64 base64url chars
    let challenge = pkce_s256_challenge(&pkce_verifier);

    state
        .store
        .create_oauth_login_state(
            &state_token,
            provider,
            &pkce_verifier,
            &return_to,
            OAUTH_STATE_TTL_SECONDS,
        )
        .await
        .map_err(ApiError::from_store)?;

    let callback_uri = redirect_uri(auth.origin(), provider);
    let mut authorize =
        url::Url::parse(&cfg.authorize_url).map_err(|_| ApiError::storage_unavailable())?;
    {
        let mut pairs = authorize.query_pairs_mut();
        pairs.append_pair("client_id", &cfg.client_id);
        pairs.append_pair("redirect_uri", &callback_uri);
        pairs.append_pair("state", &state_token);
        pairs.append_pair("code_challenge", &challenge);
        pairs.append_pair("code_challenge_method", "S256");
        match provider {
            OAuthProvider::GitHub => {
                pairs.append_pair("scope", "read:user user:email");
            }
            OAuthProvider::Google => {
                pairs.append_pair("response_type", "code");
                pairs.append_pair("scope", "openid email profile");
                pairs.append_pair("prompt", "select_account");
            }
        }
    }

    let location =
        HeaderValue::from_str(authorize.as_str()).map_err(|_| ApiError::storage_unavailable())?;
    let state_cookie = state_cookie_header(
        auth.is_local(),
        &state_token,
        OAUTH_STATE_TTL_SECONDS as u32,
    )?;

    let mut response = StatusCode::FOUND.into_response();
    response.headers_mut().insert(header::LOCATION, location);
    response
        .headers_mut()
        .append(header::SET_COOKIE, state_cookie);
    Ok(response)
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
}

#[derive(Deserialize)]
struct GitHubUser {
    id: serde_json::Value,
    name: Option<String>,
    login: Option<String>,
}

#[derive(Deserialize)]
struct GitHubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

#[derive(Deserialize)]
struct GoogleUserInfo {
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    name: Option<String>,
}

struct VerifiedOAuthProfile {
    subject: String,
    verified_email: String,
    display_name: Option<String>,
}

async fn exchange_and_fetch_profile(
    client: &reqwest::Client,
    provider: OAuthProvider,
    cfg: &OAuthProviderConfig,
    code: &str,
    code_verifier: &str,
    callback_uri: &str,
) -> Result<VerifiedOAuthProfile, &'static str> {
    let mut form = vec![
        ("client_id", cfg.client_id.as_str()),
        ("client_secret", cfg.client_secret.as_str()),
        ("code", code),
        ("redirect_uri", callback_uri),
        ("code_verifier", code_verifier),
    ];
    if provider == OAuthProvider::Google {
        form.push(("grant_type", "authorization_code"));
    }

    let token_resp = client
        .post(&cfg.token_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&form)
        .send()
        .await
        .map_err(|_| "provider_error")?;
    if !token_resp.status().is_success() {
        return Err("provider_error");
    }
    let token_body: OAuthTokenResponse = token_resp.json().await.map_err(|_| "provider_error")?;
    let access_token = token_body
        .access_token
        .filter(|t| !t.trim().is_empty())
        .ok_or("provider_error")?;

    match provider {
        OAuthProvider::GitHub => {
            let user_resp = client
                .get(&cfg.userinfo_url)
                .bearer_auth(&access_token)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .send()
                .await
                .map_err(|_| "provider_error")?;
            if !user_resp.status().is_success() {
                return Err("provider_error");
            }
            let user: GitHubUser = user_resp.json().await.map_err(|_| "provider_error")?;
            let subject = match &user.id {
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                _ => return Err("provider_error"),
            };

            let emails_url = cfg.emails_url.as_deref().ok_or("provider_error")?;
            let emails_resp = client
                .get(emails_url)
                .bearer_auth(&access_token)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .send()
                .await
                .map_err(|_| "provider_error")?;
            if !emails_resp.status().is_success() {
                return Err("provider_error");
            }
            let emails: Vec<GitHubEmail> =
                emails_resp.json().await.map_err(|_| "provider_error")?;
            let verified_email = emails
                .iter()
                .find(|entry| entry.verified && entry.primary)
                .or_else(|| emails.iter().find(|entry| entry.verified))
                .map(|entry| entry.email.trim().to_string())
                .filter(|email| !email.is_empty())
                .ok_or("email_unverified")?;

            let display_name = user
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    user.login
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .map(str::to_string);

            Ok(VerifiedOAuthProfile {
                subject,
                verified_email,
                display_name,
            })
        }
        OAuthProvider::Google => {
            let info_resp = client
                .get(&cfg.userinfo_url)
                .bearer_auth(&access_token)
                .send()
                .await
                .map_err(|_| "provider_error")?;
            if !info_resp.status().is_success() {
                return Err("provider_error");
            }
            let info: GoogleUserInfo = info_resp.json().await.map_err(|_| "provider_error")?;
            if info.email_verified != Some(true) {
                return Err("email_unverified");
            }
            let verified_email = info
                .email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("email_unverified")?
                .to_string();
            let subject = info.sub.trim().to_string();
            if subject.is_empty() {
                return Err("provider_error");
            }
            let display_name = info
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Ok(VerifiedOAuthProfile {
                subject,
                verified_email,
                display_name,
            })
        }
    }
}

/// Complete an OAuth2 + PKCE browser callback and establish an HttpOnly session.
///
/// ```openapi
/// {
///   "path": "/api/v1/auth/oauth/{provider}/callback",
///   "method": "get",
///   "operation": {
///     "operationId": "completeOAuthSignIn",
///     "summary": "Complete GitHub or Google OAuth2 callback",
///     "description": "Validates the OAuth2 state query parameter against the HttpOnly state cookie, atomically consumes the server-side PKCE verifier, exchanges the authorization code with the provider, requires a provider-verified email address, signs in an existing account or provisions a new self-serve account when registration policy is open, sets the HttpOnly browser session cookie, and redirects to the safe return path (or /login?oauth_error=... on denial or policy refusal).",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "parameters": [
///       {
///         "in": "path",
///         "name": "provider",
///         "required": true,
///         "schema": { "type": "string", "enum": ["github", "google"] }
///       },
///       { "in": "query", "name": "code", "required": false, "schema": { "type": "string" } },
///       { "in": "query", "name": "state", "required": false, "schema": { "type": "string" } },
///       { "in": "query", "name": "error", "required": false, "schema": { "type": "string" } }
///     ],
///     "responses": {
///       "302": {
///         "description": "Redirects to the target workspace path on success or /login?oauth_error=... on denial, verification failure, or closed registration."
///       },
///       "404": {
///         "description": "Unsupported OAuth provider."
///       },
///       "501": {
///         "description": "Authentication origin or OAuth provider credentials are not configured."
///       }
///     }
///   }
/// }
/// ```
pub async fn callback(
    State(state): State<AppState>,
    Path(raw_provider): Path<String>,
    headers: HeaderMap,
    Query(query): Query<OAuthCallbackQuery>,
) -> Result<Response, ApiError> {
    let provider = OAuthProvider::parse(&raw_provider).ok_or_else(ApiError::not_found)?;
    let auth = super::passwords::runtime(&state)?;
    let Some(cfg) = state.oauth.config(provider) else {
        return Err(ApiError::unsupported_message(
            "OAuth sign-in is not configured for this provider",
        ));
    };
    let is_local = auth.is_local();

    if query.error.as_deref().is_some_and(|e| !e.trim().is_empty()) {
        return oauth_error_redirect(is_local, "access_denied");
    }

    let Some(code) = query
        .code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return oauth_error_redirect(is_local, "invalid_state");
    };
    let Some(state_param) = query
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return oauth_error_redirect(is_local, "invalid_state");
    };
    let Some(cookie_state) = read_state_cookie(&headers, is_local) else {
        return oauth_error_redirect(is_local, "invalid_state");
    };
    if state_param.len() != cookie_state.len()
        || !bool::from(state_param.as_bytes().ct_eq(cookie_state.as_bytes()))
    {
        return oauth_error_redirect(is_local, "invalid_state");
    }

    let Some(login_state) = state
        .store
        .consume_oauth_login_state(state_param, provider)
        .await
        .map_err(ApiError::from_store)?
    else {
        return oauth_error_redirect(is_local, "expired_state");
    };

    let callback_uri = redirect_uri(auth.origin(), provider);
    let profile = match exchange_and_fetch_profile(
        &state.oauth.client,
        provider,
        cfg,
        code,
        &login_state.pkce_verifier,
        &callback_uri,
    )
    .await
    {
        Ok(profile) => profile,
        Err(err_code) => return oauth_error_redirect(is_local, err_code),
    };

    match state
        .store
        .sign_in_or_provision_oauth(
            provider,
            &profile.subject,
            &profile.verified_email,
            profile.display_name.as_deref(),
        )
        .await
    {
        Ok(OAuthSignInOutcome::SignedIn {
            issued, root_admin, ..
        }) => {
            let safe_target = safe_return_to(Some(&login_state.return_to));
            let return_to = if root_admin && safe_target == "/workspaces/default/" {
                "/admin".to_string()
            } else {
                safe_target
            };
            let location =
                HeaderValue::from_str(&return_to).map_err(|_| ApiError::storage_unavailable())?;
            let session_cookie = auth.cookie_header(&issued.token, OAUTH_SESSION_TTL_SECONDS)?;
            let clear_state = state_cookie_header(is_local, "", 0)?;
            let mut response = StatusCode::FOUND.into_response();
            response.headers_mut().insert(header::LOCATION, location);
            response
                .headers_mut()
                .append(header::SET_COOKIE, session_cookie);
            response
                .headers_mut()
                .append(header::SET_COOKIE, clear_state);
            Ok(response)
        }
        Ok(OAuthSignInOutcome::RegistrationClosed) => {
            oauth_error_redirect(is_local, "registration_closed")
        }
        Err(StoreError::Unauthorized) => oauth_error_redirect(is_local, "account_disabled"),
        Err(_) => oauth_error_redirect(is_local, "sign_in_failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_return_to_rejects_open_redirects_and_api_loops() {
        assert_eq!(safe_return_to(None), "/workspaces/default/");
        assert_eq!(safe_return_to(Some("/connect?code=1")), "/connect?code=1");
        assert_eq!(safe_return_to(Some("//evil.com/x")), "/workspaces/default/");
        assert_eq!(
            safe_return_to(Some("https://evil.com")),
            "/workspaces/default/"
        );
        assert_eq!(
            safe_return_to(Some("/api/v1/auth/session")),
            "/workspaces/default/"
        );
        assert_eq!(
            safe_return_to(Some("/login?returnTo=/")),
            "/workspaces/default/"
        );
        assert_eq!(safe_return_to(Some("/ok\r\nBad")), "/workspaces/default/");
    }

    #[test]
    fn pkce_challenge_matches_rfc7636_test_vector() {
        // RFC 7636 Appendix B test vector:
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_s256_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
