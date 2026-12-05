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

    // 5. Verify the failing key entered active cooldown (policy_revision = gateway-safe-cooldown-v2)
    //    and shows cooling_down = true in the connections list.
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
    assert_eq!(cooldown["data"]["active"], true);
    assert!(cooldown["data"]["cooldown_until"].is_string());

    let (status, _, list_conns) = json_call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_conns}");
    let failing_row = list_conns["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == failing_chat_id)
        .unwrap();
    assert_eq!(failing_row["cooling_down"], true);

    // 6. Clear cooldown via DELETE and verify immediate recovery.
    let (status, _, cleared) = json_call(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/providers/connections/{failing_chat_id}/cooldown"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cleared}");
    assert_eq!(cleared["data"]["active"], false);
    assert!(cleared["data"]["cooldown_until"].is_null());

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
        "UPDATE customer_balance_accounts SET unlimited_credit = true WHERE organization_id = $1 AND currency = 'USD'",
    )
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
    sqlx::query("DELETE FROM registry_capability_backfills WHERE name = 'openai_chat_default_capabilities_v1'")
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
