//! Hosted stateless Streamable HTTP Model Context Protocol (MCP) endpoint (`/mcp`).
//!
//! Implements the MCP Streamable HTTP transport (`2025-03-26`, `2025-06-18`, and
//! `2024-11-05` compatibility) directly on the Niu gateway so coding agents can
//! connect with zero local installation using standard workspace API keys
//! (`Authorization: Bearer niu_...` or `x-niu-api-key`).
//!
//! Every authenticated tool and resource call dispatches in-process through
//! Niu's own REST router with the caller's exact headers, guaranteeing identical
//! authentication, IP allowlists, model grants, protocol scopes, guardrails,
//! rate/concurrency/spending limits, and commercial-boundary sanitization.

use std::collections::BTreeSet;
use std::time::Instant;

use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use crate::state::AppState;

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_BATCH_MESSAGES: usize = 20;
const MAX_INTERNAL_RESPONSE_BYTES: usize = crate::customer_response::MAX_ENVELOPED_BYTES;
const MAX_COMPARE_MODELS: usize = 5;

const TOOLSET_CORE: &str = "core";
const TOOLSET_NATIVE_PROTOCOLS: &str = "native_protocols";
const TOOLSET_VIDEO: &str = "video";
const TOOLSET_POOLS: &str = "pools";
const TOOLSET_EVALUATIONS: &str = "evaluations";
const TOOLSET_EVENTS: &str = "events";

const ALL_TOOLSETS: &[&str] = &[
    TOOLSET_CORE,
    TOOLSET_NATIVE_PROTOCOLS,
    TOOLSET_VIDEO,
    TOOLSET_POOLS,
    TOOLSET_EVALUATIONS,
    TOOLSET_EVENTS,
];

#[derive(Debug, Default, Deserialize)]
pub(in crate::web) struct McpQuery {
    #[serde(default)]
    pub toolsets: Option<String>,
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub discovery: Option<String>,
}

/// ```openapi
/// {
///   "path": "/mcp",
///   "method": "post",
///   "operation": {
///     "operationId": "mcpStreamableHttp",
///     "summary": "Hosted Streamable HTTP Model Context Protocol (MCP) JSON-RPC endpoint",
///     "description": "Zero-install stateless MCP Streamable HTTP endpoint (protocol versions 2025-06-18, 2025-03-26, 2024-11-05). By default, unauthenticated requests return HTTP 401 with an RFC 9728 WWW-Authenticate Bearer challenge pointing at /.well-known/oauth-protected-resource so MCP clients (Cursor, Claude Desktop, VS Code, Claude Code) initiate 1-click OAuth 2.1 + PKCE automatically. Headless agents can also authenticate directly via Authorization: Bearer niu_... or x-niu-api-key. Pass ?discovery=public (or header X-Niu-Mcp-Public-Discovery: 1) to allow unauthenticated metadata discovery (initialize, tools/list, connect_guide, list_catalog_models) while still challenging protected workspace tool/resource calls with HTTP 401. Pass ?toolsets=all or X-Niu-Mcp-Toolsets: all to expose Tier-2 toolsets (native_protocols, video, pools, evaluations, events) alongside core tools.",
///     "security": [
///       { "bearerAuth": [] },
///       { "niuApiKeyAuth": [] },
///       {}
///     ],
///     "parameters": [
///       {
///         "name": "toolsets",
///         "in": "query",
///         "required": false,
///         "description": "Comma-separated MCP toolsets to advertise in tools/list (core, native_protocols, video, pools, evaluations, events, or all). Defaults to core.",
///         "schema": { "type": "string" }
///       },
///       {
///         "name": "discovery",
///         "in": "query",
///         "required": false,
///         "description": "Set to `public` to allow unauthenticated metadata discovery (initialize, tools/list, connect_guide, list_catalog_models). Protected tools and resources still return HTTP 401 with an OAuth 2.1 WWW-Authenticate challenge.",
///         "schema": { "type": "string", "enum": ["public"] }
///       },
///       {
///         "name": "auth",
///         "in": "query",
///         "required": false,
///         "description": "Optional explicit authentication mode (`oauth` or `required`). Authentication is required by default unless `discovery=public` is set.",
///         "schema": { "type": "string", "enum": ["oauth", "required"] }
///       },
///       {
///         "name": "MCP-Protocol-Version",
///         "in": "header",
///         "required": false,
///         "description": "Negotiated MCP protocol version (e.g. 2025-03-26 or 2025-06-18).",
///         "schema": { "type": "string" }
///       },
///       {
///         "name": "X-Niu-Mcp-Toolsets",
///         "in": "header",
///         "required": false,
///         "description": "Optional header alternative to the toolsets query parameter.",
///         "schema": { "type": "string" }
///       },
///       {
///         "name": "X-Niu-Mcp-Public-Discovery",
///         "in": "header",
///         "required": false,
///         "description": "Set to `1` or `true` as a header alternative to ?discovery=public.",
///         "schema": { "type": "string" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "oneOf": [
///               { "type": "object" },
///               { "type": "array", "items": { "type": "object" } }
///             ]
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "JSON-RPC 2.0 response object or batch response array.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "oneOf": [
///                 { "type": "object" },
///                 { "type": "array", "items": { "type": "object" } }
///               ]
///             }
///           }
///         }
///       },
///       "202": {
///         "description": "Accepted JSON-RPC notification(s) requiring no response payload."
///       },
///       "400": {
///         "description": "Malformed JSON or invalid MCP request payload."
///       },
///       "401": {
///         "description": "Authentication required or invalid token. Includes RFC 9728 WWW-Authenticate Bearer challenge with resource_metadata pointing to /.well-known/oauth-protected-resource."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn handle_post(
    State(state): State<AppState>,
    Query(query): Query<McpQuery>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let toolsets = resolve_toolsets(&query, &headers);
    let negotiated_header = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .filter(|v| SUPPORTED_PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);

    let authenticated = has_caller_auth(&headers);
    let public_discovery = allows_public_discovery(&query, &headers);
    if !authenticated && !public_discovery {
        return mcp_unauthorized_response(&headers, negotiated_header, None);
    }
    if authenticated
        && state
            .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
            .await
            .is_err()
    {
        return mcp_unauthorized_response(&headers, negotiated_header, Some("invalid_token"));
    }

    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return mcp_json_response(
                StatusCode::OK,
                negotiated_header,
                rpc_error(Value::Null, -32700, "Parse error: invalid JSON"),
            );
        }
    };

    if !authenticated && rpc_payload_requires_auth(&parsed) {
        return mcp_unauthorized_response(&headers, negotiated_header, None);
    }

    match parsed {
        Value::Object(_) => {
            let mut negotiated = negotiated_header.to_owned();
            match dispatch_message(&state, &headers, &toolsets, parsed, &mut negotiated).await {
                Some(reply) => mcp_json_response(StatusCode::OK, &negotiated, reply),
                None => mcp_accepted_response(&negotiated),
            }
        }
        Value::Array(items) => {
            if items.is_empty() {
                return mcp_json_response(
                    StatusCode::OK,
                    negotiated_header,
                    rpc_error(Value::Null, -32600, "Invalid request: empty batch"),
                );
            }
            if items.len() > MAX_BATCH_MESSAGES {
                return mcp_json_response(
                    StatusCode::BAD_REQUEST,
                    negotiated_header,
                    rpc_error(
                        Value::Null,
                        -32600,
                        &format!("Batch size exceeds maximum of {MAX_BATCH_MESSAGES}"),
                    ),
                );
            }
            let mut negotiated = negotiated_header.to_owned();
            let mut responses = Vec::new();
            for item in items {
                if let Some(reply) =
                    dispatch_message(&state, &headers, &toolsets, item, &mut negotiated).await
                {
                    responses.push(reply);
                }
            }
            if responses.is_empty() {
                mcp_accepted_response(&negotiated)
            } else {
                mcp_json_response(StatusCode::OK, &negotiated, Value::Array(responses))
            }
        }
        _ => mcp_json_response(
            StatusCode::OK,
            negotiated_header,
            rpc_error(Value::Null, -32600, "Invalid request"),
        ),
    }
}

/// ```openapi
/// {
///   "path": "/mcp",
///   "method": "delete",
///   "operation": {
///     "operationId": "mcpCloseSession",
///     "summary": "Stateless Streamable HTTP MCP session termination",
///     "description": "Acknowledges MCP Streamable HTTP session termination cleanly with HTTP 204. The hosted Niu MCP endpoint is stateless and does not retain server-side sessions.",
///     "security": [
///       {},
///       { "bearerAuth": [] },
///       { "niuApiKeyAuth": [] }
///     ],
///     "responses": {
///       "204": {
///         "description": "Session acknowledged as closed."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn handle_delete() -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(in crate::web) async fn handle_get(
    State(state): State<AppState>,
    Query(query): Query<McpQuery>,
    headers: HeaderMap,
) -> Response {
    let negotiated_header = headers
        .get("mcp-protocol-version")
        .and_then(|v| v.to_str().ok())
        .filter(|v| SUPPORTED_PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);
    let authenticated = has_caller_auth(&headers);
    if !authenticated && !allows_public_discovery(&query, &headers) {
        return mcp_unauthorized_response(&headers, negotiated_header, None);
    }
    if authenticated
        && state
            .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
            .await
            .is_err()
    {
        return mcp_unauthorized_response(&headers, negotiated_header, Some("invalid_token"));
    }
    let mut response = (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({
            "error": {
                "message": "The hosted Niu MCP endpoint is stateless Streamable HTTP; send JSON-RPC requests via POST /mcp.",
                "type": "method_not_allowed",
                "code": 405
            }
        })),
    )
        .into_response();
    response.headers_mut().insert(
        header::ALLOW,
        HeaderValue::from_static("POST, DELETE, OPTIONS"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn allows_public_discovery(query: &McpQuery, headers: &HeaderMap) -> bool {
    if query
        .auth
        .as_deref()
        .is_some_and(|mode| matches!(mode.trim(), "oauth" | "required"))
    {
        return false;
    }
    query
        .discovery
        .as_deref()
        .map(str::trim)
        .is_some_and(|mode| mode.eq_ignore_ascii_case("public"))
        || headers
            .get("x-niu-mcp-public-discovery")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn rpc_message_requires_auth(message: &Value) -> bool {
    let Some(obj) = message.as_object() else {
        return false;
    };
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return false;
    };
    match method {
        "tools/call" => {
            let name = obj
                .get("params")
                .and_then(Value::as_object)
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str);
            !matches!(name, Some("connect_guide" | "list_catalog_models"))
        }
        "resources/read" => {
            let uri = obj
                .get("params")
                .and_then(Value::as_object)
                .and_then(|p| p.get("uri"))
                .and_then(Value::as_str)
                .map(str::trim);
            !matches!(uri, Some("niu://catalog/models" | "niu://branding"))
        }
        _ => false,
    }
}

fn rpc_payload_requires_auth(parsed: &Value) -> bool {
    match parsed {
        Value::Object(_) => rpc_message_requires_auth(parsed),
        Value::Array(items) => items.iter().any(rpc_message_requires_auth),
        _ => false,
    }
}

fn mcp_unauthorized_response(
    headers: &HeaderMap,
    protocol_version: &str,
    error: Option<&str>,
) -> Response {
    let origin = public_origin(headers);
    let metadata_url = format!("{origin}/.well-known/oauth-protected-resource");
    let challenge = match error {
        Some(err) => format!(
            "Bearer realm=\"niu-mcp\", resource_metadata=\"{metadata_url}\", error=\"{err}\""
        ),
        None => format!("Bearer realm=\"niu-mcp\", resource_metadata=\"{metadata_url}\""),
    };
    let mut response = mcp_json_response(
        StatusCode::UNAUTHORIZED,
        protocol_version,
        json!({
            "error": {
                "message": "Authentication required for Niu hosted MCP. Authenticate via OAuth 2.1 discovery (/.well-known/oauth-protected-resource) or pass Authorization: Bearer niu_...",
                "type": "authentication_error",
                "code": 401
            }
        }),
    );
    if let Ok(val) = HeaderValue::from_str(&challenge) {
        response.headers_mut().insert(header::WWW_AUTHENTICATE, val);
    }
    response
}

fn mcp_json_response(status: StatusCode, protocol_version: &str, payload: Value) -> Response {
    let mut response = (status, Json(payload)).into_response();
    if let Ok(val) = HeaderValue::from_str(protocol_version) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("mcp-protocol-version"), val);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn mcp_accepted_response(protocol_version: &str) -> Response {
    let mut response = StatusCode::ACCEPTED.into_response();
    if let Ok(val) = HeaderValue::from_str(protocol_version) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("mcp-protocol-version"), val);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize)]
struct ToolManifest {
    version: u32,
    groups: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(rename = "stdioOnly")]
    stdio_only: BTreeSet<String>,
}

static TOOL_MANIFEST: std::sync::LazyLock<Option<ToolManifest>> = std::sync::LazyLock::new(|| {
    serde_json::from_str::<ToolManifest>(include_str!("../../../../sdks/mcp/src/toolsets.json"))
        .ok()
        .filter(|m| m.version == 1)
});

fn enabled_tool(name: &str, enabled: &BTreeSet<String>) -> Result<(), String> {
    let manifest = TOOL_MANIFEST
        .as_ref()
        .ok_or("MCP tool manifest unavailable")?;
    if manifest.stdio_only.contains(name) {
        return Err("This tool requires the local stdio server".into());
    }
    let groups = manifest.groups.get(name).ok_or("Unknown tool")?;
    if !groups.iter().any(|g| enabled.contains(g)) {
        return Err(format!(
            "Tool is disabled. Enable toolsets {}",
            groups.join(" or ")
        ));
    }
    Ok(())
}

fn resolve_toolsets(query: &McpQuery, headers: &HeaderMap) -> BTreeSet<String> {
    let raw = query.toolsets.as_deref().or_else(|| {
        headers
            .get("x-niu-mcp-toolsets")
            .and_then(|v| v.to_str().ok())
    });
    let mut set = BTreeSet::new();
    match raw.map(str::trim).filter(|v| !v.is_empty()) {
        None => {
            set.insert(TOOLSET_CORE.to_owned());
        }
        Some(spec) => {
            for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let lower = part.to_ascii_lowercase();
                if lower == "routing" {
                    set.insert(TOOLSET_POOLS.to_owned());
                } else if lower == "all" || lower == "*" {
                    for &ts in ALL_TOOLSETS {
                        set.insert(ts.to_owned());
                    }
                } else if ALL_TOOLSETS.contains(&lower.as_str()) {
                    set.insert(lower);
                }
            }
            if set.is_empty() {
                set.insert(TOOLSET_CORE.to_owned());
            }
        }
    }
    set
}

struct RpcFailure {
    code: i64,
    message: String,
}

impl RpcFailure {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

fn is_valid_id(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Number(_))
}

async fn dispatch_message(
    state: &AppState,
    headers: &HeaderMap,
    toolsets: &BTreeSet<String>,
    message: Value,
    negotiated_version: &mut String,
) -> Option<Value> {
    let Some(obj) = message.as_object() else {
        return Some(rpc_error(Value::Null, -32600, "Invalid request"));
    };
    let jsonrpc_ok = obj.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
    let method = obj.get("method").and_then(Value::as_str);
    let id = obj.get("id").cloned();

    if !jsonrpc_ok || method.is_none() || id.as_ref().is_some_and(|v| !is_valid_id(v)) {
        let reply_id = id.filter(is_valid_id).unwrap_or(Value::Null);
        return Some(rpc_error(reply_id, -32600, "Invalid request"));
    }

    let Some(id) = id else {
        // JSON-RPC notification (e.g. notifications/initialized) -> no response payload.
        return None;
    };
    let method = method.unwrap_or_default();
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    let outcome = match method {
        "initialize" => {
            let result = handle_initialize(&params);
            if let Some(version) = result.get("protocolVersion").and_then(Value::as_str) {
                *negotiated_version = version.to_owned();
            }
            Ok(result)
        }
        "ping" | "logging/setLevel" => Ok(json!({})),
        "completion/complete" => Ok(json!({
            "completion": { "values": [], "total": 0, "hasMore": false }
        })),
        "tools/list" => Ok(json!({ "tools": tool_definitions(toolsets) })),
        "tools/call" => handle_tool_call(state, headers, &params, toolsets).await,
        "resources/list" => Ok(json!({ "resources": resource_definitions() })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": resource_templates() })),
        "resources/read" => handle_resource_read(state, headers, &params).await,
        "prompts/list" => Ok(json!({ "prompts": prompt_definitions() })),
        "prompts/get" => handle_prompt_get(&params),
        _ => Err(RpcFailure::new(
            -32601,
            format!("Method not found: {method}"),
        )),
    };

    Some(match outcome {
        Ok(result) => rpc_result(id, result),
        Err(err) => rpc_error(id, err.code, &err.message),
    })
}

fn handle_initialize(params: &Value) -> Value {
    let requested = params
        .as_object()
        .and_then(|o| o.get("protocolVersion"))
        .and_then(Value::as_str);
    let protocol_version = requested
        .filter(|v| SUPPORTED_PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);

    json!({
        "protocolVersion": protocol_version,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "subscribe": false, "listChanged": false },
            "prompts": { "listChanged": false }
        },
        "serverInfo": {
            "name": "niu",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Hosted Niu Streamable HTTP MCP server. Connect with 1-click OAuth 2.1 (PKCE + DCR via /.well-known/oauth-protected-resource) or pass `Authorization: Bearer niu_...` (or `x-niu-api-key`) on HTTP requests; pass `?discovery=public` for unauthenticated metadata/catalog inspection. Use `inspect_key`, `get_credits`, `list_models`, and `list_catalog_models` to discover workspace grants, balances, protocol capabilities, and customer pricing. Choose a callable model by capability. Use create_chat_completion or compare_models for chat_completions, generate_content for Gemini generate_content and create_image for image_generation. For responses or messages enable core,native_protocols. Inspect get_generation or list_recent_requests for usage and charges. By default `tools/list` exposes the lean `core` toolset; pass `?toolsets=all` (or `X-Niu-Mcp-Toolsets: all`) to list Tier-2 toolsets (`native_protocols`, `video`, `pools`, `evaluations`, `events`). Each model call is a billed Niu request; Niu never chooses or substitutes a model."
    })
}

pub(in crate::web) fn public_origin(headers: &HeaderMap) -> String {
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|v| matches!(*v, "http" | "https"))
        .unwrap_or("https");
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 253
                && v.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')
                })
        });
    match host {
        Some(host) => format!("{proto}://{host}"),
        None => "https://niu.io".to_owned(),
    }
}

fn has_caller_auth(headers: &HeaderMap) -> bool {
    headers.contains_key(header::AUTHORIZATION) || headers.contains_key("x-niu-api-key")
}

struct InternalResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
    raw_text: String,
}

async fn dispatch_internal(
    state: &AppState,
    caller_headers: &HeaderMap,
    method: Method,
    uri: &str,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> Result<InternalResponse, String> {
    let mut builder = Request::builder().method(method).uri(uri);
    for forward in [
        "authorization",
        "x-niu-api-key",
        "x-forwarded-for",
        "x-real-ip",
        "x-request-id",
        "x-niu-request-id",
    ] {
        if let Some(val) = caller_headers.get(forward) {
            builder = builder.header(forward, val.clone());
        }
    }
    for &(name, value) in extra_headers {
        builder = builder.header(name, value);
    }
    let req_body = match body {
        Some(payload) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(payload.to_string())
        }
        None => Body::empty(),
    };
    let request = builder
        .body(req_body)
        .map_err(|_| "Failed to construct internal gateway request".to_owned())?;

    let app = super::routes::router(state.clone());
    let response = app
        .oneshot(request)
        .await
        .map_err(|_| "Internal gateway dispatch failed".to_owned())?;
    let status = response.status();
    let resp_headers = response.headers().clone();
    let Ok(bytes) = to_bytes(response.into_body(), MAX_INTERNAL_RESPONSE_BYTES).await else {
        return Ok(InternalResponse {
            status: StatusCode::INSUFFICIENT_STORAGE,
            headers: resp_headers,
            body: json!({"error":{"message":"Response delivery incomplete. Check the original operation before retrying."}}),
            raw_text: String::new(),
        });
    };
    let parsed = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    let raw_text = if parsed.is_null() && !status.is_success() {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        String::new()
    };
    Ok(InternalResponse {
        status,
        headers: resp_headers,
        body: parsed,
        raw_text,
    })
}

fn tool_ok(payload: Value) -> Value {
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "isError": true,
        "content": [{ "type": "text", "text": message.into() }]
    })
}

fn internal_error_message(resp: &InternalResponse) -> String {
    let status = resp.status.as_u16();
    let msg = resp
        .body
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .or_else(|| resp.body.get("message").and_then(Value::as_str))
        .unwrap_or_else(|| {
            if resp.raw_text.trim().is_empty() {
                "Request failed"
            } else {
                resp.raw_text.trim()
            }
        });
    if status == 401 {
        format!(
            "HTTP 401: {msg}. Authenticate with `Authorization: Bearer niu_...` (or `x-niu-api-key`), or call `connect_guide`."
        )
    } else {
        format!("HTTP {status}: {msg}")
    }
}

fn require_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Argument `{key}` is required and must be a non-empty string"))
}

fn optional_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            Ok((!trimmed.is_empty()).then_some(trimmed))
        }
        Some(_) => Err(format!("Argument `{key}` must be a string")),
    }
}

fn parse_uuid_arg(raw: &str, label: &str) -> Result<Uuid, String> {
    Uuid::parse_str(raw.trim()).map_err(|_| format!("{label} must be a valid UUID"))
}

fn validate_slug_arg(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("{label} contains invalid characters"));
    }
    Ok(trimmed.to_owned())
}

fn format_nanos_decimal(nanos: i128) -> String {
    let negative = nanos < 0;
    let abs = nanos.unsigned_abs();
    let whole = abs / 1_000_000_000;
    let frac = abs % 1_000_000_000;
    let sign = if negative { "-" } else { "" };
    if frac == 0 {
        return format!("{sign}{whole}.00");
    }
    let frac_padded = format!("{frac:09}");
    let trimmed = frac_padded.trim_end_matches('0');
    let frac_display = if trimmed.len() < 2 {
        format!("{trimmed:0<2}")
    } else {
        trimmed.to_owned()
    };
    format!("{sign}{whole}.{frac_display}")
}

fn parse_nanos_value(value: &Value) -> Option<i128> {
    match value {
        Value::Number(n) => n.as_i64().map(i128::from),
        Value::String(s) => s.trim().parse::<i128>().ok(),
        _ => None,
    }
}

fn augment_credit_account(account: &mut Value) {
    if let Some(obj) = account.as_object_mut() {
        for (src, dst) in [
            ("posted_balance_nanos", "posted_balance"),
            ("balance_nanos", "balance"),
            ("available_nanos", "available"),
            ("reserved_nanos", "reserved"),
            ("outstanding_nanos", "outstanding"),
            ("credit_limit_nanos", "credit_limit"),
            ("spendable_nanos", "spendable"),
        ] {
            if let Some(nanos) = obj.get(src).and_then(parse_nanos_value) {
                obj.insert(dst.to_owned(), Value::String(format_nanos_decimal(nanos)));
            }
        }
    }
}

fn augment_credits_payload(mut payload: Value) -> Value {
    if let Some(accounts) = payload.get_mut("accounts").and_then(Value::as_array_mut) {
        for account in accounts {
            augment_credit_account(account);
        }
    }
    if let Some(data) = payload.get_mut("data") {
        if let Some(accounts) = data.as_array_mut() {
            for account in accounts {
                augment_credit_account(account);
            }
        } else if let Some(accounts) = data.get_mut("accounts").and_then(Value::as_array_mut) {
            for account in accounts {
                augment_credit_account(account);
            }
        }
    }
    payload
}

fn augment_generation_payload(mut payload: Value) -> Value {
    if let Some(obj) = payload.as_object_mut()
        && let Some(nanos) = obj.get("customer_charge_nanos").and_then(parse_nanos_value)
    {
        obj.insert(
            "customer_charge".to_owned(),
            Value::String(format_nanos_decimal(nanos)),
        );
    }
    payload
}

fn filter_models_payload(mut payload: Value, args: &Map<String, Value>) -> Value {
    let search = args
        .get("search")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let protocol = args
        .get("protocol")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let callable_only = args
        .get("callable_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 500) as usize);

    if let Some(data) = payload.get_mut("data").and_then(Value::as_array_mut) {
        data.retain(|item| {
            if let Some(ref needle) = search {
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if !id.contains(needle) && !name.contains(needle) {
                    return false;
                }
            }
            if callable_only && item.get("callable").and_then(Value::as_bool) != Some(true) {
                return false;
            }
            if let Some(ref proto) = protocol {
                let capability = match proto.as_str() {
                    "chat" => "chat_completions",
                    "image" => "image_generation",
                    name => name,
                };
                if item
                    .get("capabilities")
                    .and_then(|caps| caps.get(capability))
                    .and_then(Value::as_bool)
                    != Some(true)
                {
                    return false;
                }
            }
            true
        });
        if let Some(max) = limit {
            data.truncate(max);
        }
    }
    payload
}

async fn handle_tool_call(
    state: &AppState,
    headers: &HeaderMap,
    params: &Value,
    enabled: &BTreeSet<String>,
) -> Result<Value, RpcFailure> {
    let Some(obj) = params.as_object() else {
        return Err(RpcFailure::new(-32602, "tools/call requires a tool name"));
    };
    let Some(name) = obj
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    else {
        return Err(RpcFailure::new(-32602, "tools/call requires a tool name"));
    };
    let args = obj
        .get("arguments")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if let Err(e) = enabled_tool(name, enabled) {
        return Ok(tool_err(e));
    }
    let result = execute_tool(state, headers, name, &args).await;
    Ok(result)
}

async fn execute_tool(
    state: &AppState,
    headers: &HeaderMap,
    name: &str,
    args: &Map<String, Value>,
) -> Value {
    match name {
        "connect_guide" => {
            let origin = public_origin(headers);
            let authenticated = has_caller_auth(headers);
            tool_ok(json!({
                "authenticated_header_present": authenticated,
                "hosted_mcp_url": format!("{origin}/mcp"),
                "hosted_mcp_public_discovery_url": format!("{origin}/mcp?discovery=public"),
                "hosted_mcp_all_toolsets_url": format!("{origin}/mcp?toolsets=all"),
                "oauth_protected_resource_metadata": format!("{origin}/.well-known/oauth-protected-resource"),
                "oauth_authorization_server_metadata": format!("{origin}/.well-known/oauth-authorization-server"),
                "transport": "streamable_http",
                "oauth_1_click_clients": format!(
                    "Point Cursor, Claude Desktop, VS Code, or Claude Code at {origin}/mcp — unauthenticated requests return HTTP 401 with RFC 9728 WWW-Authenticate to trigger OAuth 2.1 + PKCE automatically."
                ),
                "claude_code_command": format!(
                    "claude mcp add --transport http niu {origin}/mcp"
                ),
                "claude_code_static_key_command": format!(
                    "claude mcp add --transport http niu {origin}/mcp --header \"Authorization: Bearer $NIU_API_KEY\""
                ),
                "cursor_or_mcp_json": {
                    "mcpServers": {
                        "niu": {
                            "url": format!("{origin}/mcp")
                        }
                    }
                },
                "local_stdio_alternative": "npx -y @niu-io/agent-connect login && npx -y @niu-io/mcp",
                "next_steps": [
                    "Connect directly to /mcp in any OAuth 2.1 MCP client (Cursor, Claude Desktop, VS Code, Claude Code) for 1-click browser approval via /connect.",
                    "For headless agents, pass `Authorization: Bearer niu_...` (or `x-niu-api-key`) on POST /mcp requests.",
                    "Call inspect_key, get_credits and list_models with callable_only=true to verify permissions, balances and protocol support.",
                    "Match chat_completions to create_chat_completion, generate_content to generate_content and image_generation to create_image. Use core,native_protocols for Responses and Messages. If no model matches, report the unavailable capability before spending."
                ]
            }))
        }
        "inspect_key" => call_simple_get(state, headers, "/v1/key", |v| v).await,
        "get_credits" => {
            call_simple_get(state, headers, "/v1/credits", augment_credits_payload).await
        }
        "list_models" => {
            let args_clone = args.clone();
            call_simple_get(state, headers, "/v1/models", move |v| {
                filter_models_payload(v, &args_clone)
            })
            .await
        }
        "list_catalog_models" => {
            let args_clone = args.clone();
            call_simple_get(state, headers, "/catalog/v1/models", move |v| {
                filter_models_payload(v, &args_clone)
            })
            .await
        }
        "get_generation" => {
            let id = match require_str(args, "id") {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            let encoded = match validate_slug_arg(id, "id") {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(
                state,
                headers,
                &format!("/v1/generations/{encoded}"),
                augment_generation_payload,
            )
            .await
        }
        "list_recent_requests" => {
            let mut params = Vec::new();
            if let Some(limit) = args.get("limit").and_then(Value::as_u64) {
                params.push(format!("limit={}", limit.clamp(1, 100)));
            }
            if let Ok(Some(model)) = optional_str(args, "model") {
                params.push(format!("model={}", urlencoding_simple(model)));
            }
            if let Ok(Some(task_id)) = optional_str(args, "task_id") {
                params.push(format!("task_id={}", urlencoding_simple(task_id)));
            }
            let uri = if params.is_empty() {
                "/v1/generations".to_owned()
            } else {
                format!("/v1/generations?{}", params.join("&"))
            };
            call_simple_get(state, headers, &uri, |v| v).await
        }
        "create_chat_completion" => handle_chat_completion(state, headers, args).await,
        "compare_models" => handle_compare_models(state, headers, args).await,
        "create_response" => {
            let mut body = Value::Object(args.clone());
            if require_str(args, "model").is_err() {
                return tool_err(
                    "Argument `model` is required (select an explicit model from `list_models`).",
                );
            }
            if let Some(obj) = body.as_object_mut() {
                obj.insert("stream".into(), Value::Bool(false));
            }
            call_inference_post(state, headers, "/v1/responses", body, args).await
        }
        "create_message" => {
            let mut body = Value::Object(args.clone());
            if require_str(args, "model").is_err() {
                return tool_err(
                    "Argument `model` is required (select an explicit model from `list_models`).",
                );
            }
            if let Some(obj) = body.as_object_mut() {
                obj.insert("stream".into(), Value::Bool(false));
            }
            call_inference_post(state, headers, "/v1/messages", body, args).await
        }
        "generate_content" => {
            let model = match require_str(args, "model") {
                Ok(m)
                    if m.len() <= 256
                        && !m.split('/').any(|part| matches!(part, "" | "." | "..")) =>
                {
                    m
                }
                _ => return tool_err("Provide a model from list_models"),
            };
            let encoded: String = url::form_urlencoded::byte_serialize(model.as_bytes())
                .collect::<String>()
                .replace('+', "%20");
            let mut body = args.clone();
            body.remove("model");
            call_inference_post(
                state,
                headers,
                &format!("/v1beta/models/{encoded}:generateContent"),
                Value::Object(body),
                args,
            )
            .await
        }
        "create_embeddings" => {
            if require_str(args, "model").is_err() {
                return tool_err(
                    "Argument `model` is required (select an explicit model from `list_models`).",
                );
            }
            call_inference_post(
                state,
                headers,
                "/v1/embeddings",
                Value::Object(args.clone()),
                args,
            )
            .await
        }
        "create_image" => {
            if require_str(args, "model").is_err() {
                return tool_err(
                    "Argument `model` is required (select an explicit model from `list_models`).",
                );
            }
            call_inference_post(
                state,
                headers,
                "/v1/images/generations",
                Value::Object(args.clone()),
                args,
            )
            .await
        }
        "list_video_models" => call_simple_get(state, headers, "/v1/video/models", |v| v).await,
        "estimate_video" => {
            if require_str(args, "model").is_err() {
                return tool_err("Argument `model` is required.");
            }
            call_simple_post(
                state,
                headers,
                "/v1/video/estimate",
                Value::Object(args.clone()),
            )
            .await
        }
        "create_video_job" => {
            if require_str(args, "model").is_err() {
                return tool_err("Argument `model` is required.");
            }
            call_simple_post(
                state,
                headers,
                "/v1/video/jobs",
                Value::Object(args.clone()),
            )
            .await
        }
        "list_video_jobs" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1, 100));
            let uri = match limit {
                Some(n) => format!("/v1/video/jobs?limit={n}"),
                None => "/v1/video/jobs".to_owned(),
            };
            call_simple_get(state, headers, &uri, |v| v).await
        }
        "get_video_job" => {
            let id = match require_str(args, "id").and_then(|v| parse_uuid_arg(v, "id")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(state, headers, &format!("/v1/video/jobs/{id}"), |v| v).await
        }
        "get_video_job_billing" => {
            let id = match require_str(args, "id").and_then(|v| parse_uuid_arg(v, "id")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(
                state,
                headers,
                &format!("/v1/video/jobs/{id}/billing"),
                |v| v,
            )
            .await
        }
        "get_video_job_results" => {
            let id = match require_str(args, "id").and_then(|v| parse_uuid_arg(v, "id")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(
                state,
                headers,
                &format!("/v1/video/jobs/{id}/results"),
                |v| v,
            )
            .await
        }
        "list_pools" => {
            let mut uri = "/v1/routing".to_owned();
            if args.contains_key("after") {
                let after =
                    match require_str(args, "after").and_then(|s| validate_slug_arg(s, "after")) {
                        Ok(s) => s,
                        Err(e) => return tool_err(e),
                    };
                uri.push_str(&format!("?after={after}"));
            }
            call_simple_get(state, headers, &uri, |v| v).await
        }
        "get_pool" => {
            let slug = match require_str(args, "slug").and_then(|v| validate_slug_arg(v, "slug")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(state, headers, &format!("/v1/routing/{slug}"), |v| v).await
        }
        "set_pool" | "preview_pool" => {
            let Some(configuration) = args.get("configuration").and_then(Value::as_object) else {
                return tool_err("A pool configuration is required");
            };
            let slug = match require_str(configuration, "slug")
                .and_then(|s| validate_slug_arg(s, "slug"))
            {
                Ok(s)
                    if s.len() <= 80
                        && s.split('-').all(|seg| {
                            !seg.is_empty()
                                && seg
                                    .bytes()
                                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                        }) =>
                {
                    s
                }
                _ => return tool_err("A readable pool slug is required"),
            };
            if configuration
                .get("revision")
                .and_then(Value::as_u64)
                .is_none()
            {
                return tool_err("A nonnegative pool revision is required");
            }
            if name == "preview_pool" {
                return call_simple_post(
                    state,
                    headers,
                    "/v1/routing/preview",
                    Value::Object(args.clone()),
                )
                .await;
            }
            match dispatch_internal(
                state,
                headers,
                Method::PUT,
                &format!("/v1/routing/{slug}"),
                Some(Value::Object(configuration.clone())),
                &[],
            )
            .await
            {
                Ok(resp) if resp.status.is_success() => tool_ok(resp.body),
                Ok(resp) => tool_err(internal_error_message(&resp)),
                Err(err) => tool_err(err),
            }
        }
        "list_evaluations" => call_simple_get(state, headers, "/v1/evaluations", |v| v).await,
        "get_evaluation" => {
            let slug = match require_str(args, "slug").and_then(|v| validate_slug_arg(v, "slug")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(state, headers, &format!("/v1/evaluations/{slug}"), |v| v).await
        }
        "list_evaluation_runs" => {
            let slug = match require_str(args, "slug").and_then(|v| validate_slug_arg(v, "slug")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(
                state,
                headers,
                &format!("/v1/evaluations/{slug}/runs"),
                |v| v,
            )
            .await
        }
        "list_event_subscriptions" => call_simple_get(state, headers, "/v1/events", |v| v).await,
        "get_event_subscription" => {
            let slug = match require_str(args, "slug").and_then(|v| validate_slug_arg(v, "slug")) {
                Ok(v) => v,
                Err(e) => return tool_err(e),
            };
            call_simple_get(state, headers, &format!("/v1/events/{slug}"), |v| v).await
        }
        "list_workspace_events" => call_simple_get(state, headers, "/v1/events/log", |v| v).await,
        _ => tool_err(format!("Unknown tool: {name}")),
    }
}

async fn call_simple_get<F>(state: &AppState, headers: &HeaderMap, uri: &str, transform: F) -> Value
where
    F: FnOnce(Value) -> Value,
{
    match dispatch_internal(state, headers, Method::GET, uri, None, &[]).await {
        Ok(resp) if resp.status.is_success() => tool_ok(transform(resp.body)),
        Ok(resp) => tool_err(internal_error_message(&resp)),
        Err(err) => tool_err(err),
    }
}

async fn call_simple_post(state: &AppState, headers: &HeaderMap, uri: &str, body: Value) -> Value {
    match dispatch_internal(state, headers, Method::POST, uri, Some(body), &[]).await {
        Ok(resp) if resp.status.is_success() => tool_ok(resp.body),
        Ok(resp) => tool_err(internal_error_message(&resp)),
        Err(err) => tool_err(err),
    }
}

const INFERENCE_OPTIONS: [&str; 4] = ["task_id", "evaluation", "routing_context", "log_payloads"];

fn inference_options(
    headers: &HeaderMap,
    args: &Map<String, Value>,
) -> Result<Vec<(&'static str, String)>, String> {
    let mut options = Vec::new();
    for (key, header) in [
        ("task_id", "x-niu-task-id"),
        ("evaluation", "x-niu-evaluation"),
    ] {
        if let Some(value) = optional_str(args, key)? {
            options.push((header, value.to_owned()));
        }
    }
    if let Some(context) = args.get("routing_context") {
        let raw = context.to_string();
        niu_storage::AutoTaskContext::from_json(&raw)
            .map_err(|_| "Provide a routing context with task or stage")?;
        options.push(("x-niu-routing-context", raw));
    }
    let log = match args.get("log_payloads") {
        Some(Value::Bool(v)) => Some(*v),
        None => None,
        _ => return Err("log_payloads must be a boolean".into()),
    };
    // An explicit opt-out on either transport always wins.
    let mut log = log;
    for h in headers.get_all("x-niu-log-payloads") {
        if h.as_bytes().eq_ignore_ascii_case(b"false") {
            log = Some(false);
        } else if h.as_bytes().eq_ignore_ascii_case(b"true") {
            log.get_or_insert(true);
        } else {
            return Err("Invalid x-niu-log-payloads header".into());
        }
    }
    if let Some(enabled) = log {
        options.push(("x-niu-log-payloads", enabled.to_string()));
    }
    Ok(options)
}

async fn call_inference_post(
    state: &AppState,
    headers: &HeaderMap,
    uri: &str,
    mut body: Value,
    args: &Map<String, Value>,
) -> Value {
    let options = match inference_options(headers, args) {
        Ok(options) => options,
        Err(error) => return tool_err(error),
    };
    if let Some(obj) = body.as_object_mut() {
        for key in INFERENCE_OPTIONS {
            obj.remove(key);
        }
    }
    let extra_refs: Vec<_> = options.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let started = Instant::now();
    match dispatch_internal(state, headers, Method::POST, uri, Some(body), &extra_refs).await {
        Ok(resp) if resp.status.is_success() => {
            let mut out = json!({
                "duration_ms": started.elapsed().as_millis() as u64,
                "response": resp.body
            });
            if let Some(attempt_id) = resp
                .headers
                .get("x-niu-attempt-id")
                .and_then(|v| v.to_str().ok())
            {
                out["attempt_id"] = Value::String(attempt_id.to_owned());
            }
            if let Some(op_id) = resp
                .headers
                .get("x-niu-operation-id")
                .and_then(|v| v.to_str().ok())
            {
                out["operation_id"] = Value::String(op_id.to_owned());
            }
            tool_ok(out)
        }
        Ok(resp) => {
            let mut result = tool_err(internal_error_message(&resp));
            let mut evidence = json!({"status":resp.status.as_u16()});
            for (name, key) in [
                ("x-niu-attempt-id", "attempt_id"),
                ("x-niu-operation-id", "operation_id"),
            ] {
                if let Some(value) = resp.headers.get(name).and_then(|v| v.to_str().ok()) {
                    evidence[key] = json!(value);
                }
            }
            result["structuredContent"] = evidence;
            result
        }
        Err(err) => tool_err(err),
    }
}

/// Share the stdio Chat contract. Gateway options travel only in headers.
fn chat_body(args: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    if args.get("stream").is_some_and(|v| v != false) {
        return Err("Chat tools require non-streaming delivery over MCP".into());
    }
    if args
        .get("messages")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return Err("Argument `messages` must be a non-empty array".into());
    }
    let mut body = Map::new();
    let internal = |key: &str| {
        INFERENCE_OPTIONS.contains(&key)
            || matches!(key, "model" | "models" | "stream" | "extra_body")
    };
    if let Some(extra) = args.get("extra_body") {
        for (k, v) in extra.as_object().ok_or("extra_body must be an object")? {
            if internal(k) || k == "messages" {
                return Err("extra_body cannot override model, messages or gateway options".into());
            }
            body.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in args {
        if !internal(k) {
            body.insert(k.clone(), v.clone());
        }
    }
    body.insert("stream".into(), Value::Bool(false));
    Ok(body)
}

async fn handle_chat_completion(
    state: &AppState,
    headers: &HeaderMap,
    args: &Map<String, Value>,
) -> Value {
    let model = match require_str(args, "model") {
        Ok(v) => v,
        Err(e) => return tool_err(e),
    };
    let mut body = match chat_body(args) {
        Ok(b) => b,
        Err(e) => return tool_err(e),
    };
    body.insert("model".into(), Value::String(model.into()));
    call_inference_post(
        state,
        headers,
        "/v1/chat/completions",
        Value::Object(body),
        args,
    )
    .await
}

async fn handle_compare_models(
    state: &AppState,
    headers: &HeaderMap,
    args: &Map<String, Value>,
) -> Value {
    let Some(models) = args
        .get("models")
        .and_then(Value::as_array)
        .filter(|m| (1..=MAX_COMPARE_MODELS).contains(&m.len()))
    else {
        return tool_err("Provide 1 to 5 explicit model IDs");
    };
    if args.contains_key("model")
        || models
            .iter()
            .any(|m| m.as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return tool_err("Use models with non-empty model IDs");
    }
    let shared = match chat_body(args) {
        Ok(b) => b,
        Err(e) => return tool_err(e),
    };
    let options = match inference_options(headers, args) {
        Ok(o) => o,
        Err(e) => return tool_err(e),
    };
    let results = join_all(models.iter().map(|model| {
        let mut body=shared.clone();
        let model=model.as_str().unwrap_or_default().trim();
        body.insert("model".into(),Value::String(model.into()));
        let extra:Vec<_>=options.iter().map(|(k,v)|(*k,v.as_str())).collect();
        async move {
            let started = Instant::now();
            match dispatch_internal(
                state,
                headers,
                Method::POST,
                "/v1/chat/completions",
                Some(Value::Object(body)),
                &extra,
            )
            .await
            {
                Ok(resp) if resp.status.is_success() => {
                    let content = resp.body["choices"][0]["message"]["content"].clone();
                    let finish_reason = resp.body["choices"][0]["finish_reason"].clone();
                    let usage = resp.body.get("usage").cloned().unwrap_or(Value::Null);
                    let attempt_id = resp
                        .headers
                        .get("x-niu-attempt-id")
                        .and_then(|v| v.to_str().ok())
                        .map(ToOwned::to_owned);
                    json!({
                        "model": model,
                        "ok": true,
                        "duration_ms": started.elapsed().as_millis() as u64,
                        "attempt_id": attempt_id,
                        "finish_reason": finish_reason,
                        "content": content,
                        "usage": usage
                    })
                }
                Ok(resp) => json!({
                    "model": model,
                    "ok": false,
                    "duration_ms": started.elapsed().as_millis() as u64,
                    "attempt_id": resp.headers.get("x-niu-attempt-id").and_then(|h|h.to_str().ok()),
                    "operation_id": resp.headers.get("x-niu-operation-id").and_then(|h|h.to_str().ok()),
                    "error": internal_error_message(&resp)
                }),
                Err(err) => json!({
                    "model": model,
                    "ok": false,
                    "duration_ms": started.elapsed().as_millis() as u64,
                    "error": err
                }),
            }
        }
    }))
    .await;

    tool_ok(json!({ "results": results }))
}

fn urlencoding_simple(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

async fn handle_resource_read(
    state: &AppState,
    headers: &HeaderMap,
    params: &Value,
) -> Result<Value, RpcFailure> {
    let uri = params
        .as_object()
        .and_then(|o| o.get("uri"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| RpcFailure::new(-32602, "resources/read requires a uri"))?;

    let payload = match uri {
        "niu://key" => fetch_resource_json(state, headers, "/v1/key").await?,
        "niu://credits" => {
            augment_credits_payload(fetch_resource_json(state, headers, "/v1/credits").await?)
        }
        "niu://models" => fetch_resource_json(state, headers, "/v1/models").await?,
        "niu://catalog/models" => fetch_resource_json(state, headers, "/catalog/v1/models").await?,
        "niu://video/models" => fetch_resource_json(state, headers, "/v1/video/models").await?,
        "niu://branding" => fetch_resource_json(state, headers, "/api/v1/public/branding").await?,
        _ if uri.starts_with("niu://generations/") => {
            let id = parse_uuid_arg(
                uri.trim_start_matches("niu://generations/"),
                "generation attempt UUID",
            )
            .map_err(|e| RpcFailure::new(-32602, e))?;
            augment_generation_payload(
                fetch_resource_json(state, headers, &format!("/v1/generations/{id}")).await?,
            )
        }
        _ if uri.starts_with("niu://video/jobs/") => {
            let id = parse_uuid_arg(
                uri.trim_start_matches("niu://video/jobs/"),
                "video job UUID",
            )
            .map_err(|e| RpcFailure::new(-32602, e))?;
            let job_uri = format!("/v1/video/jobs/{id}");
            let billing_uri = format!("/v1/video/jobs/{id}/billing");
            let results_uri = format!("/v1/video/jobs/{id}/results");
            let (job, billing, results) = tokio::try_join!(
                fetch_resource_json(state, headers, &job_uri),
                fetch_resource_json(state, headers, &billing_uri),
                fetch_resource_json(state, headers, &results_uri),
            )?;
            json!({ "job": job, "billing": billing, "results": results })
        }
        _ => {
            return Err(RpcFailure::new(
                -32602,
                format!("Unknown resource URI: {uri}"),
            ));
        }
    };

    Ok(json!({
        "contents": [{
            "uri": uri,
            "mimeType": "application/json",
            "text": serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned())
        }]
    }))
}

async fn fetch_resource_json(
    state: &AppState,
    headers: &HeaderMap,
    uri: &str,
) -> Result<Value, RpcFailure> {
    let resp = dispatch_internal(state, headers, Method::GET, uri, None, &[])
        .await
        .map_err(|e| RpcFailure::new(-32603, e))?;
    if resp.status.is_success() {
        Ok(resp.body)
    } else if resp.status == StatusCode::UNAUTHORIZED {
        Err(RpcFailure::new(-32001, internal_error_message(&resp)))
    } else {
        Err(RpcFailure::new(-32603, internal_error_message(&resp)))
    }
}

fn handle_prompt_get(params: &Value) -> Result<Value, RpcFailure> {
    let Some(obj) = params.as_object() else {
        return Err(RpcFailure::new(-32602, "prompts/get requires a name"));
    };
    let Some(name) = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err(RpcFailure::new(-32602, "prompts/get requires a name"));
    };
    let args = obj
        .get("arguments")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let (description, text) = match name {
        "consult_model" => {
            let model = require_str(&args, "model").map_err(|e| RpcFailure::new(-32602, e))?;
            let prompt = require_str(&args, "prompt").map_err(|e| RpcFailure::new(-32602, e))?;
            let system = optional_str(&args, "system").map_err(|e| RpcFailure::new(-32602, e))?;
            let context = optional_str(&args, "context").map_err(|e| RpcFailure::new(-32602, e))?;
            let mut parts = vec![format!(
                "Check list_models for the explicit model {model:?}. For chat_completions use create_chat_completion, for generate_content use generate_content. For a Responses or Messages model use the matching native_protocols tool. If it is unavailable, report the missing capability without substituting a model."
            )];
            if let Some(sys) = system {
                parts.push(format!("Include a system message: {sys:?}."));
            }
            if let Some(ctx) = context {
                parts.push(format!(
                    "Include this context in the user message:\n\n{ctx}"
                ));
            }
            parts.push(format!("User prompt:\n{prompt}"));
            parts.push("After receiving the completion, if an attempt_id is returned, you may call get_generation with that attempt_id to report latency and customer charge.".to_owned());
            (format!("Consult Niu model {model}"), parts.join("\n\n"))
        }
        "compare_models" => {
            let raw_models =
                require_str(&args, "models").map_err(|e| RpcFailure::new(-32602, e))?;
            let models: Vec<&str> = raw_models
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if models.is_empty() {
                return Err(RpcFailure::new(
                    -32602,
                    "models must contain at least one model ID",
                ));
            }
            let prompt = require_str(&args, "prompt").map_err(|e| RpcFailure::new(-32602, e))?;
            let criteria =
                optional_str(&args, "criteria").map_err(|e| RpcFailure::new(-32602, e))?;
            let mut parts = vec![
                format!(
                    "Call Niu's compare_models tool with models {} and the following user message:",
                    json!(models)
                ),
                prompt.to_owned(),
            ];
            if let Some(c) = criteria {
                parts.push(format!(
                    "Evaluate and compare the responses using these criteria: {c}"
                ));
            }
            parts.push("Summarize each model's answer, finish_reason, latency (duration_ms), and reported token usage without substituting any model.".to_owned());
            (
                format!("Compare Niu models: {}", models.join(", ")),
                parts.join("\n\n"),
            )
        }
        "check_key_budget" => {
            let search = optional_str(&args, "search").map_err(|e| RpcFailure::new(-32602, e))?;
            let step2 = match search {
                Some(s) => format!(
                    "2. Call list_models with {{\"search\": {}}} to inspect matching models and their pricing.",
                    json!(s)
                ),
                None => {
                    "2. Call list_models to inspect accessible models and their pricing.".to_owned()
                }
            };
            (
                "Inspect workspace key limits, budget, and accessible models".to_owned(),
                format!(
                    "1. Call inspect_key and get_credits to read allowed_models, invocation_allowed, invocation_protocols, balances, spending limits, and rate limits.\n{step2}\n3. Report spending and balances by currency without confusing null unlimited limits with zero."
                ),
            )
        }
        "generate_video_workflow" => {
            let model = require_str(&args, "model").map_err(|e| RpcFailure::new(-32602, e))?;
            let prompt = require_str(&args, "prompt").map_err(|e| RpcFailure::new(-32602, e))?;
            (
                format!("Video generation workflow for {model}"),
                format!(
                    "1. Call list_video_models and verify controls for \"{model}\".\n2. Call estimate_video with model \"{model}\" and prompt {prompt:?}.\n3. Call create_video_job with model \"{model}\" and prompt {prompt:?}.\n4. Poll get_video_job until terminal state, then call get_video_job_results and get_video_job_billing."
                ),
            )
        }
        _ => return Err(RpcFailure::new(-32602, format!("Unknown prompt: {name}"))),
    };

    Ok(json!({
        "description": description,
        "messages": [{
            "role": "user",
            "content": { "type": "text", "text": text }
        }]
    }))
}

fn resource_definitions() -> Value {
    json!([
        {
            "uri": "niu://key",
            "name": "Workspace API Key & Limits",
            "description": "Current workspace API key label, model grants, spending limits, rate/token/concurrency limits, and IP policy.",
            "mimeType": "application/json"
        },
        {
            "uri": "niu://credits",
            "name": "Organization Credit Balances",
            "description": "Customer-facing prepaid balances, holds, and credit limits per currency with human-readable decimal strings alongside exact *_nanos fields.",
            "mimeType": "application/json"
        },
        {
            "uri": "niu://models",
            "name": "Workspace Models & Customer Pricing",
            "description": "Models accessible to this workspace API key, their protocol capabilities, and published customer retail pricing.",
            "mimeType": "application/json"
        },
        {
            "uri": "niu://catalog/models",
            "name": "Public Model Catalog & Protocol Capabilities",
            "description": "Public Niu model catalog with metadata, pricing, and supported protocol flags.",
            "mimeType": "application/json"
        },
        {
            "uri": "niu://video/models",
            "name": "Video Generation Models & Controls",
            "description": "Configured video generation models, input rules, control schemas, and output billing meters.",
            "mimeType": "application/json"
        },
        {
            "uri": "niu://branding",
            "name": "Public Deployment Branding",
            "description": "Public deployment branding and default theme tokens.",
            "mimeType": "application/json"
        }
    ])
}

fn resource_templates() -> Value {
    json!([
        {
            "uriTemplate": "niu://generations/{id}",
            "name": "Generation Telemetry & Customer Charge",
            "description": "Token breakdown, latency phases, guardrail outcome, and customer charge for a generation attempt UUID.",
            "mimeType": "application/json"
        },
        {
            "uriTemplate": "niu://video/jobs/{id}",
            "name": "Video Job State, Billing & Result Availability",
            "description": "Persisted video job state, customer billing, and result availability for a video job UUID.",
            "mimeType": "application/json"
        }
    ])
}

fn prompt_definitions() -> Value {
    json!([
        {
            "name": "consult_model",
            "description": "Ask an explicit Niu model for a second opinion, code review, or debugging analysis, then inspect its generation telemetry.",
            "arguments": [
                { "name": "model", "description": "Exact model ID from list_models", "required": true },
                { "name": "prompt", "description": "Question, code review request, or task for the model", "required": true },
                { "name": "system", "description": "Optional system instruction", "required": false },
                { "name": "context", "description": "Optional code or file context", "required": false }
            ]
        },
        {
            "name": "compare_models",
            "description": "Send the same prompt to multiple explicit Niu models in parallel and compare their responses, latency, and usage.",
            "arguments": [
                { "name": "models", "description": "Comma-separated model IDs from list_models", "required": true },
                { "name": "prompt", "description": "Prompt to evaluate across the selected models", "required": true },
                { "name": "criteria", "description": "Optional evaluation criteria", "required": false }
            ]
        },
        {
            "name": "check_key_budget",
            "description": "Inspect the workspace API key's remaining spending allowance, rate-limit headroom, and accessible priced models.",
            "arguments": [
                { "name": "search", "description": "Optional substring filter for model IDs", "required": false }
            ]
        },
        {
            "name": "generate_video_workflow",
            "description": "Discover video model controls, estimate cost before submission, submit a video generation job, and inspect results.",
            "arguments": [
                { "name": "model", "description": "Video model ID from list_video_models", "required": true },
                { "name": "prompt", "description": "Text prompt for video generation", "required": true }
            ]
        }
    ])
}

fn tool_definitions(enabled: &BTreeSet<String>) -> Vec<Value> {
    let mut tools = Vec::new();
    {
        tools.extend([
            json!({
                "name": "connect_guide",
                "description": "Return connection instructions for the hosted Niu Streamable HTTP MCP endpoint (/mcp) and the local @niu-io/agent-connect login flow. Works unauthenticated.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "inspect_key",
                "description": "Inspect the current workspace API key's label, allowed_models, invocation_allowed, invocation_protocols, spending limits, rate limits, and IP policy.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "get_credits",
                "description": "Read organization prepaid credit balances, active holds, and spendable balances per currency.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "list_models",
                "description": "List models accessible to this workspace API key with protocol capabilities and customer retail pricing.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "search": { "type": "string", "description": "Optional case-insensitive substring filter on model id or name." },
                        "protocol": { "type": "string", "enum": ["chat_completions", "responses", "messages", "embeddings", "generate_content", "image_generation", "video"] },
                        "callable_only": { "type": "boolean", "description": "Require explicit callable=true evidence." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500 }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "list_catalog_models",
                "description": "List Niu's public commercial model catalog with capabilities and retail pricing. Works unauthenticated.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "search": { "type": "string" },
                        "callable_only": { "type": "boolean", "description": "Require explicit callable=true evidence." },
                        "protocol": { "type": "string", "enum": ["chat_completions", "responses", "messages", "embeddings", "generate_content", "image_generation", "video"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500 }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "get_generation",
                "description": "Inspect token breakdown, latency phases, guardrail outcome, and customer charge for a generation attempt UUID or completion ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": {
                        "id": { "type": "string", "description": "Attempt UUID or completion_id returned by a Niu inference call." }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "list_recent_requests",
                "description": "List recent requests made with this workspace API key.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
                        "model": { "type": "string" },
                        "task_id": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "create_chat_completion",
                "description": "Run a non-streaming OpenAI-compatible chat completion against an explicit Niu model. Each call is billed to the workspace.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model", "messages"],
                    "properties": {
                        "model": { "type": "string", "description": "Explicit model ID from list_models." },
                        "messages": { "type": "array", "minItems": 1, "items": { "type": "object" } },
                        "temperature": { "type": "number" },
                        "top_p": { "type": "number" },
                        "max_completion_tokens": { "type": "integer", "minimum": 1 },
                        "max_tokens": { "type": "integer", "minimum": 1 },
                        "response_format": { "type": "object" },
                        "tools": { "type": "array", "items": { "type": "object" } },
                        "tool_choice": {},
                        "reasoning": {
                            "type": "object",
                            "description": "Reasoning token configuration: {enabled?: boolean, effort?: 'none'|'minimal'|'low'|'medium'|'high'|'xhigh', max_tokens?: number, exclude?: boolean}.",
                            "properties": {
                                "enabled": { "type": "boolean", "description": "Enable or disable reasoning tokens." },
                                "effort": { "type": "string", "enum": ["none", "minimal", "low", "medium", "high", "xhigh"], "description": "Reasoning effort level." },
                                "max_tokens": { "type": "integer", "minimum": 0, "description": "Explicit reasoning token budget below the output limit." },
                                "exclude": { "type": "boolean", "description": "Omit reasoning text from the returned message while retaining reasoning execution." }
                            },
                            "additionalProperties": false
                        },
                        "reasoning_effort": {
                            "type": "string",
                            "enum": ["none", "minimal", "low", "medium", "high", "xhigh"],
                            "description": "Shorthand reasoning effort level (compatible with reasoning.enabled or matching reasoning.effort)."
                        },
                        "task_id": { "type": "string" },
                        "evaluation": { "type": "string" },
                        "log_payloads": { "type": "boolean", "description": "Set false to opt out of request and response payload retention." },
                        "routing_context": { "type": "object" },
                        "extra_body": { "type": "object", "description": "Extra provider parameters. Explicit top-level parameters take precedence." }
                    },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "compare_models",
                "description": "Send the same chat messages to 1–5 explicit Niu models in parallel and compare answers, latency, and token usage.",
                "inputSchema": {
                    "type": "object",
                    "required": ["models", "messages"],
                    "properties": {
                        "models": { "type": "array", "minItems": 1, "maxItems": 5, "items": { "type": "string" } },
                        "messages": { "type": "array", "minItems": 1, "items": { "type": "object" } },
                        "max_completion_tokens": { "type": "integer", "minimum": 1 },
                        "temperature": { "type": "number" },
                        "task_id": { "type": "string" },
                        "evaluation": { "type": "string" },
                        "log_payloads": { "type": "boolean", "description": "Set false to opt out of request and response payload retention." },
                        "routing_context": { "type": "object" },
                        "extra_body": { "type": "object", "description": "Extra provider parameters. Explicit top-level parameters take precedence." }
                    },
                    "additionalProperties": true
                }
            }),
        ]);
    }
    {
        tools.extend([
            json!({
                "name": "create_response",
                "description": "Call Niu's OpenAI Responses API (/v1/responses) with an explicit model ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model", "input"],
                    "properties": {
                        "model": { "type": "string" },
                        "input": {},
                        "instructions": { "type": "string" },
                        "max_output_tokens": { "type": "integer", "minimum": 1 }
                    },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "create_message",
                "description": "Call Niu's Anthropic Messages API (/v1/messages) with an explicit model ID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model", "messages", "max_tokens"],
                    "properties": {
                        "model": { "type": "string" },
                        "messages": { "type": "array", "minItems": 1, "items": { "type": "object" } },
                        "max_tokens": { "type": "integer", "minimum": 1 },
                        "system": {}
                    },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "generate_content",
                "description": "Call Gemini generateContent with an explicit model and contents. Requires an authorized model and protocol.",
                "inputSchema":{"type":"object","required":["model","contents"],"properties":{"model":{"type":"string"},"contents":{"type":"array"}},"additionalProperties":true}
            }),
            json!({
                "name": "create_embeddings",
                "description": "Generate embeddings via Niu's OpenAI-compatible /v1/embeddings endpoint.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model", "input"],
                    "properties": {
                        "model": { "type": "string" },
                        "input": {},
                        "dimensions": { "type": "integer", "minimum": 1 },
                        "encoding_format": { "type": "string", "enum": ["float", "base64"] }
                    },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "create_image",
                "description": "Generate images via Niu's OpenAI-compatible /v1/images/generations endpoint.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model", "prompt"],
                    "properties": {
                        "model": { "type": "string" },
                        "prompt": { "type": "string" },
                        "size": { "type": "string" },
                        "n": { "type": "integer", "minimum": 1, "maximum": 4 },
                        "response_format": { "type": "string", "enum": ["b64_json", "url"] }
                    },
                    "additionalProperties": true
                }
            }),
        ]);
    }
    {
        tools.extend([
            json!({
                "name": "list_video_models",
                "description": "List configured video generation models and their control schemas.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "estimate_video",
                "description": "Estimate billable quantity and customer charge for a video generation request.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model"],
                    "properties": { "model": { "type": "string" } },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "create_video_job",
                "description": "Submit an asynchronous video generation job.",
                "inputSchema": {
                    "type": "object",
                    "required": ["model"],
                    "properties": { "model": { "type": "string" } },
                    "additionalProperties": true
                }
            }),
            json!({
                "name": "list_video_jobs",
                "description": "List recent video generation jobs in this workspace.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 100 } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "get_video_job",
                "description": "Inspect persisted state for one video job UUID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": { "id": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "get_video_job_billing",
                "description": "Inspect customer billing details for one video job UUID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": { "id": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "get_video_job_results",
                "description": "Inspect available output artifacts for one video job UUID.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": { "id": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
        ]);
    }
    {
        tools.extend([
            json!({
                "name": "list_pools",
                "description": "List workspace routing pools. Requires pools:read.",
                "inputSchema": { "type": "object", "properties": {"after":{"type":"string"}}, "additionalProperties": false }
            }),
            json!({
                "name": "get_pool",
                "description": "Inspect one workspace routing pool by slug.",
                "inputSchema": {
                    "type": "object",
                    "required": ["slug"],
                    "properties": { "slug": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "set_pool",
                "description": "Create or replace a workspace routing policy. Requires pools:write. Use revision zero to create or the current revision to update.",
                "annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false},
                "inputSchema":{"type":"object","required":["configuration"],"properties":{"configuration":{"type":"object","required":["slug","revision"],"properties":{"slug":{"type":"string"},"revision":{"type":"integer","minimum":0}}}},"additionalProperties":false}
            }),
            json!({
                "name": "preview_pool",
                "description": "Validate a proposed routing policy without saving or invoking it. Requires pools:read.",
                "inputSchema":{"type":"object","required":["configuration"],"properties":{"configuration":{"type":"object","required":["slug","revision"]},"context":{"type":"object"}},"additionalProperties":false}
            }),
        ]);
    }
    {
        tools.extend([
            json!({
                "name": "list_evaluations",
                "description": "List workspace evaluations.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "get_evaluation",
                "description": "Read one workspace evaluation by slug.",
                "inputSchema": {
                    "type": "object",
                    "required": ["slug"],
                    "properties": { "slug": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "list_evaluation_runs",
                "description": "List recorded runs for a workspace evaluation.",
                "inputSchema": {
                    "type": "object",
                    "required": ["slug"],
                    "properties": { "slug": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
        ]);
    }
    {
        tools.extend([
            json!({
                "name": "list_event_subscriptions",
                "description": "List workspace webhook event subscriptions.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
            json!({
                "name": "get_event_subscription",
                "description": "Inspect one workspace event subscription by slug.",
                "inputSchema": {
                    "type": "object",
                    "required": ["slug"],
                    "properties": { "slug": { "type": "string" } },
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "list_workspace_events",
                "description": "List recent platform events in this workspace.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            }),
        ]);
    }
    for tool in &mut tools {
        if matches!(
            tool["name"].as_str(),
            Some(
                "create_message"
                    | "create_response"
                    | "generate_content"
                    | "create_image"
                    | "create_embeddings"
            )
        ) {
            tool["inputSchema"]["properties"]["log_payloads"] = json!({
                "type": "boolean",
                "description": "Set false to disable request and response body retention. A transport opt-out always wins."
            });
        }
    }
    tools.retain(|tool| {
        tool["name"]
            .as_str()
            .is_some_and(|name| enabled_tool(name, enabled).is_ok())
    });
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_nanos_decimal_handles_exact_and_fractional_values() {
        assert_eq!(format_nanos_decimal(0), "0.00");
        assert_eq!(format_nanos_decimal(1_000_000_000), "1.00");
        assert_eq!(format_nanos_decimal(97_930_000_000), "97.93");
        assert_eq!(format_nanos_decimal(2_500_000), "0.0025");
        assert_eq!(format_nanos_decimal(-12_345_000_000), "-12.345");
    }

    #[test]
    fn core_discovery_requires_explicit_capabilities_and_honors_opt_out() {
        let tools = tool_definitions(&resolve_toolsets(&McpQuery::default(), &HeaderMap::new()));
        for name in [
            "create_chat_completion",
            "compare_models",
            "generate_content",
            "create_image",
        ] {
            assert!(tools.iter().any(|tool| tool["name"] == name
                && tool["inputSchema"]["properties"]["log_payloads"]["type"] == "boolean"));
        }
        let mut headers = HeaderMap::new();
        headers.insert("x-niu-log-payloads", HeaderValue::from_static("false"));
        let args = json!({"log_payloads":true,"protocol":"chat_completions","callable_only":true});
        let args = args.as_object().unwrap();
        assert_eq!(
            inference_options(&headers, args).unwrap(),
            vec![("x-niu-log-payloads", "false".into())]
        );
        let filtered = filter_models_payload(
            json!({"data":[
                {"callable":true},{"capabilities":{"chat_completions":true}},
                {"id":"ready","callable":true,"capabilities":{"chat_completions":true}}
            ]}),
            args,
        );
        assert_eq!(filtered["data"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["data"][0]["id"], "ready");
    }

    #[test]
    fn resolve_toolsets_defaults_to_core_and_supports_all() {
        let headers = HeaderMap::new();
        let default = resolve_toolsets(&McpQuery::default(), &headers);
        assert_eq!(default.len(), 1);
        assert!(default.contains(TOOLSET_CORE));

        let all = resolve_toolsets(
            &McpQuery {
                toolsets: Some("all".into()),
                auth: None,
                discovery: None,
            },
            &headers,
        );
        assert_eq!(all.len(), ALL_TOOLSETS.len());
    }
}
