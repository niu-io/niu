use super::*;
use axum::http::Method;
use axum::response::IntoResponse;

const ADMIN: &str = "niu-test-admin-token-that-is-long-1234";
const MASTER_A: &str = "0123456789abcdef0123456789abcdef";

async fn json_call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(value) => builder
            .header("content-type", "application/json")
            .body(axum::body::Body::from(value.to_string()))
            .unwrap(),
        None => builder.body(axum::body::Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, parsed)
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn generalized_failover_cooldown_clear_generations_list_and_member_routing_preview(
    pool: PgPool,
) {
    // 1. Mock OpenAI-compatible upstream: deterministically fails whichever key is tried first
    //    with HTTP 429 + Retry-After: 30, and succeeds with HTTP 200 OK on the failover key.
    let chat_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let chat_failing_key = Arc::new(Mutex::new(Option::<String>::None));
    let chat_seen_clone = chat_seen.clone();
    let chat_failing_clone = chat_failing_key.clone();
    let chat_upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |headers: HeaderMap| {
            let log = chat_seen_clone.clone();
            let failing = chat_failing_clone.clone();
            async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .trim_start_matches("Bearer ")
                    .to_owned();
                log.lock().unwrap().push(auth.clone());
                let should_fail = {
                    let mut guard = failing.lock().unwrap();
                    let chosen = guard.get_or_insert_with(|| auth.clone());
                    *chosen == auth
                };
                if should_fail {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(axum::http::header::RETRY_AFTER, "30")],
                        Json(json!({
                            "error": {
                                "code": "rate_limit_exceeded",
                                "message": "PRIVATE_UPSTREAM_RATE_LIMIT_DETAIL"
                            }
                        })),
                    )
                        .into_response();
                }
                Json(json!({
                    "id": "chatcmpl-failover-ok",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": "gpt-failover-upstream",
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": format!("served-by:{auth}") },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
                }))
                .into_response()
            }
        }),
    );
    let chat_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let chat_base = format!("http://{}/v1", chat_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(chat_listener, chat_upstream).await;
    });

    // 2. Mock Anthropic native Messages upstream: deterministically fails whichever key is tried
    //    first with HTTP 503 overloaded_error, and succeeds with HTTP 200 OK on the failover key.
    let msg_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let msg_failing_key = Arc::new(Mutex::new(Option::<String>::None));
    let msg_seen_clone = msg_seen.clone();
    let msg_failing_clone = msg_failing_key.clone();
    let msg_upstream = Router::new().route(
        "/v1/messages",
        post(move |headers: HeaderMap| {
            let log = msg_seen_clone.clone();
            let failing = msg_failing_clone.clone();
            async move {
                let api_key = headers
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                log.lock().unwrap().push(api_key.clone());
                let should_fail = {
                    let mut guard = failing.lock().unwrap();
                    let chosen = guard.get_or_insert_with(|| api_key.clone());
                    *chosen == api_key
                };
                if should_fail {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({
                            "type": "error",
                            "error": { "type": "overloaded_error", "message": "Overloaded" }
                        })),
                    )
                        .into_response();
                }
                Json(json!({
                    "id": "msg_failover_ok",
                    "type": "message",
                    "role": "assistant",
                    "model": "claude-failover-upstream",
                    "content": [{ "type": "text", "text": format!("served-by:{api_key}") }],
                    "stop_reason": "end_turn",
                    "stop_sequence": null,
                    "usage": { "input_tokens": 12, "output_tokens": 6 }
                }))
                .into_response()
            }
        }),
    );
    let msg_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let msg_base = format!("http://{}/v1", msg_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(msg_listener, msg_upstream).await;
    });

    // 3. Boot gateway with route compiler + encryption cipher in Internal mode.
    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Internal;
    Arc::make_mut(&mut state.config).models.clear();
    let cipher = Arc::new(crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap());
    state.vendor_cipher = Some(cipher);
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_id = scope.project_id;
    let workspace_key = state
        .store
        .issue_key(scope, "failover-test-key", &["*".into()], 3600)
        .await
        .unwrap();

    // Create OpenAI provider + two internal-shared pooled keys (key1=429, key2=200).
    let (_, _, chat_prov) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Chat Failover Provider" })),
    )
    .await;
    let chat_prov_id = chat_prov["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, k1) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Chat Key 1",
            "adapter": "openai",
            "api_base": chat_base,
            "api_key": "sk-chat-rate-limited",
            "enabled": true,
            "supplier_id": chat_prov_id,
            "access_scope": "internal"
        })),
    )
    .await;
    let k1_id = k1["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, k2) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Chat Key 2",
            "adapter": "openai",
            "api_base": chat_base,
            "api_key": "sk-chat-healthy",
            "enabled": true,
            "supplier_id": chat_prov_id,
            "access_scope": "internal"
        })),
    )
    .await;
    let k2_id = k2["data"]["id"].as_str().unwrap().to_owned();

    let (status, _, model_res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{k1_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "failover/chat-model",
            "upstream_model": "gpt-failover-upstream",
            "public_catalog": true,
            "enabled": true,
            "capabilities": { "supports_tool_calls": true }
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {model_res}"
    );

    // 4. Send one Chat request: whichever pooled key is chosen first deterministically receives
    //    HTTP 429 + Retry-After: 30, enters cooldown, and fails over to the sibling key in the
    //    same HTTP request!
    let (status, headers, body) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "failover/chat-model",
            "messages": [{ "role": "user", "content": "hello failover" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "failover must succeed: {body}");
    let failing_chat = chat_failing_key
        .lock()
        .unwrap()
        .clone()
        .expect("first attempted chat key must be recorded");
    let healthy_chat = if failing_chat == "sk-chat-rate-limited" {
        "sk-chat-healthy"
    } else {
        "sk-chat-rate-limited"
    };
    let failing_chat_id = if failing_chat == "sk-chat-rate-limited" {
        k1_id.clone()
    } else {
        k2_id.clone()
    };
    assert_eq!(
        body["choices"][0]["message"]["content"],
        format!("served-by:{healthy_chat}")
    );
    assert_eq!(
        chat_seen.lock().unwrap().len(),
        2,
        "failover must attempt both keys within one request"
    );
    let failover_op = headers["x-niu-operation-id"].to_str().unwrap().to_owned();
    let attempt_id = headers["x-niu-attempt-id"].to_str().unwrap().to_owned();

    // 5. Verify HTTP 429 isolated only (failing_chat_id, dual/chat) in per-model health
    //    (rate_limited with active Retry-After) without tripping connection-wide cooldown!
    let (status, _, cooldown) = json_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{failing_chat_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cooldown}");
    assert_eq!(
        cooldown["data"]["policy_revision"],
        "gateway-safe-cooldown-v2"
    );
    assert_eq!(cooldown["data"]["active"], false);

    let (status, _, health_list) = json_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{failing_chat_id}/health"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{health_list}");
    let rate_limited_entry = health_list["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model_alias"] == "dual/chat")
        .expect("429 must record per-model rate_limited health entry");
    assert_eq!(rate_limited_entry["status"], "rate_limited");
    assert_eq!(rate_limited_entry["http_status"], 429);
    assert_eq!(rate_limited_entry["active_unhealthy"], true);
    assert!(
        rate_limited_entry["retry_after_remaining_seconds"]
            .as_i64()
            .unwrap_or(0)
            > 0
    );

    // 6. Manual DELETE /cooldown without execution evidence must be rejected (409).
    let (status, _, cleared) = json_call(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/providers/connections/{failing_chat_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{cleared}");
    assert_eq!(cleared["error"]["code"], "verification_evidence_required");

    // 7. Verify Anthropic native /v1/messages failover across two keys on HTTP 503.
    let (_, _, msg_prov) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Messages Failover Provider" })),
    )
    .await;
    let msg_prov_id = msg_prov["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, ma) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Anthropic Key A",
            "adapter": "anthropic",
            "api_base": msg_base,
            "api_key": "sk-ant-overloaded",
            "enabled": true,
            "supplier_id": msg_prov_id,
            "access_scope": "internal"
        })),
    )
    .await;
    let ma_id = ma["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, _mb) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Anthropic Key B",
            "adapter": "anthropic",
            "api_base": msg_base,
            "api_key": "sk-ant-healthy",
            "enabled": true,
            "supplier_id": msg_prov_id,
            "access_scope": "internal"
        })),
    )
    .await;

    let (status, _, _) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{ma_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "failover/claude-model",
            "upstream_model": "claude-failover-upstream",
            "public_catalog": true,
            "enabled": true,
            "capabilities": { "supports_messages": true }
        })),
    )
    .await;
    assert!(status == StatusCode::OK || status == StatusCode::CREATED);

    let (status, _, body) = json_call(
        &app,
        Method::POST,
        "/v1/messages",
        Some(&workspace_key.token),
        Some(json!({
            "model": "failover/claude-model",
            "max_tokens": 64,
            "messages": [{ "role": "user", "content": "hello messages failover" }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "messages failover must succeed: {body}"
    );
    let failing_msg = msg_failing_key
        .lock()
        .unwrap()
        .clone()
        .expect("first attempted Anthropic key must be recorded");
    let healthy_msg = if failing_msg == "sk-ant-overloaded" {
        "sk-ant-healthy"
    } else {
        "sk-ant-overloaded"
    };
    assert_eq!(
        body["content"][0]["text"],
        format!("served-by:{healthy_msg}")
    );
    assert_eq!(
        msg_seen.lock().unwrap().len(),
        2,
        "expected overloaded Anthropic key to be attempted and failed over in one request"
    );

    // 8. Verify GET /v1/generations/{id} exposes operation_id and GET /v1/generations
    //    lists the retry chain for failover_op (both failed predecessor and succeeded successor).
    state.gateway_writes.shutdown().await;
    let (status, _, gen_detail) = json_call(
        &app,
        Method::GET,
        &format!("/v1/generations/{attempt_id}"),
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{gen_detail}");
    assert!(gen_detail["data"]["operation_id"].is_string());

    let (status, _, retry_chain) = json_call(
        &app,
        Method::GET,
        &format!("/v1/generations?operation_id={failover_op}&limit=10"),
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retry_chain}");
    let attempts = retry_chain["data"].as_array().unwrap();
    assert_eq!(
        attempts.len(),
        2,
        "retry chain should contain failed predecessor + succeeded successor: {retry_chain}"
    );
    assert!(
        attempts
            .iter()
            .any(|a| a["execution"] == "confirmed_not_executed")
    );
    assert!(
        attempts
            .iter()
            .any(|a| a["execution"] == "confirmed_completed")
    );

    // 9. Verify member/admin workspace routing preview works without an API key.
    let (status, _, preview) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{workspace_id}/routing/preview"),
        Some(ADMIN),
        Some(json!({
            "configuration": {
                "slug": "preview-test",
                "name": "Preview Test",
                "description": "",
                "enabled": true,
                "revision": 0,
                "candidates": [{
                    "alias": "failover/chat-model",
                    "priority": 1,
                    "weight": 100,
                    "enabled": true
                }]
            },
            "context": {
                "protocol": "chat",
                "tools": true
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["data"]["configuration_valid"], true);
    assert_eq!(preview["data"]["simulation"]["outcome"], "candidates");
    assert_eq!(
        preview["data"]["simulation"]["candidates"][0]["eligible"],
        true
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn single_key_429_does_not_trip_connection_cooldown_for_sibling_models(pool: PgPool) {
    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            match body["model"].as_str().unwrap_or("") {
                "upstream-rate-limited" => (
                    StatusCode::TOO_MANY_REQUESTS,
                    [(axum::http::header::RETRY_AFTER, "30")],
                    Json(json!({
                        "error": {
                            "code": "rate_limit_exceeded",
                            "message": "Too many requests for this model"
                        }
                    })),
                )
                    .into_response(),
                "upstream-auth-rejected" => (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "error": {
                            "code": "invalid_api_key",
                            "message": "Invalid credential"
                        }
                    })),
                )
                    .into_response(),
                other => Json(json!({
                    "id": "chatcmpl-sibling-ok",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": other,
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": format!("ok:{other}") },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 8, "completion_tokens": 4, "total_tokens": 12 }
                }))
                .into_response(),
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Internal;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "single-key-429-test", &["*".into()], 3600)
        .await
        .unwrap();

    let (_, _, prov) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Single Key Provider" })),
    )
    .await;
    let prov_id = prov["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Only Key",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-only-key",
            "enabled": true,
            "supplier_id": prov_id,
            "access_scope": "internal"
        })),
    )
    .await;
    let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();

    for (alias, upstream_model) in [
        ("single/rate-limited", "upstream-rate-limited"),
        ("single/healthy-sibling", "upstream-healthy-sibling"),
        ("single/auth-rejected", "upstream-auth-rejected"),
    ] {
        let (status, _, res) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
            Some(ADMIN),
            Some(json!({
                "alias": alias,
                "upstream_model": upstream_model,
                "public_catalog": true,
                "enabled": true
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{status} {res}"
        );
    }

    // 4 burst 429s with Retry-After on a single-key Provider must return honest 429
    // and must NOT pause the credential for unrelated sibling models.
    for i in 0..4 {
        let (status, _, body) = json_call(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&workspace_key.token),
            Some(json!({
                "model": "single/rate-limited",
                "messages": [{ "role": "user", "content": format!("burst {i}") }]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::TOO_MANY_REQUESTS,
            "attempt {i} must return 429, not 503 cooldown: {body}"
        );
        assert_eq!(body["error"]["type"], "rate_limit_exceeded");
    }

    let (status, _, cooldown) = json_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{conn_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cooldown}");
    assert_eq!(
        cooldown["data"]["active"], false,
        "429s on a single key must not trip connection cooldown: {cooldown}"
    );

    let (status, _, sibling) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "single/healthy-sibling",
            "messages": [{ "role": "user", "content": "sibling check" }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "healthy sibling model must still succeed: {sibling}"
    );
    assert_eq!(
        sibling["choices"][0]["message"]["content"],
        "ok:upstream-healthy-sibling"
    );

    // Confirm real credential failures (3x HTTP 401) still trip connection cooldown.
    for i in 0..3 {
        let (status, _, body) = json_call(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&workspace_key.token),
            Some(json!({
                "model": "single/auth-rejected",
                "messages": [{ "role": "user", "content": format!("auth {i}") }]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }

    let (status, _, cooldown) = json_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{conn_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cooldown}");
    assert_eq!(
        cooldown["data"]["active"], true,
        "3x HTTP 401 must still trip credential cooldown: {cooldown}"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn customer_inference_handles_cross_currency_legacy_pricing_and_reasoning_controls(
    pool: PgPool,
) {
    let seen_bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_clone = seen_bodies.clone();
    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let log = seen_clone.clone();
            async move {
                log.lock().unwrap().push(body.clone());
                let content = if body
                    .pointer("/response_format/type")
                    .and_then(Value::as_str)
                    == Some("json_object")
                {
                    r#"{"ok":true}"#
                } else {
                    "OK"
                };
                Json(json!({
                    "id": "chatcmpl-qiniu-ok",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": body["model"],
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": content },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14 }
                }))
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "currency-reasoning-key", &["*".into()], 3600)
        .await
        .unwrap();

    // 1. Create a non-OpenRouter OpenAI-compatible Provider + model before platform_currency is set.
    let (_, _, prov) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Qiniu Compatible" })),
    )
    .await;
    let prov_id = prov["data"]["id"].as_str().unwrap().to_owned();

    let (_, _, conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Qiniu Key",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-qiniu-test",
            "enabled": true,
            "supplier_id": prov_id
        })),
    )
    .await;
    let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();

    let (status, _, res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "qiniu/deepseek-v4.1-flash",
            "upstream_model": "deepseek-v4.1-flash",
            "public_catalog": true,
            "enabled": true
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {res}"
    );

    // 2. Publish a legacy CNY standard price and enroll the workspace BEFORE locking
    //    platform_currency to USD.
    let (status, _, cny_price) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        Some(ADMIN),
        Some(json!({
            "model_alias": "qiniu/deepseek-v4.1-flash",
            "currency": "CNY",
            "schedule": {
                "kind": "text",
                "prompt_rate": "200",
                "completion_rate": "2000",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "request_fee_nanos": "0",
                "minimum_charge_nanos": "0",
                "context_tiers": []
            },
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "Legacy CNY price before USD lock"
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {cny_price}"
    );
    let cny_price_id = cny_price["data"]["price_id"]
        .as_str()
        .or_else(|| cny_price["data"]["id"].as_str())
        .expect("price id")
        .to_owned();

    // Ensure the org has a CNY account so enrollment succeeds before USD lock.
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency) VALUES($1, $2, 'CNY') ON CONFLICT DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();
    let (status, _, enroll_res) = json_call(
        &app,
        Method::POST,
        &format!(
            "/api/v1/workspaces/{}/billing/retail-price-enrollment",
            scope.project_id
        ),
        Some(ADMIN),
        Some(json!({
            "model_alias": "qiniu/deepseek-v4.1-flash",
            "price_id": cny_price_id,
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "Legacy CNY enrollment"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enroll_res}");

    // 3. Lock platform_currency to USD and grant USD unlimited credit.
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency, unlimited_credit) \
         VALUES($1, $2, 'USD', true) \
         ON CONFLICT (organization_id, currency) DO UPDATE SET unlimited_credit = true",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();

    // 4. Before any USD standard price exists, customer inference must return 503 service_not_ready,
    //    NEVER HTTP 400 leaking "Admin → Account balances".
    let (status, _, no_usd) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "hello" }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "mismatched-currency route must not return 400 admin message: {no_usd}"
    );
    let err_msg = no_usd["error"]["message"].as_str().unwrap_or("");
    assert!(
        !err_msg.contains("Admin"),
        "customer error must never leak Admin UI instructions: {no_usd}"
    );

    // 5. Publish a USD standard price. Even with the legacy CNY enrollment row still present,
    //    customer inference resolves the USD price and forwards explicit reasoning controls on
    //    non-OpenRouter OpenAI-compatible Chat routes!
    let (status, _, usd_price) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        Some(ADMIN),
        Some(json!({
            "model_alias": "qiniu/deepseek-v4.1-flash",
            "currency": "USD",
            "schedule": {
                "kind": "text",
                "prompt_rate": "20",
                "completion_rate": "200",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "request_fee_nanos": "0",
                "minimum_charge_nanos": "0",
                "context_tiers": []
            },
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "USD standard price"
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {usd_price}"
    );

    let (status, _, res1) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Reply OK." }],
            "max_completion_tokens": 32,
            "reasoning": { "enabled": false }
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "reasoning: {{enabled: false}} must succeed on non-OpenRouter OpenAI-compatible route: {res1}"
    );

    let (status, _, res2) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Reply OK." }],
            "max_completion_tokens": 32,
            "reasoning_effort": "none"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "reasoning_effort: none must succeed on non-OpenRouter OpenAI-compatible route: {res2}"
    );

    {
        let recorded = seen_bodies.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0]["reasoning"]["enabled"], false);
        assert_eq!(recorded[1]["reasoning_effort"], "none");
    }

    // 6. Verify niu-lb2h: an OpenAI-compatible Chat model created with omitted capability flags
    //    default-allows function tools and structured output instead of returning HTTP 501,
    //    while an explicit operator override (`supports_tool_calls: false`) still blocks with 501.
    let (status, _, tool_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Call the tool" }],
            "max_completion_tokens": 32,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "get_weather",
                    "parameters": { "type": "object", "properties": {} }
                }
            }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "OpenAI-compatible Chat route with default capabilities must allow tool_calls: {tool_res}"
    );

    let (status, _, json_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Return JSON" }],
            "max_completion_tokens": 32,
            "response_format": { "type": "json_object" }
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "OpenAI-compatible Chat route with default capabilities must allow structured output: {json_res}"
    );

    // Explicit operator disable override must still enforce HTTP 501 as a circuit breaker.
    let (status, _, disable_res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "qiniu/deepseek-v4.1-flash",
            "upstream_model": "deepseek-v4.1-flash",
            "public_catalog": true,
            "enabled": true,
            "expected_revision": 1,
            "capabilities": {
                "supports_tool_calls": false,
                "supports_streaming_tool_calls": false,
                "supports_structured_output": true
            }
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {disable_res}"
    );

    let (status, _, blocked_tools) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Call the tool" }],
            "max_completion_tokens": 32,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "get_weather",
                    "parameters": { "type": "object", "properties": {} }
                }
            }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_IMPLEMENTED,
        "explicit supports_tool_calls=false override must still return 501: {blocked_tools}"
    );

    // Simulate a pre-v0.4.6 installation upgrading on boot: clear the one-time backfill marker,
    // re-run bootstrap_route_registry, and confirm legacy false flags upgrade automatically.
    sqlx::query("DELETE FROM registry_capability_backfills WHERE name = 'openai_chat_default_capabilities_v2'")
        .execute(&pool)
        .await
        .unwrap();
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let (status, _, after_backfill) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "qiniu/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Call the tool after backfill" }],
            "max_completion_tokens": 32,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "get_weather",
                    "parameters": { "type": "object", "properties": {} }
                }
            }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "one-time bootstrap_route_registry backfill must upgrade legacy false OpenAI chat routes: {after_backfill}"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn openrouter_dropin_conformance_and_callable_truth_suite(pool: PgPool) {
    let seen_chat = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_responses = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_chat_clone = seen_chat.clone();
    let seen_responses_clone = seen_responses.clone();

    let upstream = Router::new()
        .route(
            "/v1/chat/completions",
            post(move |Json(body): Json<Value>| {
                let log = seen_chat_clone.clone();
                async move {
                    log.lock().unwrap().push(body.clone());
                    Json(json!({
                        "id": "chatcmpl-dropin-ok",
                        "object": "chat.completion",
                        "created": 1700000000,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": { "role": "assistant", "content": "PONG" },
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 12, "completion_tokens": 3, "total_tokens": 15 }
                    }))
                }
            }),
        )
        .route(
            "/v1/responses",
            post(move |Json(body): Json<Value>| {
                let log = seen_responses_clone.clone();
                async move {
                    log.lock().unwrap().push(body.clone());
                    Json(json!({
                        "id": "resp_dropin_ok",
                        "object": "response",
                        "status": "completed",
                        "model": body["model"],
                        "output": [{
                            "id": "msg_dropin_1",
                            "type": "message",
                            "role": "assistant",
                            "status": "completed",
                            "content": [{ "type": "output_text", "text": "PONG", "annotations": [] }]
                        }],
                        "usage": {
                            "input_tokens": 10,
                            "output_tokens": 2,
                            "total_tokens": 12
                        }
                    }))
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "dropin-conformance-key", &["*".into()], 3600)
        .await
        .unwrap();

    // 1. Create a managed OpenAI-compatible Provider with 4 models before platform_currency is set.
    let (status, _, supplier) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Dropin Provider" })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {supplier}"
    );
    let provider_id = supplier["data"]["id"].as_str().unwrap().to_owned();

    let (status, _, conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Dropin Key",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-dropin-upstream-key",
            "enabled": true,
            "supplier_id": provider_id
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {conn}"
    );
    let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();
    let conn_uuid = Uuid::parse_str(&conn_id).unwrap();

    for (alias, upstream_model, supported_params) in [
        (
            "dropin/reasoning-ok",
            "reasoning-model",
            json!(["temperature", "tools", "reasoning"]),
        ),
        (
            "dropin/non-reasoning",
            "plain-model",
            json!(["temperature", "tools", "response_format"]),
        ),
        (
            "dropin/zero-priced",
            "paid-upstream-model",
            json!(["temperature"]),
        ),
        (
            "legacy/cny-only",
            "legacy-cny-model",
            json!(["temperature"]),
        ),
    ] {
        let (status, _, res) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
            Some(ADMIN),
            Some(json!({
                "alias": alias,
                "upstream_model": upstream_model,
                "public_catalog": true,
                "enabled": true,
                "capabilities": {
                    "supports_responses": true,
                    "catalog": {
                        "supported_parameters": supported_params,
                        "input_modalities": ["text"],
                        "output_modalities": ["text"]
                    }
                }
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "model {alias}: {status} {res}"
        );
    }

    // 2. Seed legacy CNY offer + CNY Standard Price on legacy/cny-only BEFORE locking USD.
    let (status, _, cny_offer) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{provider_id}/offers"),
        Some(ADMIN),
        Some(json!({
            "model_alias": "legacy/cny-only",
            "currency": "CNY",
            "prompt_rate": "500",
            "completion_rate": "1000",
            "activate": true
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {cny_offer}"
    );
    let (status, _, cny_retail) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        Some(ADMIN),
        Some(json!({
            "model_alias": "legacy/cny-only",
            "currency": "CNY",
            "schedule": {
                "kind": "text",
                "prompt_rate": "1000",
                "completion_rate": "2000",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "request_fee_nanos": "0",
                "minimum_charge_nanos": "0",
                "context_tiers": []
            },
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "Legacy CNY price before USD migration"
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{status} {cny_retail}"
    );

    // 3. Configure platform_currency = USD, grant USD unlimited credit, and seed USD offers & Standard Prices.
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency, unlimited_credit) \
         VALUES($1, $2, 'USD', true) \
         ON CONFLICT (organization_id, currency) DO UPDATE SET unlimited_credit = true",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();

    for (alias, offer_prompt, offer_completion, sell_prompt, sell_completion) in [
        ("dropin/reasoning-ok", "400", "800", "1000", "2000"),
        ("dropin/non-reasoning", "400", "800", "1000", "2000"),
        ("dropin/zero-priced", "400", "800", "0", "0"),
    ] {
        let (status, _, offer) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{provider_id}/offers"),
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "prompt_rate": offer_prompt,
                "completion_rate": offer_completion,
                "activate": true
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "offer {alias}: {status} {offer}"
        );
        let (status, _, retail) = json_call(
            &app,
            Method::POST,
            "/api/v1/admin/pricing/standard-prices",
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "schedule": {
                    "kind": "text",
                    "prompt_rate": sell_prompt,
                    "completion_rate": sell_completion,
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null,
                    "request_fee_nanos": "0",
                    "minimum_charge_nanos": "0",
                    "context_tiers": []
                },
                "expected_version": "0",
                "idempotency_key": Uuid::new_v4(),
                "reason": format!("USD retail price for {alias}")
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "retail {alias}: {status} {retail}"
        );
    }

    // 4. Create a commercial route pool using candidate_tariff without its own retail price.
    let (status, _, pool_res) = json_call(
        &app,
        Method::PUT,
        "/api/v1/admin/routing",
        Some(ADMIN),
        Some(json!({
            "alias": "slides/dropin-flash",
            "organization_id": null,
            "public_catalog": true,
            "billing_mode": "candidate_tariff",
            "enabled": true,
            "expected_revision": 0,
            "candidates": [{
                "alias": "dropin/reasoning-ok",
                "priority": 100,
                "weight": 1,
                "enabled": true
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pool_res}");

    // 5. Callable-model truth on GET /v1/models and Admin /api/v1/models?include_uncallable=true.
    let (status, _, v1_models) = json_call(
        &app,
        Method::GET,
        "/v1/models",
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v1_models}");
    let callable_ids: std::collections::BTreeSet<String> = v1_models["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            assert_eq!(
                entry["callable"], true,
                "every /v1/models item must be callable: {entry}"
            );
            entry["id"].as_str().unwrap().to_owned()
        })
        .collect();
    assert!(
        callable_ids.contains("dropin/reasoning-ok"),
        "{callable_ids:?}"
    );
    assert!(
        callable_ids.contains("dropin/non-reasoning"),
        "{callable_ids:?}"
    );
    assert!(
        callable_ids.contains("slides/dropin-flash"),
        "{callable_ids:?}"
    );
    assert!(
        !callable_ids.contains("legacy/cny-only"),
        "cross-currency legacy model must NOT be advertised in /v1/models: {callable_ids:?}"
    );
    assert!(
        !callable_ids.contains("dropin/zero-priced"),
        "$0 customer price on paid route must NOT be advertised in /v1/models: {callable_ids:?}"
    );

    let (status, _, admin_models) = json_call(
        &app,
        Method::GET,
        "/api/v1/models?include_uncallable=true",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{admin_models}");
    let find_admin_model = |id: &str| {
        admin_models["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"].as_str() == Some(id))
            .cloned()
            .unwrap_or_else(|| panic!("expected {id} in admin models: {admin_models}"))
    };
    let zero_entry = find_admin_model("dropin/zero-priced");
    assert_eq!(zero_entry["callable"], false, "{zero_entry}");
    assert!(
        zero_entry["readiness_issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("zero_price_on_paid_route")),
        "expected zero_price_on_paid_route issue: {zero_entry}"
    );
    let legacy_entry = find_admin_model("legacy/cny-only");
    assert_eq!(legacy_entry["callable"], false, "{legacy_entry}");
    assert!(
        legacy_entry["readiness_issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("selling_price_missing")),
        "expected selling_price_missing on cross-currency legacy model: {legacy_entry}"
    );

    // Direct calls to uncallable models must fail cleanly with 503 and zero admin leakage.
    for uncallable in ["legacy/cny-only", "dropin/zero-priced"] {
        let (status, _, err_body) = json_call(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&workspace_key.token),
            Some(json!({
                "model": uncallable,
                "messages": [{ "role": "user", "content": "Hello" }],
                "max_tokens": 16
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{uncallable}: {err_body}"
        );
        assert!(
            !err_body.to_string().contains("Admin"),
            "customer inference error must never leak Admin copy: {err_body}"
        );
    }

    // Commercial pool alias resolves candidate pricing and succeeds with 200 OK.
    let (status, _, pool_reply) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "slides/dropin-flash",
            "messages": [{ "role": "user", "content": "Pool ping" }],
            "max_tokens": 32
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "candidate_tariff commercial pool must resolve candidate pricing and return 200: {pool_reply}"
    );

    // 6. Active credential cooldown removes models from /v1/models and reports credential_cooling_down.
    sqlx::query(
        "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until, tripped_at, recovery_required) \
         VALUES($1, now() + interval '5 minutes', now() - interval '2 seconds', TRUE) \
         ON CONFLICT (vendor_id) DO UPDATE SET cooldown_until = EXCLUDED.cooldown_until, \
         tripped_at = EXCLUDED.tripped_at, recovery_required = TRUE",
    )
    .bind(conn_uuid)
    .execute(&pool)
    .await
    .unwrap();

    let (status, _, cooling_v1) = json_call(
        &app,
        Method::GET,
        "/v1/models",
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cooling_v1}");
    assert!(
        cooling_v1["data"].as_array().unwrap().is_empty(),
        "cooling-down routes must not appear as callable in /v1/models: {cooling_v1}"
    );
    let (status, _, cooling_admin) = json_call(
        &app,
        Method::GET,
        "/api/v1/models?include_uncallable=true",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cooling_admin}");
    let cooling_entry = cooling_admin["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"].as_str() == Some("dropin/reasoning-ok"))
        .cloned()
        .unwrap();
    assert_eq!(cooling_entry["callable"], false, "{cooling_entry}");
    assert!(
        cooling_entry["readiness_issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("credential_cooling_down")),
        "expected credential_cooling_down issue: {cooling_entry}"
    );

    // Manual DELETE /cooldown without new execution evidence MUST be rejected (409).
    let (status, _, clear_res) = json_call(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/providers/connections/{conn_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{clear_res}");
    assert_eq!(clear_res["error"]["code"], "verification_evidence_required");

    // Recover legitimately via an explicitly budgeted live verification probe.
    let (status, _, probe_res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{conn_id}/health"),
        Some(ADMIN),
        Some(json!({
            "aliases": ["dropin/reasoning-ok"],
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": Uuid::new_v4()
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{probe_res}");
    assert_eq!(probe_res["data"]["healthy"], 1, "{probe_res}");

    // 7. OpenRouter / OpenAI drop-in Chat requests on reasoning-capable & non-reasoning routes.
    seen_chat.lock().unwrap().clear();
    let (status, _, res1) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "dropin/reasoning-ok",
            "messages": [{ "role": "user", "content": "Drop-in zero budget" }],
            "max_tokens": 32,
            "max_completion_tokens": null,
            "stream_options": null,
            "reasoning": { "max_tokens": 0, "exclude": true },
            "include_reasoning": false,
            "top_k": 40,
            "min_p": 0.05,
            "repetition_penalty": 1.0,
            "metadata": { "app": "decken" },
            "provider": { "allow_fallbacks": true },
            "transforms": ["middle-out"],
            "route": "fallback",
            "store": false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{res1}");
    {
        let forwarded = seen_chat.lock().unwrap();
        let last = forwarded.last().unwrap();
        assert_eq!(
            last["reasoning"],
            json!({ "enabled": false, "exclude": true }),
            "max_tokens: 0 must normalize to enabled: false: {last}"
        );
        assert!(
            last.get("provider").is_none(),
            "provider hint must be stripped: {last}"
        );
        assert!(
            last.get("route").is_none(),
            "route hint must be stripped: {last}"
        );
        assert!(
            last.get("transforms").is_none(),
            "non-OpenRouter transforms hint must be stripped: {last}"
        );
    }

    // Explicitly non-reasoning route must strip benign disable hints and return 200 OK.
    for payload in [
        json!({ "reasoning": { "max_tokens": 0 } }),
        json!({ "reasoning": { "enabled": false } }),
        json!({ "reasoning_effort": "none" }),
        json!({ "include_reasoning": false }),
    ] {
        let mut req = json!({
            "model": "dropin/non-reasoning",
            "messages": [{ "role": "user", "content": "Non-reasoning drop-in" }],
            "max_tokens": 32
        });
        req.as_object_mut()
            .unwrap()
            .extend(payload.as_object().unwrap().clone());
        let (status, _, res) = json_call(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&workspace_key.token),
            Some(req),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "payload {payload}: {res}");
        {
            let forwarded = seen_chat.lock().unwrap();
            let last = forwarded.last().unwrap();
            assert!(
                last.get("reasoning").is_none(),
                "disable hint should be stripped: {last}"
            );
            assert!(
                last.get("reasoning_effort").is_none(),
                "disable hint should be stripped: {last}"
            );
            assert!(
                last.get("include_reasoning").is_none(),
                "disable hint should be stripped: {last}"
            );
        }
    }

    // 8. Responses API drop-in reasoning controls.
    seen_responses.lock().unwrap().clear();
    let (status, _, resp1) = json_call(
        &app,
        Method::POST,
        "/v1/responses",
        Some(&workspace_key.token),
        Some(json!({
            "model": "dropin/reasoning-ok",
            "input": "Responses zero budget",
            "max_output_tokens": 32,
            "reasoning": { "max_tokens": 0 }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp1}");
    {
        let forwarded = seen_responses.lock().unwrap();
        let last = forwarded.last().unwrap();
        assert_eq!(
            last["reasoning"]["effort"],
            json!("none"),
            "Responses reasoning.max_tokens=0 must normalize to effort=none: {last}"
        );
    }

    for payload in [
        json!({ "reasoning": { "max_tokens": 0 } }),
        json!({ "reasoning": { "enabled": false } }),
        json!({ "reasoning_effort": "none" }),
    ] {
        let mut req = json!({
            "model": "dropin/non-reasoning",
            "input": "Responses non-reasoning disable",
            "max_output_tokens": 32
        });
        req.as_object_mut()
            .unwrap()
            .extend(payload.as_object().unwrap().clone());
        let (status, _, resp) = json_call(
            &app,
            Method::POST,
            "/v1/responses",
            Some(&workspace_key.token),
            Some(req),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "Responses benign disable on non-reasoning route must not 501 ({payload}): {resp}"
        );
        {
            let forwarded = seen_responses.lock().unwrap();
            let last = forwarded.last().unwrap();
            assert!(
                last.get("reasoning").is_none(),
                "Responses benign disable on non-reasoning route must be stripped: {last}"
            );
        }
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn image_generation_chat_bridge_direct_openai_and_discovery_suite(pool: PgPool) {
    let seen_chat = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_images = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_chat_clone = seen_chat.clone();
    let seen_images_clone = seen_images.clone();

    const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    let upstream = Router::new()
        .route(
            "/v1/chat/completions",
            post(move |Json(body): Json<Value>| {
                let log = seen_chat_clone.clone();
                async move {
                    log.lock().unwrap().push(body.clone());
                    Json(json!({
                        "id": "chatcmpl-img-1",
                        "object": "chat.completion",
                        "created": 1700000100,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": {
                                "role": "assistant",
                                "content": "Rendered minimalist lighthouse",
                                "images": [{
                                    "type": "image_url",
                                    "image_url": {
                                        "url": format!("data:image/png;base64,{TINY_PNG_B64}")
                                    }
                                }]
                            },
                            "finish_reason": "stop"
                        }],
                        "usage": {
                            "prompt_tokens": 20,
                            "completion_tokens": 1290,
                            "total_tokens": 1310,
                            "cost": 0.039
                        }
                    }))
                }
            }),
        )
        .route(
            "/v1/images/generations",
            post(move |Json(body): Json<Value>| {
                let log = seen_images_clone.clone();
                async move {
                    log.lock().unwrap().push(body.clone());
                    Json(json!({
                        "created": 1700000200,
                        "data": [{
                            "b64_json": TINY_PNG_B64,
                            "revised_prompt": "Direct OpenAI image result"
                        }],
                        "usage": {
                            "input_tokens": 18,
                            "output_tokens": 1024,
                            "total_tokens": 1042,
                            "upstream_inference_cost": 0.04
                        }
                    }))
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "image-gen-key", &["*".into()], 3600)
        .await
        .unwrap();

    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency, unlimited_credit) \
         VALUES($1, $2, 'USD', true) \
         ON CONFLICT (organization_id, currency) DO UPDATE SET unlimited_credit = true",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();

    // 1. Create Provider + connection with 3 models:
    //    - img/chat-bridge (output_modalities: ["text", "image"] -> bridges /v1/images/generations to /chat/completions)
    //    - img/direct-openai (output_modalities: ["image"] -> forwards directly to /images/generations)
    //    - img/text-only (output_modalities: ["text"] -> must reject image generation with 501)
    let (_, _, supplier) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Image Studio Provider" })),
    )
    .await;
    let provider_id = supplier["data"]["id"].as_str().unwrap().to_owned();
    let (_, _, conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Image Studio Key",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-image-upstream",
            "enabled": true,
            "supplier_id": provider_id
        })),
    )
    .await;
    let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();

    for (alias, upstream_model, outputs) in [
        (
            "img/chat-bridge",
            "gemini-2.5-flash-image-preview",
            json!(["text", "image"]),
        ),
        ("img/direct-openai", "gpt-image-1", json!(["image"])),
        ("img/text-only", "plain-chat-model", json!(["text"])),
    ] {
        let (status, _, res) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
            Some(ADMIN),
            Some(json!({
                "alias": alias,
                "upstream_model": upstream_model,
                "public_catalog": true,
                "enabled": true,
                "capabilities": {
                    "catalog": {
                        "input_modalities": ["text"],
                        "output_modalities": outputs
                    }
                }
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{alias}: {status} {res}"
        );

        let (status, _, offer) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{provider_id}/offers"),
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "prompt_rate": "300",
                "completion_rate": "30000",
                "activate": true
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{offer}"
        );

        let (status, _, retail) = json_call(
            &app,
            Method::POST,
            "/api/v1/admin/pricing/standard-prices",
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "schedule": {
                    "kind": "text",
                    "prompt_rate": "500",
                    "completion_rate": "40000",
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null,
                    "request_fee_nanos": "0",
                    "minimum_charge_nanos": "0",
                    "context_tiers": []
                },
                "expected_version": "0",
                "idempotency_key": Uuid::new_v4(),
                "reason": format!("USD retail price for {alias}")
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{retail}"
        );
    }

    // 2. Discovery: /v1/models and /catalog/v1/models expose image_generation & generation_capabilities.image
    let (status, _, models) = json_call(
        &app,
        Method::GET,
        "/v1/models",
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{models}");
    let find_model = |id: &str| {
        models["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"].as_str() == Some(id))
            .cloned()
            .unwrap()
    };
    assert_eq!(
        find_model("img/chat-bridge")["capabilities"]["image_generation"],
        true
    );
    assert_eq!(
        find_model("img/direct-openai")["capabilities"]["image_generation"],
        true
    );
    assert_eq!(
        find_model("img/text-only")["capabilities"]["image_generation"],
        false
    );

    let (status, _, public_cat) =
        json_call(&app, Method::GET, "/catalog/v1/models", None, None).await;
    assert_eq!(status, StatusCode::OK, "{public_cat}");
    let bridge_cat = public_cat["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"].as_str() == Some("img/chat-bridge"))
        .unwrap();
    assert_eq!(bridge_cat["generation_capabilities"]["image"], true);
    assert_eq!(bridge_cat["capabilities"]["image_generation"], true);

    // 3. OpenRouter-compatible Chat Completions image output (modalities + image_config)
    let (status, _, chat_img) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "img/chat-bridge",
            "messages": [{ "role": "user", "content": "Draw a minimalist lighthouse" }],
            "modalities": ["image", "text"],
            "image_config": { "aspect_ratio": "16:9", "image_size": "1K" }
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "chat image output failed: {chat_img}"
    );
    assert_eq!(
        chat_img["choices"][0]["message"]["images"][0]["image_url"]["url"],
        format!("data:image/png;base64,{TINY_PNG_B64}")
    );
    // Upstream wholesale cost (0.039) must be stripped and replaced with Niu's settled customer charge.
    assert_ne!(
        chat_img["usage"]["cost"],
        json!(0.039),
        "upstream wholesale cost must never leak: {chat_img}"
    );
    assert!(
        chat_img["usage"]["cost"].is_number(),
        "customer-billed usage.cost should be injected for priced models: {chat_img}"
    );

    // Text-only model must reject chat image output with 501 before admission
    let (status, _, chat_img_denied) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "img/text-only",
            "messages": [{ "role": "user", "content": "Draw a lighthouse" }],
            "modalities": ["image", "text"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{chat_img_denied}");

    // 4. POST /v1/images/generations on chat-image bridge model
    seen_chat.lock().unwrap().clear();
    let (status, headers, bridged) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "img/chat-bridge",
            "prompt": "Minimalist architectural bridge at dusk",
            "size": "1792x1024",
            "n": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "bridged /v1/images/generations failed: {bridged}"
    );
    assert!(headers.get("x-niu-attempt-id").is_some());
    assert_eq!(bridged["model"], "img/chat-bridge");
    assert_eq!(bridged["data"][0]["b64_json"], TINY_PNG_B64);
    assert_eq!(
        bridged["data"][0]["revised_prompt"],
        "Rendered minimalist lighthouse"
    );
    assert_eq!(bridged["usage"]["input_tokens"], 20);
    assert_eq!(bridged["usage"]["output_tokens"], 1290);
    // Upstream wholesale cost (0.039) must be stripped and replaced with Niu's settled customer charge.
    assert_ne!(bridged["usage"]["cost"], json!(0.039));
    assert!(bridged["usage"]["cost"].is_number());
    {
        let forwarded = seen_chat.lock().unwrap();
        let last = forwarded.last().unwrap();
        assert_eq!(last["modalities"], json!(["image", "text"]));
        assert_eq!(
            last["image_config"],
            json!({ "aspect_ratio": "16:9", "image_size": "2K" })
        );
    }

    // 5. POST /v1/images/generations on direct OpenAI-compatible image route
    seen_images.lock().unwrap().clear();
    let (status, headers, direct) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "img/direct-openai",
            "prompt": "Watercolor mountain horizon",
            "size": "1024x1024",
            "quality": "high"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "direct /v1/images/generations failed: {direct}"
    );
    assert!(headers.get("x-niu-attempt-id").is_some());
    assert_eq!(direct["model"], "img/direct-openai");
    assert_eq!(direct["data"][0]["b64_json"], TINY_PNG_B64);
    assert!(direct["usage"].get("upstream_inference_cost").is_none());
    {
        let forwarded = seen_images.lock().unwrap();
        let last = forwarded.last().unwrap();
        assert_eq!(last["model"], "gpt-image-1");
        assert_eq!(last["prompt"], "Watercolor mountain horizon");
    }

    // 6. POST /v1/images/generations on text-only model must reject with 501 before admission
    let (status, _, direct_denied) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "img/text-only",
            "prompt": "This model cannot generate images"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{direct_denied}");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn native_gemini_image_generation_and_isolated_probe_recovery_suite(pool: PgPool) {
    let seen_gemini = Arc::new(Mutex::new(Vec::<(Option<String>, Value)>::new()));
    let seen_or = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_gemini_clone = seen_gemini.clone();
    let seen_or_clone = seen_or.clone();

    const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    let upstream = Router::new()
        .route(
            "/v1beta/models/{model_action}",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let log = seen_gemini_clone.clone();
                async move {
                    let api_key = headers
                        .get("x-goog-api-key")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    log.lock().unwrap().push((api_key, body.clone()));
                    let modalities = body
                        .pointer("/generationConfig/responseModalities")
                        .and_then(Value::as_array);
                    let text_only = modalities
                        .is_some_and(|arr| arr.len() == 1 && arr[0].as_str() == Some("TEXT"));
                    if text_only {
                        Json(json!({
                            "modelVersion": "gemini-2.5-flash-image",
                            "candidates": [{
                                "index": 0,
                                "content": {
                                    "role": "model",
                                    "parts": [{ "text": "OK" }]
                                },
                                "finishReason": "STOP"
                            }],
                            "usageMetadata": {
                                "promptTokenCount": 6,
                                "candidatesTokenCount": 2,
                                "totalTokenCount": 8
                            }
                        }))
                    } else {
                        Json(json!({
                            "modelVersion": "gemini-2.5-flash-image",
                            "candidates": [{
                                "index": 0,
                                "content": {
                                    "role": "model",
                                    "parts": [
                                        { "text": "planning strokes", "thought": true },
                                        { "text": "Minimalist cobalt square on white" },
                                        {
                                            "inlineData": {
                                                "mimeType": "image/png",
                                                "data": TINY_PNG_B64
                                            }
                                        }
                                    ]
                                },
                                "finishReason": "STOP"
                            }],
                            "usageMetadata": {
                                "promptTokenCount": 14,
                                "candidatesTokenCount": 1290,
                                "totalTokenCount": 1304,
                                "cachedContentTokenCount": 0
                            }
                        }))
                    }
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |Json(body): Json<Value>| {
                let log = seen_or_clone.clone();
                async move {
                    log.lock().unwrap().push(body.clone());
                    Json(json!({
                        "id": "chatcmpl-or-probe-1",
                        "object": "chat.completion",
                        "created": 1700000300,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": { "role": "assistant", "content": "OK" },
                            "finish_reason": "stop"
                        }],
                        "usage": {
                            "prompt_tokens": 8,
                            "completion_tokens": 2,
                            "total_tokens": 10
                        }
                    }))
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_addr = listener.local_addr().unwrap();
    let gemini_base = format!("http://{base_addr}/v1beta");
    let openrouter_base = format!("http://{base_addr}/v1");
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "gemini-image-key", &["*".into()], 3600)
        .await
        .unwrap();

    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency, unlimited_credit) \
         VALUES($1, $2, 'USD', true) \
         ON CONFLICT (organization_id, currency) DO UPDATE SET unlimited_credit = true",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();

    // 1. Native Gemini image provider + connection + offer + retail price
    let (_, _, g_supplier) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Native Gemini Image Provider" })),
    )
    .await;
    let g_provider_id = g_supplier["data"]["id"].as_str().unwrap().to_owned();
    let (_, _, g_conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Gemini Image Key",
            "adapter": "gemini",
            "api_base": gemini_base,
            "api_key": "AIza-test-native-image",
            "enabled": true,
            "supplier_id": g_provider_id
        })),
    )
    .await;
    let g_conn_id: Uuid = g_conn["data"]["id"].as_str().unwrap().parse().unwrap();
    let g_conn_rev = g_conn["data"]["revision"].as_i64().unwrap();

    let (status, _, res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{g_conn_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "google/gemini-2.5-flash-image",
            "upstream_model": "gemini-2.5-flash-image",
            "public_catalog": true,
            "enabled": true,
            "capabilities": {
                "supports_generate_content": true,
                "supports_generate_content_streaming": true,
                "catalog": {
                    "context_length": 32768,
                    "max_completion_tokens": 32768
                }
            }
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{res}"
    );

    let (status, _, offer) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{g_provider_id}/offers"),
        Some(ADMIN),
        Some(json!({
            "model_alias": "google/gemini-2.5-flash-image",
            "currency": "USD",
            "prompt_rate": "300000000",
            "completion_rate": "30000000000",
            "activate": true
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{offer}"
    );

    let (status, _, retail) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        Some(ADMIN),
        Some(json!({
            "model_alias": "google/gemini-2.5-flash-image",
            "currency": "USD",
            "schedule": {
                "kind": "text",
                "prompt_rate": "400000000",
                "completion_rate": "35000000000",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "request_fee_nanos": "0",
                "minimum_charge_nanos": "0",
                "context_tiers": []
            },
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "USD retail price for native Gemini image model"
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{retail}"
    );

    // 2. Verify /v1/models and /catalog/v1/models advertise image_generation: true
    let (status, _, models) = json_call(
        &app,
        Method::GET,
        "/v1/models",
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let m = models["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "google/gemini-2.5-flash-image")
        .expect("native Gemini image model listed in /v1/models");
    assert_eq!(m["capabilities"]["image_generation"], true);
    assert_eq!(m["capabilities"]["generate_content"], true);

    let (status, _, catalog) = json_call(&app, Method::GET, "/catalog/v1/models", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let cm = catalog["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "google/gemini-2.5-flash-image")
        .expect("native Gemini image model listed in /catalog/v1/models");
    assert_eq!(cm["capabilities"]["image_generation"], true);

    // 3. POST /v1/images/generations bridges onto native Gemini :generateContent
    let (status, headers, generated) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "google/gemini-2.5-flash-image",
            "prompt": "A minimalist cobalt square on a white background",
            "size": "1792x1024",
            "n": 1
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "native Gemini image generation failed: {generated}"
    );
    assert!(headers.get("x-niu-attempt-id").is_some());
    assert_eq!(generated["model"], "google/gemini-2.5-flash-image");
    assert_eq!(generated["data"][0]["b64_json"], TINY_PNG_B64);
    assert_eq!(
        generated["data"][0]["revised_prompt"],
        "Minimalist cobalt square on white"
    );
    assert_eq!(generated["usage"]["input_tokens"], 14);
    assert_eq!(generated["usage"]["output_tokens"], 1290);
    {
        let calls = seen_gemini.lock().unwrap();
        let (key_hdr, payload) = calls.last().unwrap();
        assert_eq!(key_hdr.as_deref(), Some("AIza-test-native-image"));
        assert_eq!(
            payload.pointer("/generationConfig/responseModalities"),
            Some(&json!(["IMAGE", "TEXT"]))
        );
        assert_eq!(
            payload.pointer("/generationConfig/imageConfig"),
            Some(&json!({ "aspectRatio": "16:9", "imageSize": "2K" }))
        );
    }

    // 4. Isolate the native Gemini image route -> 503 on traffic -> recover via bounded text-only /health probe
    state
        .store
        .record_vendor_model_unhealthy_for_revision(
            g_conn_id,
            Some(g_conn_rev),
            "google/gemini-2.5-flash-image",
            "refused",
            Some(403),
            30,
            None,
        )
        .await
        .unwrap();

    let (status, _, blocked) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "google/gemini-2.5-flash-image",
            "prompt": "Blocked while isolated"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{blocked}");

    seen_gemini.lock().unwrap().clear();
    let (status, _, probe) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{g_conn_id}/health"),
        Some(ADMIN),
        Some(json!({
            "aliases": ["google/gemini-2.5-flash-image"],
            "limit": 1,
            "expected_revision": g_conn_rev,
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 50_000_000,
            "probe_budget_currency": "USD",
            "idempotency_key": Uuid::new_v4()
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "health probe failed: {probe}");
    assert_eq!(probe["data"]["healthy"], 1, "{probe}");
    assert_eq!(probe["data"]["results"][0]["status"], "healthy", "{probe}");
    {
        let calls = seen_gemini.lock().unwrap();
        let (_, payload) = calls
            .last()
            .expect("expected bounded Gemini recovery probe");
        assert_eq!(
            payload.pointer("/generationConfig/responseModalities"),
            Some(&json!(["TEXT"]))
        );
        assert_eq!(
            payload.pointer("/generationConfig/maxOutputTokens"),
            Some(&json!(16))
        );
    }

    // After recovery, live image generation succeeds again
    let (status, _, recovered_gen) = json_call(
        &app,
        Method::POST,
        "/v1/images/generations",
        Some(&workspace_key.token),
        Some(json!({
            "model": "google/gemini-2.5-flash-image",
            "prompt": "Recovered image generation"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{recovered_gen}");

    // 5. OpenRouter chat-image isolated route also recovers via bounded text-only modalities: ["text"] probe
    let (_, _, or_supplier) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "OpenRouter Image Recovery Provider" })),
    )
    .await;
    let or_provider_id = or_supplier["data"]["id"].as_str().unwrap().to_owned();
    let (_, _, or_conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "OpenRouter Image Key",
            "adapter": "openrouter",
            "api_base": openrouter_base,
            "api_key": "sk-or-test-image",
            "enabled": true,
            "supplier_id": or_provider_id
        })),
    )
    .await;
    let or_conn_id: Uuid = or_conn["data"]["id"].as_str().unwrap().parse().unwrap();
    let or_conn_rev = or_conn["data"]["revision"].as_i64().unwrap();

    let (status, _, res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{or_conn_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "or/gemini-2.5-flash-image",
            "upstream_model": "google/gemini-2.5-flash-image",
            "public_catalog": true,
            "enabled": true,
            "capabilities": {
                "catalog": {
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text", "image"]
                }
            }
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{res}"
    );

    let (status, _, offer) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{or_provider_id}/offers"),
        Some(ADMIN),
        Some(json!({
            "model_alias": "or/gemini-2.5-flash-image",
            "currency": "USD",
            "prompt_rate": "300000000",
            "completion_rate": "2500000000",
            "activate": true
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{offer}"
    );

    state
        .store
        .record_vendor_model_unhealthy_for_revision(
            or_conn_id,
            Some(or_conn_rev),
            "or/gemini-2.5-flash-image",
            "refused",
            Some(403),
            30,
            None,
        )
        .await
        .unwrap();

    seen_or.lock().unwrap().clear();
    let (status, _, or_probe) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{or_conn_id}/health"),
        Some(ADMIN),
        Some(json!({
            "aliases": ["or/gemini-2.5-flash-image"],
            "limit": 1,
            "expected_revision": or_conn_rev,
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 50_000_000,
            "probe_budget_currency": "USD",
            "idempotency_key": Uuid::new_v4()
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "OpenRouter health probe failed: {or_probe}"
    );
    assert_eq!(or_probe["data"]["healthy"], 1, "{or_probe}");
    assert_eq!(
        or_probe["data"]["results"][0]["status"], "healthy",
        "{or_probe}"
    );
    {
        let calls = seen_or.lock().unwrap();
        let payload = calls
            .last()
            .expect("expected bounded OpenRouter recovery probe");
        assert_eq!(payload["modalities"], json!(["text"]));
        assert_eq!(payload["max_tokens"], json!(16));
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn wave_c_dropin_limits_allowlists_referee_and_sanitized_errors_suite(pool: PgPool) {
    let seen_bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_clone = seen_bodies.clone();

    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let log = seen_clone.clone();
            async move {
                log.lock().unwrap().push(body.clone());
                let prompt = body
                    .pointer("/messages/0/content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if prompt == "trigger_dim_error" {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({
                            "error": {
                                "message": "Image dimensions must be at least 28x28 pixels",
                                "type": "invalid_request_error"
                            }
                        })),
                    )
                        .into_response();
                }
                if prompt == "trigger_secret_error" {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({
                            "error": {
                                "message": "Invalid api_key sk-secret12345678 at https://internal.provider/v1"
                            }
                        })),
                    )
                        .into_response();
                }
                if prompt == "trigger_429" {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(axum::http::header::RETRY_AFTER, "17")],
                        Json(json!({
                            "error": {
                                "message": "Model concurrency limit reached, retry shortly",
                                "code": "rate_limit_exceeded"
                            }
                        })),
                    )
                        .into_response();
                }
                if prompt == "trigger_fenced_json" {
                    return Json(json!({
                        "id": "chatcmpl-fenced",
                        "object": "chat.completion",
                        "created": 1700000000,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": { "role": "assistant", "content": "```json\n{\"ok\":true}\n```" },
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 35 }
                    }))
                    .into_response();
                }
                if prompt == "trigger_qwen_tool_stop" {
                    return Json(json!({
                        "id": "chatcmpl-qwen-tool",
                        "object": "chat.completion",
                        "created": 1700000000,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": {
                                "role": "assistant",
                                "content": null,
                                "tool_calls": [{
                                    "id": "call_q1",
                                    "type": "function",
                                    "function": { "name": "mcp.server.render", "arguments": "{\"slide\":1}" }
                                }]
                            },
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 12, "completion_tokens": 18, "total_tokens": 30 }
                    }))
                    .into_response();
                }
                Json(json!({
                    "id": "chatcmpl-wavec-ok",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": body["model"],
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": "OK" },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14 }
                }))
                .into_response()
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "wave-c-key", &["*".into()], 3600)
        .await
        .unwrap();

    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_balance_accounts(id, organization_id, currency, unlimited_credit) \
         VALUES($1, $2, 'USD', true) \
         ON CONFLICT (organization_id, currency) DO UPDATE SET unlimited_credit = true",
    )
    .bind(Uuid::new_v4())
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();

    let (_, _, supplier) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(ADMIN),
        Some(json!({ "name": "Wave C Provider" })),
    )
    .await;
    let provider_id = supplier["data"]["id"].as_str().unwrap().to_owned();
    let (_, _, conn) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        Some(json!({
            "name": "Wave C Key",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-wavec-upstream",
            "enabled": true,
            "supplier_id": provider_id
        })),
    )
    .await;
    let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();
    let conn_uuid = Uuid::parse_str(&conn_id).unwrap();

    let (status, _, model_res) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
        Some(ADMIN),
        Some(json!({
            "alias": "wavec/vision-128k",
            "upstream_model": "vision-128k",
            "public_catalog": true,
            "enabled": true,
            "capabilities": {
                "catalog": {
                    "context_length": 128000,
                    "max_completion_tokens": 32768,
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"]
                }
            }
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{model_res}"
    );
    let (status, _, offer) = json_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{provider_id}/offers"),
        Some(ADMIN),
        Some(json!({
            "model_alias": "wavec/vision-128k",
            "currency": "USD",
            "prompt_rate": "500",
            "completion_rate": "1000",
            "activate": true
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{offer}"
    );
    let (status, _, retail) = json_call(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        Some(ADMIN),
        Some(json!({
            "model_alias": "wavec/vision-128k",
            "currency": "USD",
            "schedule": {
                "kind": "text",
                "prompt_rate": "1000",
                "completion_rate": "2000",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "request_fee_nanos": "0",
                "minimum_charge_nanos": "0",
                "context_tiers": []
            },
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "Wave C USD retail price"
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "{retail}"
    );

    // 1. niu-e8z1.12: GET /v1/models exposes context_length & max_output_tokens (32768, not hardcoded 4096).
    let (status, _, models) = json_call(
        &app,
        Method::GET,
        "/v1/models",
        Some(&workspace_key.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{models}");
    let model_entry = models["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"].as_str() == Some("wavec/vision-128k"))
        .unwrap();
    assert_eq!(model_entry["context_length"], 128000);
    assert_eq!(model_entry["max_output_tokens"], 32768);

    // Caller sending max_tokens=65536 is clamped cleanly to 32768 instead of opaque HTTP 400.
    seen_bodies.lock().unwrap().clear();
    let (status, _, clamped_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{ "role": "user", "content": "clamp test" }],
            "max_tokens": 65536
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{clamped_res}");
    {
        let seen = seen_bodies.lock().unwrap();
        assert_eq!(seen.last().unwrap()["max_tokens"], 32768);
    }

    // 2. niu-e8z1.6 + niu-e8z1.7: >1.2 MiB base64 PNG image on a 128K-context priced route succeeds
    //    without HTTP 413 from payload capture AND without HTTP 400 comparing base64 bytes 1:1 to max_input_tokens!
    use base64::Engine;
    let big_png_b64 = base64::engine::general_purpose::STANDARD.encode(vec![0x89u8; 950_000]);
    assert!(big_png_b64.len() > 1_200_000);
    let (status, _, big_vision_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "Analyze this slide" },
                    { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{big_png_b64}") } }
                ]
            }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "1.2MB vision payload must not 413 or 400: {big_vision_res}"
    );

    // 3. niu-e8z1.8: OpenAI/OpenRouter/Pi SDK fields, empty tools, dotted tool names,
    //    tool images, assistant refusal/annotations/reasoning_details, malformed historical tool args.
    let small_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let (status, _, sdk_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "prompt_cache_key": "decken-session-1",
            "service_tier": "auto",
            "usage": { "include": true },
            "tools": [{
                "type": "function",
                "function": {
                    "name": "mcp.server.render",
                    "parameters": { "type": "object", "properties": {} }
                }
            }],
            "messages": [
                { "role": "user", "name": "alice", "content": "Render slide 1" },
                {
                    "role": "assistant",
                    "content": null,
                    "refusal": null,
                    "annotations": [],
                    "reasoning_content": null,
                    "reasoning_details": [{ "type": "reasoning.text", "text": "plan" }],
                    "tool_calls": [{
                        "id": "call_broken_1",
                        "type": "function",
                        "function": { "name": "mcp.server.render", "arguments": "{broken-json" }
                    }]
                },
                {
                    "role": "tool",
                    "tool_call_id": "call_broken_1",
                    "name": "mcp.server.render",
                    "content": [
                        { "type": "text", "text": "Rendered screenshot:" },
                        { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{small_png_b64}") } }
                    ]
                }
            ]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "Pi/OpenAI multi-turn tool+image shape must succeed: {sdk_res}"
    );

    // Empty tools: [] must be accepted cleanly
    let (status, _, empty_tools_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "tools": [],
            "messages": [{ "role": "user", "content": "empty tools check" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{empty_tools_res}");

    // Unsupported billed feature ('audio') returns 400 naming the exact offending field
    let (status, _, audio_err) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "audio": { "voice": "alloy", "format": "mp3" },
            "messages": [{ "role": "user", "content": "speak" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{audio_err}");
    assert!(
        audio_err["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("audio"),
        "400 must name offending field 'audio': {audio_err}"
    );

    // 4. niu-e8z1.9: Never 502-confiscate billed completions (markdown-fenced JSON or Qwen tool_calls+stop).
    let (status, headers, fenced_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "response_format": { "type": "json_object" },
            "messages": [{ "role": "user", "content": "trigger_fenced_json" }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "must not 502-destroy fenced JSON: {fenced_res}"
    );
    assert_eq!(
        headers
            .get("x-niu-output-warning")
            .and_then(|v| v.to_str().ok()),
        Some("format_mismatch")
    );
    assert!(
        fenced_res["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
            .contains("{\"ok\":true}")
    );

    let (status, _, qwen_tool_res) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "tools": [{
                "type": "function",
                "function": { "name": "mcp.server.render", "parameters": { "type": "object" } }
            }],
            "messages": [{ "role": "user", "content": "trigger_qwen_tool_stop" }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "must not 502-destroy tool_calls with finish_reason=stop: {qwen_tool_res}"
    );
    assert_eq!(
        qwen_tool_res["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
        "mcp.server.render"
    );

    // 5. niu-e8z1.17 + niu-e8z1.14: Preserve sanitized upstream 4xx/429 messages & Retry-After,
    //    while scrubbing secrets/URLs and emitting Retry-After on 503 credential cooldown.
    let (status, _, dim_err) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{ "role": "user", "content": "trigger_dim_error" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{dim_err}");
    assert_eq!(
        dim_err["error"]["message"],
        "Image dimensions must be at least 28x28 pixels"
    );

    let (status, _, secret_err) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{ "role": "user", "content": "trigger_secret_error" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{secret_err}");
    assert!(!secret_err.to_string().contains("sk-secret"));
    assert!(!secret_err.to_string().contains("https://"));

    let (status, rl_headers, rl_err) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{ "role": "user", "content": "trigger_429" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{rl_err}");
    assert_eq!(
        rl_headers
            .get(axum::http::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
        Some("17")
    );
    assert_eq!(rl_err["error"]["retry_after_seconds"], 17);

    // Active cooldown returns 503 WITH Retry-After header and retry_after_seconds
    sqlx::query(
        "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until) VALUES($1, now() + interval '2 minutes') \
         ON CONFLICT (vendor_id) DO UPDATE SET cooldown_until = EXCLUDED.cooldown_until",
    )
    .bind(conn_uuid)
    .execute(&pool)
    .await
    .unwrap();
    let (status, cd_headers, cd_err) = json_call(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&workspace_key.token),
        Some(json!({
            "model": "wavec/vision-128k",
            "messages": [{ "role": "user", "content": "cooldown check" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{cd_err}");
    assert!(
        cd_headers.get(axum::http::header::RETRY_AFTER).is_some(),
        "503 credential cooldown must emit Retry-After header"
    );
    assert!(
        cd_err["error"]["retry_after_seconds"].as_u64().is_some(),
        "503 credential cooldown must include retry_after_seconds in JSON: {cd_err}"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn multi_provider_commercial_pool_failover_on_403_404_503_zero_double_charge(pool: PgPool) {
    use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

    // Primary provider dynamically returns 403 -> 404 -> 503 depending on primary_status.
    let primary_status = Arc::new(AtomicU16::new(403));
    let primary_hits = Arc::new(AtomicUsize::new(0));
    let backup_hits = Arc::new(AtomicUsize::new(0));

    let p_status = primary_status.clone();
    let p_hits = primary_hits.clone();
    let primary_upstream = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let status_code = p_status.load(Ordering::SeqCst);
            p_hits.fetch_add(1, Ordering::SeqCst);
            async move {
                match status_code {
                    403 => (
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "error": {
                                "message": "Model is not available in your region",
                                "type": "permission_error"
                            }
                        })),
                    )
                        .into_response(),
                    404 => (
                        StatusCode::NOT_FOUND,
                        Json(json!({
                            "error": {
                                "message": "Model not found on upstream provider",
                                "type": "invalid_request_error"
                            }
                        })),
                    )
                        .into_response(),
                    _ => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({
                            "error": {
                                "message": "Upstream overloaded",
                                "type": "server_error"
                            }
                        })),
                    )
                        .into_response(),
                }
            }
        }),
    );
    let primary_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let primary_base = format!("http://{}/v1", primary_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(primary_listener, primary_upstream).await;
    });

    let b_hits = backup_hits.clone();
    let backup_upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            b_hits.fetch_add(1, Ordering::SeqCst);
            async move {
                Json(json!({
                    "id": "chatcmpl-backup-ok",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": body["model"],
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": "from:backup-provider" },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 12, "completion_tokens": 6, "total_tokens": 18 }
                }))
            }
        }),
    );
    let backup_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backup_base = format!("http://{}/v1", backup_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(backup_listener, backup_upstream).await;
    });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    Arc::make_mut(&mut state.config).models.clear();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER_A).unwrap(),
    ));
    let compiler = Arc::new(
        crate::vendors::publication::Compiler::new(
            state.config.models.clone(),
            std::collections::BTreeSet::new(),
        )
        .unwrap(),
    );
    state.store = state.store.with_route_compiler(compiler);
    state
        .store
        .bootstrap_route_registry(vec![], None)
        .await
        .unwrap();
    let app = router(state.clone());

    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let scope = state.store.default_workspace().await.unwrap();
    let workspace_key = state
        .store
        .issue_key(scope, "multi-provider-failover-key", &["*".into()], 3600)
        .await
        .unwrap();

    // Fund customer prepaid balance (finite, non-unlimited) to prove reservations release cleanly.
    let (status, _, funded) = json_call(
        &app,
        Method::POST,
        &format!(
            "/api/v1/organizations/{}/billing/funding/settled",
            scope.organization_id
        ),
        Some(ADMIN),
        Some(json!({
            "currency": "USD",
            "amount_nanos": "10000000000",
            "channel": "test-bank-settlement",
            "payment_reference": format!("failover-seed-{}", Uuid::new_v4())
        })),
    )
    .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::CREATED,
        "funding failed: {status} {funded}"
    );

    // Provision two distinct commercial Providers with active offers & standard prices.
    let mut vendor_ids = Vec::new();
    for (prov_name, base_url, alias) in [
        ("Primary Supplier", &primary_base, "primary/failover-chat"),
        ("Backup Supplier", &backup_base, "backup/failover-chat"),
    ] {
        let (_, _, prov) = json_call(
            &app,
            Method::POST,
            "/api/v1/admin/providers",
            Some(ADMIN),
            Some(json!({ "name": prov_name })),
        )
        .await;
        let prov_id = prov["data"]["id"].as_str().unwrap().to_owned();

        let (status, _, conn) = json_call(
            &app,
            Method::POST,
            "/api/v1/admin/providers/connections",
            Some(ADMIN),
            Some(json!({
                "name": format!("{prov_name} Key"),
                "adapter": "openai",
                "api_base": base_url,
                "api_key": format!("sk-{prov_name}"),
                "enabled": true,
                "supplier_id": prov_id
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{status} {conn}"
        );
        let conn_id = conn["data"]["id"].as_str().unwrap().to_owned();
        vendor_ids.push(Uuid::parse_str(&conn_id).unwrap());

        let (status, _, model_res) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{conn_id}/models"),
            Some(ADMIN),
            Some(json!({
                "alias": alias,
                "upstream_model": "gpt-failover-v1",
                "public_catalog": true,
                "enabled": true
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{status} {model_res}"
        );

        let (status, _, offer) = json_call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/offers"),
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "prompt_rate": "500000000",
                "completion_rate": "1000000000",
                "activate": true
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{status} {offer}"
        );

        let (status, _, retail) = json_call(
            &app,
            Method::POST,
            "/api/v1/admin/pricing/standard-prices",
            Some(ADMIN),
            Some(json!({
                "model_alias": alias,
                "currency": "USD",
                "schedule": {
                    "kind": "text",
                    "prompt_rate": "1000000000",
                    "completion_rate": "2000000000",
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null,
                    "request_fee_nanos": "0",
                    "minimum_charge_nanos": "0",
                    "context_tiers": []
                },
                "expected_version": "0",
                "idempotency_key": Uuid::new_v4(),
                "reason": format!("Retail price for {alias}")
            })),
        )
        .await;
        assert!(
            status == StatusCode::OK || status == StatusCode::CREATED,
            "{status} {retail}"
        );
    }

    // Create multi-provider commercial route pool: Primary (priority 100) -> Backup (priority 50).
    let (status, _, pool_res) = json_call(
        &app,
        Method::PUT,
        "/api/v1/admin/routing",
        Some(ADMIN),
        Some(json!({
            "alias": "multi/failover-chat",
            "organization_id": null,
            "public_catalog": true,
            "billing_mode": "candidate_tariff",
            "enabled": true,
            "expected_revision": 0,
            "candidates": [
                { "alias": "primary/failover-chat", "priority": 100, "weight": 1, "enabled": true },
                { "alias": "backup/failover-chat", "priority": 50, "weight": 1, "enabled": true }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pool_res}");

    // Verify transparent same-request multi-provider failover across HTTP 403, 404, and 503.
    for (idx, fail_status) in [403_u16, 404_u16, 503_u16].into_iter().enumerate() {
        // Reset per-model health and cooldown between cases so Primary is always attempted first.
        sqlx::query("DELETE FROM vendor_model_health")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM vendor_cooldowns")
            .execute(&pool)
            .await
            .unwrap();
        primary_status.store(fail_status, Ordering::SeqCst);

        let (status, _, body) = json_call(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&workspace_key.token),
            Some(json!({
                "model": "multi/failover-chat",
                "messages": [{ "role": "user", "content": format!("failover-{fail_status}") }]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "HTTP {fail_status} on primary must fail over transparently to backup provider: {body}"
        );
        assert_eq!(
            body["choices"][0]["message"]["content"],
            "from:backup-provider"
        );
        assert_eq!(
            primary_hits.load(Ordering::SeqCst),
            idx + 1,
            "primary should have been attempted for HTTP {fail_status}"
        );
        assert_eq!(
            backup_hits.load(Ordering::SeqCst),
            idx + 1,
            "backup should have served HTTP {fail_status} failover"
        );
    }

    // Confirm zero unreleased balance reservations and exact single-billing (3 operations -> 6 attempts, 3 charges).
    let open_holds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM customer_balance_reservations WHERE organization_id=$1 AND released_at IS NULL",
    )
    .bind(scope.organization_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        open_holds, 0,
        "all failed attempt reservations must be released"
    );

    let charge_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM customer_charges WHERE organization_id=$1")
            .bind(scope.organization_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        charge_count, 3,
        "each failed-over request must produce exactly one customer charge (zero double billing)"
    );

    let failed_attempt_charges: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM customer_charges c \
         JOIN gateway_retry_attempts g ON g.attempt_id = c.attempt_id \
         WHERE c.organization_id=$1 AND g.ordinal = 1",
    )
    .bind(scope.organization_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        failed_attempt_charges, 0,
        "ordinal=1 failed primary attempts must never be charged"
    );

    let retry_chains: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM gateway_retry_attempts WHERE ordinal = 2")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        retry_chains, 3,
        "all three failure modes (403, 404, 503) must record an ordinal=2 successor chain"
    );

    // Ensure two distinct provider connections were recorded across ordinal 1 and ordinal 2.
    let distinct_vendors: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT m.vendor_id) FROM managed_attempt_routes m \
         JOIN gateway_retry_attempts g ON g.attempt_id = m.attempt_id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(distinct_vendors, 2);
    assert_eq!(vendor_ids.len(), 2);
}
