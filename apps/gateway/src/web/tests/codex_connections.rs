use super::*;
use axum::response::{IntoResponse, Response};
use niu_storage::{CodexConnectionInput, StoreError};
const ALIAS: &str = "codex/test-codex-model";

async fn seed(state: &AppState, scope: niu_storage::TenantScope, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    let credentials = crate::codex::Credentials {
        access_token: format!("fixture-{name}"),
        refresh_token: "fixture-refresh".into(),
        id_token: "fixture-id-token".into(),
        scope: "offline_access resource.invoke chatgpt.tokens.use.direct".into(),
        expires_at: crate::codex::now() + 3600,
        earliest_refresh_at: None,
    };
    let ciphertext = crate::codex::encrypt(state, id, &credentials).unwrap();
    state
        .store
        .save_codex_connection(
            scope,
            CodexConnectionInput {
                id,
                name,
                subject: name,
                client_id: &format!("oaiapp_fixture_{name}"),
                credential_ciphertext: &ciphertext,
                models: &json!([{ "slug":"test-codex-model","display_name":"Codex test model" }]),
            },
            false,
        )
        .await
        .unwrap();
    id
}
async fn fixture_provider(
    State(capture): State<Captured>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let input = body
        .pointer("/input/0/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    let event = match input {
        "interrupt" => json!({"type":"response.output_text.delta","delta":"unfinished"}),
        "limit" => {
            json!({"type":"response.failed","response":{"object":"response","status":"failed","error":{"code":"subscription_sharing_usage_limit_exceeded"}}})
        }
        _ => json!({"type":"response.completed","response":{
            "id":"resp_fixture","object":"response","status":"completed","model":"test-codex-model",
            "output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hello from the subscription fixture"}]}],
            "usage":{"input_tokens":4,"output_tokens":2,"total_tokens":6},
            "cost_details":{"upstream_inference_cost":0.5}
        }}),
    };
    *capture.0.lock().unwrap() = Some((headers, body));
    (
        [("content-type", "text/event-stream")],
        format!("event: message\r\ndata: {event}\r\n\r\n"),
    )
        .into_response()
}
async fn call(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
async fn state(pool: PgPool) -> (AppState, Captured, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let capture = Captured::default();
    let upstream = Router::new()
        .route("/v1/responses", post(fixture_provider))
        .with_state(capture.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, upstream).await.unwrap();
    });
    let mut state = test_state(None, pool);
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "codex-fixture-master-key-at-least-32-characters",
        )
        .unwrap(),
    ));
    let mut runtime = crate::codex::Runtime::default();
    runtime.inference_base = Some(base);
    state.codex = Arc::new(runtime);
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    (state, capture, server)
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn private_codex_dispatch_is_scoped_encrypted_and_buffers_terminal_usage(pool: PgPool) {
    let (state, capture, server) = state(pool.clone()).await;
    let org = state.store.create_organization("Codex test").await.unwrap();
    let scope = state
        .store
        .create_project(org, "Private workspace")
        .await
        .unwrap();
    let other = state
        .store
        .create_project(org, "Other workspace")
        .await
        .unwrap();
    let id = seed(&state, scope, "first").await;
    let key = state
        .store
        .issue_key(scope, "Private key", &[ALIAS.into()], 3600)
        .await
        .unwrap();
    let foreign = state
        .store
        .issue_key(other, "Other key", &[ALIAS.into()], 3600)
        .await
        .unwrap();
    let app = router(state.clone());
    let (status, models) = call(&app, &key.token, "GET", "/v1/models", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        models["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == ALIAS)
    );
    let (_, models) = call(&app, &foreign.token, "GET", "/v1/models", Value::Null).await;
    assert!(!models.to_string().contains(ALIAS));
    let (status, response) = call(
        &app,
        &foreign.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!response.to_string().contains("fixture-"));
    assert!(capture.0.lock().unwrap().is_none());
    let (status, response) = call(
        &app,
        &key.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["model"], ALIAS);
    assert_eq!(response["usage"]["total_tokens"], 6);
    assert!(response.get("cost_details").is_none());
    let (headers, request) = capture.0.lock().unwrap().clone().unwrap();
    assert_eq!(headers["authorization"], "Bearer fixture-first");
    assert_eq!(request["model"], "test-codex-model");
    assert_eq!(request["stream"], true);
    assert_eq!(request["store"], false);
    assert!(request["input"].is_array());
    let view = state.store.codex_connections(scope).await.unwrap();
    assert!(!view[0].busy);
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains("fixture-first")
    );
    let secret = state
        .store
        .codex_connection_secret(scope, id)
        .await
        .unwrap();
    assert!(
        !secret
            .credential_ciphertext
            .windows(13)
            .any(|window| window == b"fixture-first")
    );
    let (status, chat) = call(
        &app,
        &key.token,
        "POST",
        "/v1/chat/completions",
        json!({"model":ALIAS,"messages":[{"role":"user","content":"hello"}],"stream":false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        chat["choices"][0]["message"]["content"],
        "Hello from the subscription fixture"
    );
    let (status, sampled_chat) = call(
        &app,
        &key.token,
        "POST",
        "/v1/chat/completions",
        json!({"model":ALIAS,"messages":[{"role":"user","content":"hello"}],"temperature":0.5}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sampled_chat}");
    let (_, captured_req) = capture.0.lock().unwrap().clone().unwrap();
    assert_eq!(captured_req["temperature"], 0.5);
    let path = format!("/api/v1/workspaces/{}/codex-connections", scope.project_id);
    let (status, view) = call(&app, &key.token, "GET", &path, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(view["data"].is_null());
    let (status, view) = call(
        &app,
        "niu-test-admin-token-that-is-long-1234",
        "GET",
        &path,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!view.to_string().contains("credential"));
    assert!(!view.to_string().contains("oaiapp_"));
    let (status, start) = call(
        &app,
        "niu-test-admin-token-that-is-long-1234",
        "POST",
        &format!("{path}/sign-in"),
        json!({"name":"Second account","callback_origin":"http://127.0.0.1:2566"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let auth = url::Url::parse(start["data"]["authorization_url"].as_str().unwrap()).unwrap();
    let query: HashMap<_, _> = auth.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], "dynamic_agent_client");
    assert_eq!(query["redirect_uri"], "http://127.0.0.1:2566/auth/callback");
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(query["scope"].contains("chatgpt.tokens.use.direct"));
    let host = state.store.codex_host_id().await.unwrap();
    assert_eq!(query["ext_agent_host_id"], format!("urn:uuid:{host}"));
    assert_eq!(state.store.codex_host_id().await.unwrap(), host);
    let response = app
        .clone()
        .oneshot(
            Request::get(format!(
                "/auth/callback?state={}&error=access_denied",
                query["state"]
            ))
            .body(axum::body::Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()["location"], "/suppliers?codex=cancelled");
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["referrer-policy"], "no-referrer");
    let replay = app
        .clone()
        .oneshot(
            Request::get(format!(
                "/auth/callback?state={}&error=access_denied",
                query["state"]
            ))
            .body(axum::body::Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::BAD_REQUEST);
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn private_codex_pool_preserves_uncertainty_and_selects_other_accounts(pool: PgPool) {
    let (state, _, server) = state(pool.clone()).await;
    let org = state
        .store
        .create_organization("Codex pool test")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "Private pool")
        .await
        .unwrap();
    seed(&state, scope, "first").await;
    seed(&state, scope, "second").await;
    let key = state
        .store
        .issue_key(scope, "Pool key", &[ALIAS.into()], 3600)
        .await
        .unwrap();
    let app = router(state.clone());
    let (status, _) = call(
        &app,
        &key.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"interrupt"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let view = state.store.codex_connections(scope).await.unwrap();
    assert_eq!(view.iter().filter(|a| a.busy).count(), 1);
    let reopened = niu_storage::Store::from_pool(pool.clone());
    assert_eq!(
        reopened
            .codex_connections(scope)
            .await
            .unwrap()
            .iter()
            .filter(|a| a.busy)
            .count(),
        1
    );
    let (status, _) = call(
        &app,
        &key.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        &key.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"limit"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let view = reopened.codex_connections(scope).await.unwrap();
    assert_eq!(view.iter().filter(|a| a.busy).count(), 1);
    assert_eq!(view.iter().filter(|a| a.health == "cooldown").count(), 1);
    let (status, _) = call(
        &app,
        &key.token,
        "POST",
        "/v1/responses",
        json!({"model":ALIAS,"input":"hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn private_codex_leases_are_atomic_and_pause_does_not_clear_them(pool: PgPool) {
    let (state, _, server) = state(pool).await;
    let org = state
        .store
        .create_organization("Codex lease test")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "Private pool")
        .await
        .unwrap();
    let foreign = state.store.create_project(org, "Foreign").await.unwrap();
    let id = seed(&state, scope, "only").await;
    let (left, right) = tokio::join!(
        state
            .store
            .claim_codex_connection(scope, "test-codex-model", Uuid::new_v4()),
        state
            .store
            .claim_codex_connection(scope, "test-codex-model", Uuid::new_v4())
    );
    assert_ne!(left.is_ok(), right.is_ok());
    assert!(matches!(
        left.err().or_else(|| right.err()),
        Some(StoreError::AccountUnavailable)
    ));
    assert!(
        state
            .store
            .codex_connection_secret(foreign, id)
            .await
            .is_err()
    );
    assert!(
        state
            .store
            .set_codex_connection_enabled(foreign, id, false)
            .await
            .is_err()
    );
    assert!(
        state
            .store
            .finish_codex_lease(scope, id, Uuid::new_v4(), "ready", 0)
            .await
            .is_err()
    );
    state
        .store
        .set_codex_connection_enabled(scope, id, false)
        .await
        .unwrap();
    state
        .store
        .set_codex_connection_enabled(scope, id, true)
        .await
        .unwrap();
    assert!(state.store.codex_connections(scope).await.unwrap()[0].busy);
    assert!(
        state
            .store
            .claim_codex_connection(scope, "test-codex-model", Uuid::new_v4())
            .await
            .is_err()
    );
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn private_codex_supports_streaming_tools_and_multiturn_arrays(pool: PgPool) {
    let capture = Captured::default();
    let capture_ref = capture.clone();
    let upstream = Router::new().route(
        "/v1/responses",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let capture = capture_ref.clone();
            async move {
                *capture.0.lock().unwrap() = Some((headers, body.clone()));
                let sse = concat!(
                    "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_s1\",\"object\":\"response\",\"status\":\"in_progress\",\"model\":\"test-codex-model\",\"output\":[]}}\n\n",
                    "event: response.reasoning_summary_text.delta\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"checking file\"}\n\n",
                    "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_codex_1\",\"name\":\"read_file\",\"arguments\":\"\"}}\n\n",
                    "event: response.function_call_arguments.delta\ndata: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"delta\":\"{\\\"path\\\":\\\"Cargo.toml\\\"}\"}\n\n",
                    "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_s1\",\"object\":\"response\",\"status\":\"completed\",\"model\":\"test-codex-model\",\"output\":[{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_codex_1\",\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"Cargo.toml\\\"}\"}],\"usage\":{\"input_tokens\":12,\"output_tokens\":7,\"total_tokens\":19},\"cost_details\":{\"upstream_inference_cost\":0.1}}}\n\n"
                );
                ([("content-type", "text/event-stream")], sse).into_response()
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool);
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "codex-fixture-master-key-at-least-32-characters",
        )
        .unwrap(),
    ));
    let mut runtime = crate::codex::Runtime::default();
    runtime.inference_base = Some(base);
    state.codex = Arc::new(runtime);
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;

    let org = state
        .store
        .create_organization("Codex stream")
        .await
        .unwrap();
    let scope = state.store.create_project(org, "Workspace").await.unwrap();
    seed(&state, scope, "stream-acct").await;
    let key = state
        .store
        .issue_key(scope, "Codex stream key", &[ALIAS.into()], 3600)
        .await
        .unwrap();
    let app = router(state.clone());

    // 1. Responses streaming + multi-turn array input + client tools + reasoning + max_output_tokens
    let resp_sse = app
        .clone()
        .oneshot(
            Request::post("/v1/responses")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": ALIAS,
                        "stream": true,
                        "instructions": "Be helpful",
                        "temperature": 0.2,
                        "top_p": 0.9,
                        "max_output_tokens": 1024,
                        "reasoning": {"effort": "high"},
                        "tools": [{"type": "function", "name": "read_file", "parameters": {"type": "object"}}],
                        "input": [
                            {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "inspect"}]},
                            {"type": "function_call", "call_id": "prev_1", "name": "read_file", "arguments": "{\"path\":\"README.md\"}"},
                            {"type": "function_call_output", "call_id": "prev_1", "output": "ok"}
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_sse.status(), StatusCode::OK);
    let resp_text = String::from_utf8(
        resp_sse
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(resp_text.contains("response.function_call_arguments.delta"));
    assert!(resp_text.contains("response.completed"));
    assert!(resp_text.contains(ALIAS));
    assert!(!resp_text.contains("cost_details"));
    let (_, captured_resp) = capture.0.lock().unwrap().clone().unwrap();
    assert_eq!(captured_resp["input"].as_array().unwrap().len(), 3);
    assert_eq!(captured_resp["tools"][0]["name"], "read_file");
    assert_eq!(captured_resp["reasoning"]["effort"], "high");
    assert_eq!(captured_resp["max_output_tokens"], 1024);
    assert!(!state.store.codex_connections(scope).await.unwrap()[0].busy);

    // 2. Chat streaming + multi-turn tool messages + tools + response_format -> translated chat.completion.chunk SSE
    let chat_sse = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": ALIAS,
                        "stream": true,
                        "max_tokens": 512,
                        "reasoning_effort": "medium",
                        "response_format": {"type": "json_object"},
                        "tools": [{"type": "function", "function": {"name": "read_file", "parameters": {"type": "object"}}}],
                        "tool_choice": {"type": "function", "function": {"name": "read_file"}},
                        "messages": [
                            {"role": "system", "content": "Be terse"},
                            {"role": "user", "content": "check Cargo.toml"},
                            {"role": "assistant", "content": null, "tool_calls": [{"id": "c0", "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"a\"}"}}]},
                            {"role": "tool", "tool_call_id": "c0", "content": "done"}
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(chat_sse.status(), StatusCode::OK);
    let chat_text = String::from_utf8(
        chat_sse
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(chat_text.contains("chat.completion.chunk"));
    assert!(chat_text.contains("\"reasoning_content\":\"checking file\""));
    assert!(chat_text.contains("\"name\":\"read_file\""));
    assert!(chat_text.contains("\"finish_reason\":\"tool_calls\""));
    assert!(chat_text.contains("data: [DONE]"));
    assert!(!state.store.codex_connections(scope).await.unwrap()[0].busy);

    // 3. Buffered Chat tool_calls mapping
    let (status, chat_buf) = call(
        &app,
        &key.token,
        "POST",
        "/v1/chat/completions",
        json!({
            "model": ALIAS,
            "stream": false,
            "tools": [{"type": "function", "function": {"name": "read_file", "parameters": {"type": "object"}}}],
            "messages": [{"role": "user", "content": "read it"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{chat_buf}");
    assert_eq!(chat_buf["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(
        chat_buf["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
        "read_file"
    );

    server.abort();
}
