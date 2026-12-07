//! MCP 2025-03-26 OAuth 2.1 + PKCE + Dynamic Client Registration endpoints.
//!
//! Exposes:
//! - `GET /.well-known/oauth-protected-resource` (RFC 9728)
//! - `GET /.well-known/oauth-protected-resource/mcp` (RFC 9728 resource-specific path)
//! - `GET /.well-known/oauth-authorization-server` (RFC 8414)
//! - `POST /oauth/register` (RFC 7591 public PKCE client registration)
//! - `GET /oauth/authorize` (OAuth 2.1 authorization code + S256 PKCE bridged to `/connect`)
//! - `POST /oauth/token` (OAuth 2.1 token exchange issuing scoped workspace `niu_...` Bearer keys)
//!
//! Direct `Authorization: Bearer niu_...` and `x-niu-api-key` authentication on `/mcp`
//! remain completely unchanged for headless coding agents and CI workflows.

use axum::{
    Json,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::state::AppState;

const SUPPORTED_SCOPES: &[&str] = &[
    "mcp:tools",
    "models:invoke",
    "pools:read",
    "pools:write",
    "events:read",
    "events:write",
    "evaluations:read",
    "evaluations:write",
    "activity:read",
];

fn cache_public_metadata(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    response
}

fn cache_no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

fn oauth_error_json(status: StatusCode, error: &str, description: &str) -> Response {
    cache_no_store(
        (
            status,
            Json(json!({
                "error": error,
                "error_description": description,
            })),
        )
            .into_response(),
    )
}

fn redirect_302(location: &str) -> Response {
    let mut response = StatusCode::FOUND.into_response();
    if let Ok(val) = HeaderValue::from_str(location) {
        response.headers_mut().insert(header::LOCATION, val);
    }
    cache_no_store(response)
}

fn oauth_redirect_error(
    redirect_uri: &str,
    error: &str,
    description: &str,
    state: Option<&str>,
) -> Response {
    if let Ok(mut parsed) = Url::parse(redirect_uri) {
        {
            let mut pairs = parsed.query_pairs_mut();
            pairs.append_pair("error", error);
            pairs.append_pair("error_description", description);
            if let Some(state) = state {
                pairs.append_pair("state", state);
            }
        }
        return redirect_302(parsed.as_str());
    }
    oauth_error_json(StatusCode::BAD_REQUEST, error, description)
}

fn protected_resource_document(origin: &str) -> Value {
    json!({
        "resource": format!("{origin}/mcp"),
        "authorization_servers": [origin],
        "bearer_methods_supported": ["header"],
        "scopes_supported": SUPPORTED_SCOPES,
        "resource_documentation": format!("{origin}/docs/guides/mcp/"),
    })
}

/// ```openapi
/// {
///   "path": "/.well-known/oauth-protected-resource",
///   "method": "get",
///   "operation": {
///     "operationId": "getOAuthProtectedResourceMetadata",
///     "summary": "RFC 9728 OAuth 2.0 Protected Resource Metadata for hosted MCP",
///     "description": "Publishes RFC 9728 protected-resource discovery metadata for the hosted Niu Streamable HTTP MCP server (/mcp), enabling 1-click OAuth 2.1 + PKCE login from MCP clients such as Claude Desktop, Cursor, and VS Code while keeping direct Bearer API key authentication supported.",
///     "security": [],
///     "responses": {
///       "200": {
///         "description": "Protected resource metadata document",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["resource", "authorization_servers", "bearer_methods_supported", "scopes_supported"],
///               "properties": {
///                 "resource": { "type": "string", "format": "uri" },
///                 "authorization_servers": { "type": "array", "items": { "type": "string", "format": "uri" } },
///                 "bearer_methods_supported": { "type": "array", "items": { "type": "string" } },
///                 "scopes_supported": { "type": "array", "items": { "type": "string" } },
///                 "resource_documentation": { "type": "string", "format": "uri" }
///               }
///             }
///           }
///         }
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn protected_resource_metadata(headers: HeaderMap) -> Response {
    let origin = super::mcp::public_origin(&headers);
    cache_public_metadata(Json(protected_resource_document(&origin)).into_response())
}

/// ```openapi
/// {
///   "path": "/.well-known/oauth-protected-resource/mcp",
///   "method": "get",
///   "operation": {
///     "operationId": "getMcpOAuthProtectedResourceMetadata",
///     "summary": "RFC 9728 path-scoped OAuth Protected Resource Metadata for /mcp",
///     "description": "Path-scoped RFC 9728 protected-resource metadata endpoint corresponding directly to the hosted /mcp resource.",
///     "security": [],
///     "responses": {
///       "200": {
///         "description": "Protected resource metadata document",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["resource", "authorization_servers", "bearer_methods_supported", "scopes_supported"],
///               "properties": {
///                 "resource": { "type": "string", "format": "uri" },
///                 "authorization_servers": { "type": "array", "items": { "type": "string", "format": "uri" } },
///                 "bearer_methods_supported": { "type": "array", "items": { "type": "string" } },
///                 "scopes_supported": { "type": "array", "items": { "type": "string" } },
///                 "resource_documentation": { "type": "string", "format": "uri" }
///               }
///             }
///           }
///         }
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn protected_resource_metadata_mcp(headers: HeaderMap) -> Response {
    protected_resource_metadata(headers).await
}

/// ```openapi
/// {
///   "path": "/.well-known/oauth-authorization-server",
///   "method": "get",
///   "operation": {
///     "operationId": "getOAuthAuthorizationServerMetadata",
///     "summary": "RFC 8414 OAuth 2.0 Authorization Server Metadata for hosted MCP",
///     "description": "Publishes RFC 8414 OAuth 2.1 authorization server metadata for MCP clients, advertising /oauth/authorize, /oauth/token, /oauth/register, and mandatory S256 PKCE.",
///     "security": [],
///     "responses": {
///       "200": {
///         "description": "Authorization server metadata document",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["issuer", "authorization_endpoint", "token_endpoint", "registration_endpoint", "response_types_supported", "grant_types_supported", "code_challenge_methods_supported"],
///               "properties": {
///                 "issuer": { "type": "string", "format": "uri" },
///                 "authorization_endpoint": { "type": "string", "format": "uri" },
///                 "token_endpoint": { "type": "string", "format": "uri" },
///                 "registration_endpoint": { "type": "string", "format": "uri" },
///                 "response_types_supported": { "type": "array", "items": { "type": "string" } },
///                 "response_modes_supported": { "type": "array", "items": { "type": "string" } },
///                 "grant_types_supported": { "type": "array", "items": { "type": "string" } },
///                 "token_endpoint_auth_methods_supported": { "type": "array", "items": { "type": "string" } },
///                 "code_challenge_methods_supported": { "type": "array", "items": { "type": "string" } },
///                 "scopes_supported": { "type": "array", "items": { "type": "string" } },
///                 "service_documentation": { "type": "string", "format": "uri" }
///               }
///             }
///           }
///         }
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn authorization_server_metadata(headers: HeaderMap) -> Response {
    let origin = super::mcp::public_origin(&headers);
    cache_public_metadata(
        Json(json!({
            "issuer": origin,
            "authorization_endpoint": format!("{origin}/oauth/authorize"),
            "token_endpoint": format!("{origin}/oauth/token"),
            "registration_endpoint": format!("{origin}/oauth/register"),
            "response_types_supported": ["code"],
            "response_modes_supported": ["query"],
            "grant_types_supported": ["authorization_code"],
            "token_endpoint_auth_methods_supported": ["none"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": SUPPORTED_SCOPES,
            "service_documentation": format!("{origin}/docs/guides/mcp/"),
        }))
        .into_response(),
    )
}

#[derive(Deserialize)]
pub(in crate::web) struct RegisterClientRequest {
    #[serde(default)]
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    #[serde(default)]
    grant_types: Option<Vec<String>>,
    #[serde(default)]
    response_types: Option<Vec<String>>,
    #[serde(default)]
    token_endpoint_auth_method: Option<String>,
}

/// ```openapi
/// {
///   "path": "/oauth/register",
///   "method": "post",
///   "operation": {
///     "operationId": "registerMcpOAuthClient",
///     "summary": "RFC 7591 Dynamic Client Registration for public PKCE MCP clients",
///     "description": "Registers a public OAuth 2.1 PKCE client for connecting to Niu's hosted MCP endpoint. Accepts HTTPS, RFC 8252 loopback HTTP (localhost / 127.0.0.1 / [::1]), and native IDE URI schemes. Rate-limited per trusted source IP. No grants or credentials are issued by registration.",
///     "security": [],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": ["redirect_uris"],
///             "properties": {
///               "client_name": { "type": "string", "minLength": 1, "maxLength": 80 },
///               "redirect_uris": { "type": "array", "minItems": 1, "maxItems": 8, "items": { "type": "string" } },
///               "grant_types": { "type": "array", "items": { "type": "string" } },
///               "response_types": { "type": "array", "items": { "type": "string" } },
///               "token_endpoint_auth_method": { "type": "string", "enum": ["none"] }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "201": {
///         "description": "Client registered",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["client_id", "client_name", "redirect_uris", "grant_types", "response_types", "token_endpoint_auth_method", "client_id_issued_at"],
///               "properties": {
///                 "client_id": { "type": "string" },
///                 "client_name": { "type": "string" },
///                 "redirect_uris": { "type": "array", "items": { "type": "string" } },
///                 "grant_types": { "type": "array", "items": { "type": "string" } },
///                 "response_types": { "type": "array", "items": { "type": "string" } },
///                 "token_endpoint_auth_method": { "type": "string" },
///                 "client_id_issued_at": { "type": "integer", "format": "int64" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid client metadata or disallowed redirect URI" },
///       "429": { "description": "Registration rate limit reached" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn register_client(
    State(state): State<AppState>,
    Json(input): Json<RegisterClientRequest>,
) -> Response {
    let source = crate::request_source::current_ip().map_or("unknown".into(), |ip| ip.to_string());
    match state
        .store
        .admit_member_password_login(&format!("mcp-oauth-reg-{source}@niu.internal"))
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return oauth_error_json(
                StatusCode::TOO_MANY_REQUESTS,
                "slow_down",
                "Too many client registrations from this address; try again shortly",
            );
        }
        Err(_) => {
            return oauth_error_json(
                StatusCode::SERVICE_UNAVAILABLE,
                "server_error",
                "Registration service is temporarily unavailable",
            );
        }
    }

    if input
        .token_endpoint_auth_method
        .as_deref()
        .is_some_and(|m| m != "none")
    {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "Only public PKCE clients (token_endpoint_auth_method='none') are supported",
        );
    }
    if input
        .grant_types
        .as_ref()
        .is_some_and(|g| !g.iter().any(|item| item == "authorization_code"))
    {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "grant_types must include authorization_code",
        );
    }
    if input
        .response_types
        .as_ref()
        .is_some_and(|r| !r.iter().any(|item| item == "code"))
    {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "response_types must include code",
        );
    }

    let client_name = input
        .client_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("MCP Client");

    match state
        .store
        .register_mcp_oauth_client(client_name, &input.redirect_uris)
        .await
    {
        Ok(client) => cache_no_store(
            (
                StatusCode::CREATED,
                Json(json!({
                    "client_id": client.client_id,
                    "client_name": client.client_name,
                    "redirect_uris": client.redirect_uris,
                    "grant_types": ["authorization_code"],
                    "response_types": ["code"],
                    "token_endpoint_auth_method": client.token_endpoint_auth_method,
                    "client_id_issued_at": client.client_id_issued_at,
                })),
            )
                .into_response(),
        ),
        Err(niu_storage::StoreError::InvalidKey) => oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "Provide a printable client_name (1-80 characters) and 1-8 valid HTTPS, loopback HTTP, or native IDE redirect_uris without fragments",
        ),
        Err(_) => oauth_error_json(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_error",
            "Could not register OAuth client",
        ),
    }
}

#[derive(Deserialize)]
pub(in crate::web) struct AuthorizeQuery {
    #[serde(default)]
    response_type: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
    #[serde(default)]
    code_challenge: Option<String>,
    #[serde(default)]
    code_challenge_method: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    resource: Option<String>,
}

fn parse_requested_capabilities(scope: Option<&str>) -> Vec<String> {
    let mut caps = Vec::new();
    let Some(scope) = scope else {
        return caps;
    };
    for token in scope.split_whitespace() {
        if matches!(
            token,
            "pools:read"
                | "pools:write"
                | "events:read"
                | "events:write"
                | "evaluations:read"
                | "evaluations:write"
                | "activity:read"
        ) && !caps.iter().any(|existing| existing == token)
        {
            caps.push(token.to_owned());
        }
    }
    caps
}

/// ```openapi
/// {
///   "path": "/oauth/authorize",
///   "method": "get",
///   "operation": {
///     "operationId": "authorizeMcpOAuthClient",
///     "summary": "OAuth 2.1 authorization endpoint bridged to Niu /connect review",
///     "description": "Validates the registered public MCP client, exact redirect_uri, and S256 PKCE code_challenge, creates a scoped 10-minute /connect authorization request, and redirects the browser to /connect?code=<USER_CODE> for explicit human workspace/model approval.",
///     "security": [],
///     "parameters": [
///       { "name": "response_type", "in": "query", "required": true, "schema": { "type": "string", "enum": ["code"] } },
///       { "name": "client_id", "in": "query", "required": true, "schema": { "type": "string" } },
///       { "name": "redirect_uri", "in": "query", "required": true, "schema": { "type": "string", "format": "uri" } },
///       { "name": "code_challenge", "in": "query", "required": true, "schema": { "type": "string" } },
///       { "name": "code_challenge_method", "in": "query", "required": true, "schema": { "type": "string", "enum": ["S256"] } },
///       { "name": "state", "in": "query", "required": false, "schema": { "type": "string" } },
///       { "name": "scope", "in": "query", "required": false, "schema": { "type": "string" } },
///       { "name": "resource", "in": "query", "required": false, "schema": { "type": "string", "format": "uri" } }
///     ],
///     "responses": {
///       "302": { "description": "Redirects browser to /connect?code=<USER_CODE> for human consent or returns an OAuth error redirect to the verified redirect_uri." },
///       "400": { "description": "Unknown client_id or unregistered redirect_uri (never redirected)." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn authorize(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthorizeQuery>,
) -> Response {
    let Some(client_id) = query
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Missing required client_id parameter",
        );
    };
    let Some(redirect_uri) = query
        .redirect_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Missing required redirect_uri parameter",
        );
    };

    // Never redirect before client_id and exact redirect_uri match are verified!
    let client = match state.store.lookup_mcp_oauth_client(client_id).await {
        Ok(Some(client)) => client,
        Ok(None) => {
            return oauth_error_json(
                StatusCode::BAD_REQUEST,
                "invalid_client",
                "Unknown client_id; register via POST /oauth/register first",
            );
        }
        Err(_) => {
            return oauth_error_json(
                StatusCode::SERVICE_UNAVAILABLE,
                "server_error",
                "Authorization service is temporarily unavailable",
            );
        }
    };
    if !client
        .redirect_uris
        .iter()
        .any(|u| niu_storage::mcp_redirect_uri_matches(u, redirect_uri))
    {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "redirect_uri does not match any registered URI for this client",
        );
    }

    let oauth_state = query.state.as_deref().filter(|s| !s.is_empty());
    if query.response_type.as_deref() != Some("code") {
        return oauth_redirect_error(
            redirect_uri,
            "unsupported_response_type",
            "Only response_type=code is supported",
            oauth_state,
        );
    }
    if query.code_challenge_method.as_deref() != Some("S256") {
        return oauth_redirect_error(
            redirect_uri,
            "invalid_request",
            "PKCE S256 (code_challenge_method=S256) is required",
            oauth_state,
        );
    }
    let Some(code_challenge) = query
        .code_challenge
        .as_deref()
        .filter(|c| niu_storage::valid_pkce_code_challenge(c))
    else {
        return oauth_redirect_error(
            redirect_uri,
            "invalid_request",
            "Missing or invalid PKCE code_challenge",
            oauth_state,
        );
    };

    // Validate optional RFC 8707 resource indicator against this origin's /mcp resource.
    if let Some(resource) = query
        .resource
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let origin = super::mcp::public_origin(&headers);
        let expected_mcp = format!("{origin}/mcp");
        let trimmed = resource.trim_end_matches('/');
        if trimmed != origin && trimmed != expected_mcp {
            return oauth_redirect_error(
                redirect_uri,
                "invalid_target",
                "Requested resource does not match this Niu MCP endpoint",
                oauth_state,
            );
        }
    }

    let source = crate::request_source::current_ip().map_or("unknown".into(), |ip| ip.to_string());
    if !matches!(
        state
            .store
            .admit_member_password_login(&format!("mcp-oauth-auth-{source}@niu.internal"))
            .await,
        Ok(true)
    ) {
        return oauth_redirect_error(
            redirect_uri,
            "temporarily_unavailable",
            "Too many authorization requests; try again shortly",
            oauth_state,
        );
    }

    let capabilities = parse_requested_capabilities(query.scope.as_deref());
    match state
        .store
        .create_mcp_oauth_authorization(
            client_id,
            redirect_uri,
            oauth_state,
            query.scope.as_deref(),
            query.resource.as_deref(),
            code_challenge,
            &capabilities,
        )
        .await
    {
        Ok(user_code) => {
            let destination = format!("/connect?code={user_code}");
            redirect_302(&destination)
        }
        Err(_) => oauth_redirect_error(
            redirect_uri,
            "invalid_request",
            "Could not create authorization request",
            oauth_state,
        ),
    }
}

#[derive(Deserialize)]
pub(in crate::web) struct TokenRequest {
    #[serde(default)]
    grant_type: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    code_verifier: Option<String>,
}

/// ```openapi
/// {
///   "path": "/oauth/token",
///   "method": "post",
///   "operation": {
///     "operationId": "exchangeMcpOAuthToken",
///     "summary": "OAuth 2.1 PKCE authorization code exchange for hosted MCP",
///     "description": "Exchanges a single-use authorization code approved on /connect and its matching PKCE S256 code_verifier for a scoped workspace Niu Bearer credential. Accepts both application/x-www-form-urlencoded and application/json request bodies.",
///     "security": [],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/x-www-form-urlencoded": {
///           "schema": {
///             "type": "object",
///             "required": ["grant_type", "code", "redirect_uri", "client_id", "code_verifier"],
///             "properties": {
///               "grant_type": { "type": "string", "enum": ["authorization_code"] },
///               "code": { "type": "string" },
///               "redirect_uri": { "type": "string", "format": "uri" },
///               "client_id": { "type": "string" },
///               "code_verifier": { "type": "string" }
///             }
///           }
///         },
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": ["grant_type", "code", "redirect_uri", "client_id", "code_verifier"],
///             "properties": {
///               "grant_type": { "type": "string", "enum": ["authorization_code"] },
///               "code": { "type": "string" },
///               "redirect_uri": { "type": "string", "format": "uri" },
///               "client_id": { "type": "string" },
///               "code_verifier": { "type": "string" }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Scoped workspace Bearer access token issued",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["access_token", "token_type", "scope"],
///               "properties": {
///                 "access_token": { "type": "string" },
///                 "token_type": { "type": "string", "const": "Bearer" },
///                 "expires_in": { "type": "integer", "format": "int64" },
///                 "scope": { "type": "string" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid grant, PKCE mismatch, expired/replayed code, or unsupported grant_type" }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
fn parse_form_token_request(body: &[u8]) -> Option<TokenRequest> {
    if body.is_empty() {
        return None;
    }
    let mut req = TokenRequest {
        grant_type: None,
        code: None,
        redirect_uri: None,
        client_id: None,
        code_verifier: None,
    };
    let mut saw_any = false;
    for (k, v) in url::form_urlencoded::parse(body) {
        saw_any = true;
        match k.as_ref() {
            "grant_type" => req.grant_type = Some(v.into_owned()),
            "code" => req.code = Some(v.into_owned()),
            "redirect_uri" => req.redirect_uri = Some(v.into_owned()),
            "client_id" => req.client_id = Some(v.into_owned()),
            "code_verifier" => req.code_verifier = Some(v.into_owned()),
            _ => {}
        }
    }
    saw_any.then_some(req)
}

pub(in crate::web) async fn token(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();

    let parsed: Option<TokenRequest> = if content_type.starts_with("application/json") {
        serde_json::from_slice(&body).ok()
    } else if content_type.starts_with("application/x-www-form-urlencoded") {
        parse_form_token_request(&body)
    } else {
        serde_json::from_slice(&body)
            .ok()
            .or_else(|| parse_form_token_request(&body))
    };
    let Some(req) = parsed else {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Malformed OAuth token request body",
        );
    };

    if req.grant_type.as_deref() != Some("authorization_code") {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "Only grant_type=authorization_code is supported",
        );
    }

    let (Some(code), Some(redirect_uri), Some(client_id), Some(code_verifier)) = (
        req.code.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        req.redirect_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        req.client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        req.code_verifier
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) else {
        return oauth_error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "code, redirect_uri, client_id, and code_verifier are all required",
        );
    };

    match state
        .store
        .exchange_mcp_oauth_code(client_id, redirect_uri, code, code_verifier)
        .await
    {
        Ok(issued) => {
            let mut payload = json!({
                "access_token": issued.access_token,
                "token_type": "Bearer",
                "scope": issued.scope,
            });
            if let Some(expires_in) = issued.expires_in {
                payload["expires_in"] = json!(expires_in);
            }
            cache_no_store((StatusCode::OK, Json(payload)).into_response())
        }
        Err(niu_storage::StoreError::Unauthorized | niu_storage::StoreError::InvalidKey) => {
            oauth_error_json(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "Authorization code is invalid, expired, already used, or failed PKCE verification",
            )
        }
        Err(_) => oauth_error_json(
            StatusCode::SERVICE_UNAVAILABLE,
            "server_error",
            "Token exchange temporarily unavailable",
        ),
    }
}
