//! Storage primitives for MCP 2025-03-26 OAuth 2.1 + PKCE + RFC 7591 Dynamic Client Registration.
//!
//! Bridges standard OAuth authorization requests onto Niu's existing scoped `/connect`
//! (`agent_authorizations`) human review flow so every issued Bearer credential carries the exact
//! workspace, model, protocol, capability, and TTL grants approved by an active operator.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

use crate::{
    Store, StoreError, TenantScope, valid_agent_capabilities, valid_agent_client_name,
    valid_invocation_protocols,
};

const MAX_REDIRECT_URIS: usize = 8;
const MAX_REDIRECT_URI_BYTES: usize = 1024;
const MAX_STATE_BYTES: usize = 512;
const MAX_SCOPE_BYTES: usize = 512;
const MAX_RESOURCE_BYTES: usize = 512;

#[derive(Debug, Clone, Serialize)]
pub struct McpOAuthClient {
    pub client_id: String,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub token_endpoint_auth_method: String,
    pub client_id_issued_at: i64,
}

#[derive(Debug, Clone)]
pub struct McpOAuthRedirect {
    pub redirect_uri: String,
    pub state: Option<String>,
    pub code: Option<String>,
    pub error: Option<&'static str>,
}

impl McpOAuthRedirect {
    pub fn build_url(&self) -> Result<String, StoreError> {
        let mut parsed = Url::parse(&self.redirect_uri).map_err(|_| StoreError::InvalidKey)?;
        {
            let mut pairs = parsed.query_pairs_mut();
            if let Some(code) = &self.code {
                pairs.append_pair("code", code);
            }
            if let Some(error) = self.error {
                pairs.append_pair("error", error);
            }
            if let Some(state) = &self.state {
                pairs.append_pair("state", state);
            }
        }
        Ok(parsed.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct McpOAuthToken {
    pub access_token: String,
    pub expires_in: Option<i64>,
    pub scope: String,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validate an OAuth 2.1 / RFC 8252 redirect URI for public MCP clients.
///
/// Allows:
/// - `https://` with a non-empty host
/// - `http://localhost`, `http://127.0.0.1`, `http://[::1]` (RFC 8252 loopback native apps)
/// - Native IDE / desktop custom schemes (e.g. `cursor://`, `vscode://`, `claude://`,
///   `windsurf://`, `antigravity://`, reverse-DNS schemes) while strictly blocking unsafe
///   schemes (`javascript:`, `data:`, `file:`, `blob:`, `vbscript:`, `about:`, non-loopback `http:`)
///   and any URI fragments (`#...`) or control/whitespace characters.
pub fn valid_mcp_redirect_uri(uri: &str) -> bool {
    if uri.is_empty()
        || uri.len() > MAX_REDIRECT_URI_BYTES
        || uri.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Ok(parsed) = Url::parse(uri) else {
        return false;
    };
    if parsed.fragment().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let scheme = parsed.scheme();
    match scheme {
        "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "http" => matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        "javascript" | "data" | "file" | "blob" | "vbscript" | "about" | "ftp" | "ws" | "wss" => {
            false
        }
        other => {
            // Custom desktop / IDE URI scheme per RFC 8252 Section 7.1 (e.g. cursor://, vscode://)
            let mut chars = other.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                && (parsed.host_str().is_some_and(|h| !h.is_empty())
                    || !parsed.path().trim_start_matches('/').is_empty())
        }
    }
}

/// Match an authorization request `redirect_uri` against a client's registered
/// `redirect_uri` per OAuth 2.1 and RFC 8252 Section 7.3 (Loopback Interface
/// Redirection):
/// - Exact string equality always matches.
/// - For `http://` loopback URIs (`127.0.0.1`, `[::1]`, or `localhost`), the
///   port number may vary (ephemeral port chosen at runtime by native CLI/IDE
///   clients) as long as scheme, loopback host, path, and query match exactly
///   and the requested URI itself passes `valid_mcp_redirect_uri`.
/// - Token exchange (`/oauth/token`) continues to require exact byte-for-byte
///   matching against the authorization request's stored `redirect_uri` per
///   RFC 6749 Section 4.1.3.
pub fn mcp_redirect_uri_matches(registered: &str, requested: &str) -> bool {
    if registered == requested {
        return true;
    }
    if !valid_mcp_redirect_uri(requested) {
        return false;
    }
    let (Ok(reg), Ok(req)) = (Url::parse(registered), Url::parse(requested)) else {
        return false;
    };
    if reg.scheme() != "http" || req.scheme() != "http" {
        return false;
    }
    if reg.fragment().is_some()
        || req.fragment().is_some()
        || !reg.username().is_empty()
        || reg.password().is_some()
        || !req.username().is_empty()
        || req.password().is_some()
    {
        return false;
    }
    let is_same_loopback_host = match (reg.host_str(), req.host_str()) {
        (Some("127.0.0.1"), Some("127.0.0.1")) => true,
        (Some("[::1]"), Some("[::1]")) => true,
        (Some(a), Some(b))
            if a.eq_ignore_ascii_case("localhost") && b.eq_ignore_ascii_case("localhost") =>
        {
            true
        }
        _ => false,
    };
    is_same_loopback_host && reg.path() == req.path() && reg.query() == req.query()
}

pub fn valid_pkce_code_challenge(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn valid_pkce_code_verifier(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

pub fn compute_pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

impl Store {
    /// Register a public PKCE OAuth client via RFC 7591 Dynamic Client Registration.
    pub async fn register_mcp_oauth_client(
        &self,
        client_name: &str,
        redirect_uris: &[String],
    ) -> Result<McpOAuthClient, StoreError> {
        let client_name = valid_agent_client_name(client_name).ok_or(StoreError::InvalidKey)?;
        if redirect_uris.is_empty() || redirect_uris.len() > MAX_REDIRECT_URIS {
            return Err(StoreError::InvalidKey);
        }
        let mut deduped = Vec::with_capacity(redirect_uris.len());
        let mut seen = std::collections::HashSet::with_capacity(redirect_uris.len());
        for uri in redirect_uris {
            if !valid_mcp_redirect_uri(uri) {
                return Err(StoreError::InvalidKey);
            }
            if seen.insert(uri.as_str()) {
                deduped.push(uri.clone());
            }
        }
        let client_id = format!("niu_oauth_{}", Uuid::new_v4().simple());
        let issued_at: i64 = sqlx::query_scalar(
            "INSERT INTO mcp_oauth_clients(client_id, client_name, redirect_uris, token_endpoint_auth_method) \
             VALUES($1, $2, $3, 'none') \
             RETURNING EXTRACT(EPOCH FROM created_at)::bigint",
        )
        .bind(&client_id)
        .bind(client_name)
        .bind(&deduped)
        .fetch_one(&self.pool)
        .await?;
        Ok(McpOAuthClient {
            client_id,
            client_name: client_name.to_owned(),
            redirect_uris: deduped,
            token_endpoint_auth_method: "none".to_owned(),
            client_id_issued_at: issued_at,
        })
    }

    pub async fn lookup_mcp_oauth_client(
        &self,
        client_id: &str,
    ) -> Result<Option<McpOAuthClient>, StoreError> {
        if !(16..=64).contains(&client_id.len())
            || !client_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Ok(None);
        }
        let row: Option<(String, String, Vec<String>, String, i64)> = sqlx::query_as(
            "SELECT client_id, client_name, redirect_uris, token_endpoint_auth_method, \
                    EXTRACT(EPOCH FROM created_at)::bigint \
             FROM mcp_oauth_clients WHERE client_id = $1",
        )
        .bind(client_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(client_id, client_name, redirect_uris, token_endpoint_auth_method, issued_at)| {
                McpOAuthClient {
                    client_id,
                    client_name,
                    redirect_uris,
                    token_endpoint_auth_method,
                    client_id_issued_at: issued_at,
                }
            },
        ))
    }

    /// Create a pending `/connect` authorization linked to an OAuth 2.1 + PKCE request.
    /// Returns the 12-character `user_code` for redirecting the browser to `/connect?code=...`.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_mcp_oauth_authorization(
        &self,
        client_id: &str,
        redirect_uri: &str,
        state: Option<&str>,
        scope: Option<&str>,
        resource: Option<&str>,
        code_challenge: &str,
        capabilities: &[String],
    ) -> Result<String, StoreError> {
        let client = self
            .lookup_mcp_oauth_client(client_id)
            .await?
            .ok_or(StoreError::InvalidKey)?;
        if !client
            .redirect_uris
            .iter()
            .any(|u| mcp_redirect_uri_matches(u, redirect_uri))
        {
            return Err(StoreError::InvalidKey);
        }
        if !valid_pkce_code_challenge(code_challenge) || !valid_agent_capabilities(capabilities) {
            return Err(StoreError::InvalidKey);
        }
        if state.is_some_and(|s| s.len() > MAX_STATE_BYTES || s.chars().any(char::is_control))
            || scope.is_some_and(|s| s.len() > MAX_SCOPE_BYTES || s.chars().any(char::is_control))
            || resource
                .is_some_and(|s| s.len() > MAX_RESOURCE_BYTES || s.chars().any(char::is_control))
        {
            return Err(StoreError::InvalidKey);
        }

        let auth_id = Uuid::new_v4();
        let device_secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let user_code = Uuid::new_v4().simple().to_string()[..12].to_uppercase();
        let task = Some("Hosted MCP OAuth connection");

        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "INSERT INTO agent_authorizations(\
                id, client_name, device_hash, user_code, expires_at, requested_capabilities, requested_task\
             ) VALUES($1, $2, $3, $4, clock_timestamp() + interval '10 minutes', $5, $6)",
        )
        .bind(auth_id)
        .bind(&client.client_name)
        .bind(Sha256::digest(device_secret.as_bytes()).to_vec())
        .bind(&user_code)
        .bind(capabilities)
        .bind(task)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO mcp_oauth_authorizations(\
                authorization_id, client_id, redirect_uri, state, scope, resource, code_challenge, code_challenge_method\
             ) VALUES($1, $2, $3, $4, $5, $6, $7, 'S256')",
        )
        .bind(auth_id)
        .bind(&client.client_id)
        .bind(redirect_uri)
        .bind(state)
        .bind(scope)
        .bind(resource)
        .bind(code_challenge)
        .execute(&mut *tx)
        .await?;

        crate::commit_tx(tx).await?;
        Ok(user_code)
    }

    /// Complete an OAuth-linked `/connect` decision.
    ///
    /// Returns `Ok(None)` for ordinary non-OAuth device authorizations (preserving HTTP 204).
    /// For OAuth-linked authorizations, mints a single-use 5-minute authorization code on
    /// approval (storing only its SHA-256 hash) or marks consumed with `access_denied` on denial.
    pub async fn complete_mcp_oauth_decision(
        &self,
        user_code: &str,
        approved: bool,
    ) -> Result<Option<McpOAuthRedirect>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let row: Option<(Uuid, String, Option<String>)> = sqlx::query_as(
            "SELECT m.authorization_id, m.redirect_uri, m.state \
             FROM mcp_oauth_authorizations m \
             JOIN agent_authorizations a ON a.id = m.authorization_id \
             WHERE a.user_code = $1 AND m.auth_code_hash IS NULL AND m.consumed_at IS NULL \
             FOR UPDATE OF m",
        )
        .bind(user_code)
        .fetch_optional(&mut *tx)
        .await?;

        let Some((authorization_id, redirect_uri, state)) = row else {
            return Ok(None);
        };

        if approved {
            let code = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
            let hash = Sha256::digest(code.as_bytes()).to_vec();
            sqlx::query(
                "UPDATE mcp_oauth_authorizations \
                 SET auth_code_hash = $2, \
                     auth_code_expires_at = clock_timestamp() + interval '5 minutes' \
                 WHERE authorization_id = $1 AND auth_code_hash IS NULL AND consumed_at IS NULL",
            )
            .bind(authorization_id)
            .bind(hash)
            .execute(&mut *tx)
            .await?;
            crate::commit_tx(tx).await?;
            Ok(Some(McpOAuthRedirect {
                redirect_uri,
                state,
                code: Some(code),
                error: None,
            }))
        } else {
            sqlx::query(
                "UPDATE mcp_oauth_authorizations \
                 SET consumed_at = clock_timestamp() \
                 WHERE authorization_id = $1 AND consumed_at IS NULL",
            )
            .bind(authorization_id)
            .execute(&mut *tx)
            .await?;
            crate::commit_tx(tx).await?;
            Ok(Some(McpOAuthRedirect {
                redirect_uri,
                state,
                code: None,
                error: Some("access_denied"),
            }))
        }
    }

    /// Atomically validate PKCE S256 and exchange a single-use OAuth authorization code for a
    /// scoped workspace Niu Bearer API key.
    pub async fn exchange_mcp_oauth_code(
        &self,
        client_id: &str,
        redirect_uri: &str,
        code: &str,
        code_verifier: &str,
    ) -> Result<McpOAuthToken, StoreError> {
        if code.len() != 64
            || !code.bytes().all(|b| b.is_ascii_hexdigit())
            || !valid_pkce_code_verifier(code_verifier)
        {
            return Err(StoreError::Unauthorized);
        }
        let expected_challenge = compute_pkce_s256_challenge(code_verifier);
        let code_hash = Sha256::digest(code.as_bytes()).to_vec();

        let mut tx = self.begin_bounded_recording().await?;
        #[allow(clippy::type_complexity)]
        let row: Option<(
            Uuid,
            String,
            String,
            String,
            String,
            Option<Uuid>,
            Option<Uuid>,
            Option<Vec<String>>,
            Option<i64>,
            bool,
            Vec<String>,
            Vec<String>,
        )> = sqlx::query_as(
            "SELECT a.id, a.client_name, m.client_id, m.redirect_uri, m.code_challenge, \
                    a.organization_id, a.project_id, a.approved_models, a.credential_ttl_seconds, \
                    a.invocation_allowed, a.invocation_protocols, \
                    COALESCE(a.approved_capabilities, a.requested_capabilities) \
             FROM mcp_oauth_authorizations m \
             JOIN agent_authorizations a ON a.id = m.authorization_id \
             WHERE m.auth_code_hash = $1 \
               AND m.consumed_at IS NULL \
               AND m.auth_code_expires_at > clock_timestamp() \
               AND a.state = 'approved' \
               AND EXISTS(\
                   SELECT 1 FROM admin_operators o \
                   WHERE o.id = a.approved_by \
                     AND o.revoked_at IS NULL \
                     AND o.role IN ('owner', 'admin') \
                     AND o.organization_id = a.organization_id \
                     AND (o.project_id IS NULL OR o.project_id = a.project_id)\
               ) \
             FOR UPDATE OF m, a",
        )
        .bind(&code_hash)
        .fetch_optional(&mut *tx)
        .await?;

        let (
            auth_id,
            client_name,
            stored_client_id,
            stored_redirect_uri,
            stored_challenge,
            organization,
            project,
            models,
            ttl,
            invocation_allowed,
            protocols,
            approved_capabilities,
        ) = row.ok_or(StoreError::Unauthorized)?;

        if stored_client_id != client_id
            || stored_redirect_uri != redirect_uri
            || !constant_time_eq(expected_challenge.as_bytes(), stored_challenge.as_bytes())
        {
            return Err(StoreError::Unauthorized);
        }

        let scope = TenantScope {
            organization_id: organization.ok_or(StoreError::Unauthorized)?,
            project_id: project.ok_or(StoreError::Unauthorized)?,
        };
        let scope_active: Option<bool> = sqlx::query_scalar(
            "SELECT (o.deactivated_at IS NULL AND p.deactivated_at IS NULL) \
             FROM organizations o \
             JOIN projects p ON p.organization_id = o.id AND p.id = $2 \
             WHERE o.id = $1 \
             FOR SHARE OF o, p",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_optional(&mut *tx)
        .await?;
        if scope_active != Some(true) {
            return Err(StoreError::Unauthorized);
        }
        if !valid_invocation_protocols(&protocols) {
            return Err(StoreError::InvalidKey);
        }
        let issued = Self::issue_key_with_expiry_in_tx(
            &mut tx,
            scope,
            &format!("Niu MCP ({client_name})"),
            &models.ok_or(StoreError::Unauthorized)?,
            ttl,
            None,
        )
        .await?;
        sqlx::query(
            "UPDATE api_keys \
             SET invocation_allowed = a.invocation_allowed, \
                 invocation_protocols = a.invocation_protocols \
             FROM agent_authorizations a \
             WHERE api_keys.id = $1 AND a.id = $2",
        )
        .bind(issued.id)
        .bind(auth_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO agent_key_capabilities(key_id, capability, authorization_id) \
             SELECT $2, unnest(COALESCE(approved_capabilities, requested_capabilities)), id \
             FROM agent_authorizations WHERE id = $1",
        )
        .bind(auth_id)
        .bind(issued.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE agent_authorizations SET state = 'consumed', issued_key_id = $2 WHERE id = $1",
        )
        .bind(auth_id)
        .bind(issued.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE mcp_oauth_authorizations SET consumed_at = clock_timestamp() WHERE authorization_id = $1",
        )
        .bind(auth_id)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;

        let mut granted_scopes = vec!["mcp:tools".to_owned()];
        if invocation_allowed {
            granted_scopes.push("models:invoke".to_owned());
        }
        for cap in approved_capabilities {
            granted_scopes.push(cap);
        }
        Ok(McpOAuthToken {
            access_token: issued.token,
            expires_in: ttl,
            scope: granted_scopes.join(" "),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_uri_validation_allows_https_loopback_and_ide_schemes_and_blocks_unsafe() {
        for valid in [
            "https://claude.ai/api/mcp/auth_callback",
            "https://example.com:8443/oauth/callback",
            "http://127.0.0.1:42100/callback",
            "http://localhost:3000/oauth/cb",
            "http://[::1]:8765/cb",
            "cursor://anysphere.cursor-mcp/oauth/callback",
            "vscode://niu.niu-mcp/callback",
            "claude://oauth/callback",
        ] {
            assert!(valid_mcp_redirect_uri(valid), "expected valid: {valid}");
        }
        for invalid in [
            "",
            "http://example.com/callback",
            "http://10.0.0.1/callback",
            "javascript:alert(1)",
            "data:text/html,hi",
            "file:///etc/passwd",
            "https://example.com/cb#fragment",
            "https://user:pass@example.com/cb",
            "https://example.com/cb with space",
        ] {
            assert!(
                !valid_mcp_redirect_uri(invalid),
                "expected rejected: {invalid}"
            );
        }
    }

    #[test]
    fn redirect_uri_matching_supports_rfc8252_loopback_ephemeral_ports() {
        for (registered, requested) in [
            (
                "https://claude.ai/api/mcp/auth_callback",
                "https://claude.ai/api/mcp/auth_callback",
            ),
            (
                "cursor://anysphere.cursor-mcp/oauth/callback",
                "cursor://anysphere.cursor-mcp/oauth/callback",
            ),
            (
                "http://127.0.0.1/callback",
                "http://127.0.0.1:54321/callback",
            ),
            (
                "http://127.0.0.1:43210/oauth/callback",
                "http://127.0.0.1:59999/oauth/callback",
            ),
            (
                "http://localhost/oauth/cb?mode=mcp",
                "http://localhost:51234/oauth/cb?mode=mcp",
            ),
            ("http://[::1]:8080/cb", "http://[::1]:52345/cb"),
        ] {
            assert!(
                mcp_redirect_uri_matches(registered, requested),
                "expected match: registered={registered} requested={requested}"
            );
        }
        for (registered, requested) in [
            ("http://127.0.0.1/callback", "http://127.0.0.1:54321/other"),
            (
                "http://127.0.0.1/callback",
                "http://127.0.0.1:54321/callback?extra=1",
            ),
            (
                "http://127.0.0.1/callback",
                "http://localhost:54321/callback",
            ),
            (
                "http://127.0.0.1/callback",
                "http://127.0.0.1:54321/callback#frag",
            ),
            ("https://example.com:8443/cb", "https://example.com:9443/cb"),
            (
                "http://127.0.0.1/callback",
                "https://127.0.0.1:54321/callback",
            ),
            (
                "cursor://anysphere.cursor-mcp/oauth/callback",
                "cursor://anysphere.cursor-mcp/other",
            ),
        ] {
            assert!(
                !mcp_redirect_uri_matches(registered, requested),
                "expected mismatch: registered={registered} requested={requested}"
            );
        }
    }

    #[test]
    fn pkce_s256_matches_rfc7636_test_vector() {
        // RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(valid_pkce_code_verifier(verifier));
        assert!(valid_pkce_code_challenge(expected));
        assert_eq!(compute_pkce_s256_challenge(verifier), expected);
    }
}
