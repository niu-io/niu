use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Method,
};
use niu_storage::{
    OperatorAuditActor, OperatorRole, OperatorScope, ProviderOfferInput, TenantScope, VendorInput,
    VendorModelInput,
};
use std::io::Write;
use std::process::{Command, Stdio};

const ADMIN_TOKEN: &str = "niu-test-admin-token-that-is-long-1234";

fn gzip_bytes(input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("gzip binary must be available for decompression test");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input)
        .expect("write stdin to gzip");
    let output = child.wait_with_output().expect("wait for gzip");
    assert!(output.status.success(), "gzip failed");
    output.stdout
}

fn test_cipher() -> Arc<crate::vendors::crypto::CredentialCipher> {
    Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "parity-catalog-test-secret-at-least-32-characters",
        )
        .unwrap(),
    )
}

async fn grant_key_with_capabilities(
    store: &niu_storage::Store,
    scope: TenantScope,
    owner: Uuid,
    models: &[String],
    capabilities: &[&str],
) -> niu_storage::IssuedKey {
    let approved = capabilities
        .iter()
        .map(|c| (*c).to_owned())
        .collect::<Vec<_>>();
    let req = store
        .create_agent_authorization_with_capabilities("TestAgent", &approved)
        .await
        .unwrap();
    store
        .approve_agent_authorization_with_capabilities_and_scope(
            &req.user_code,
            scope,
            owner,
            models,
            Some(3600),
            true,
            &niu_storage::INVOCATION_PROTOCOLS.map(str::to_owned),
            Some(&approved),
        )
        .await
        .unwrap();
    store
        .exchange_agent_authorization(&req.device_secret)
        .await
        .unwrap()
        .unwrap()
}

async fn admin_json(app: &Router, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {ADMIN_TOKEN}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

/// Covers niu-e8z1.13 (customer cost injection + wholesale sanitization),
/// niu-e8z1.21 (16 MiB Chat SSE frame limit), niu-e8z1.26 (key-level scoping +
/// task_id filter + decimal charges on /v1/generations), and niu-e8z1.35
/// (completion_id persistence + GET /v1/generations/{completion_id} +
/// GET /v1/generation?id=...).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn customer_cost_injection_sse_limit_and_completion_id_lookup(pool: PgPool) {
    async fn mock_openai(Json(body): Json<Value>) -> axum::response::Response {
        use axum::response::IntoResponse;
        if body.get("stream").and_then(Value::as_bool) == Some(true) {
            let big_delta = "A".repeat(90 * 1024);
            let sse = format!(
                "data: {{\"id\":\"chatcmpl-stream-99\",\"object\":\"chat.completion.chunk\",\"model\":\"upstream-secret\",\"choices\":[{{\"index\":0,\"delta\":{{\"role\":\"assistant\",\"content\":\"{big_delta}\"}},\"finish_reason\":null}}]}}\n\n\
                 data: {{\"id\":\"chatcmpl-stream-99\",\"object\":\"chat.completion.chunk\",\"model\":\"upstream-secret\",\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":1000,\"completion_tokens\":500,\"total_tokens\":1500,\"cost\":0.888,\"cost_details\":{{\"upstream_inference_cost\":0.333}},\"is_byok\":false}}}}\n\n\
                 data: [DONE]\n\n"
            );
            (
                [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                sse,
            )
                .into_response()
        } else {
            Json(json!({
                "id": "chatcmpl-upstream-123",
                "object": "chat.completion",
                "created": 1700000000,
                "model": "upstream-secret",
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": "Hello from Niu"},
                    "finish_reason": "stop"
                }],
                "cost": 0.999,
                "cost_details": {"upstream_inference_cost": 0.42},
                "is_byok": false,
                "usage": {
                    "prompt_tokens": 1000,
                    "completion_tokens": 500,
                    "total_tokens": 1500,
                    "cost": 0.999,
                    "cost_details": {"upstream_inference_cost": 0.42},
                    "is_byok": false
                }
            }))
            .into_response()
        }
    }

    let upstream = Router::new().route("/v1/chat/completions", post(mock_openai));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    state.vendor_cipher = Some(test_cipher());
    let app = router(state.clone());

    let (status, vendor) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "Cost test fixture",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "fixture-secret-key"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor}");
    let vendor_id: Uuid = vendor["data"]["id"].as_str().unwrap().parse().unwrap();
    let (status, _) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": "priced-fast",
            "upstream_model": "openai/gpt-4.1-mini",
            "enabled": true,
            "pricing": {
                "currency": "USD",
                "api_prompt_rate": 500_000_000,
                "api_completion_rate": 1_000_000_000,
                "cash_prompt_rate": 500_000_000,
                "cash_completion_rate": 1_000_000_000,
                "max_input_tokens": 100_000,
                "max_output_tokens": 4_096
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let supplier = state
        .store
        .create_provider_business("Cost supplier")
        .await
        .unwrap();
    let vendor_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .associate_vendor_supplier(vendor_id, supplier, vendor_rev)
        .await
        .unwrap();

    let mut offer_rates = ProviderOfferInput {
        model_alias: "priced-fast".into(),
        currency: "USD".into(),
        prompt_rate: "500000000".into(),
        completion_rate: "1000000000".into(),
        expected_revision: None,
    };
    let offer_rev = state
        .store
        .publish_provider_offer(supplier, &offer_rates)
        .await
        .unwrap();
    let offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='priced-fast'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, auth_resp) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
        json!({"rate_revision": offer_rev}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth_resp}");

    let org = state.store.create_organization("cost-org").await.unwrap();
    let scope = state.store.create_project(org, "cost-ws").await.unwrap();
    let owner = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: org,
                project_id: None,
            },
            "owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Fund customer budget & publish customer retail tariff: $1/M prompt, $2/M completion.
    // For 1000 prompt + 500 completion tokens => 1_000_000 + 1_000_000 = 2_000_000 nanos = $0.002.
    state
        .store
        .create_budget(scope, "USD", 50_000_000_000)
        .await
        .unwrap();
    offer_rates.prompt_rate = "1000000000".into();
    offer_rates.completion_rate = "2000000000".into();
    state
        .store
        .publish_customer_tariff(scope, &offer_rates)
        .await
        .unwrap();

    let key_a = state
        .store
        .issue_key(scope, "key-a", &["priced-fast".into()], 3600)
        .await
        .unwrap();
    let key_b = state
        .store
        .issue_key(scope, "key-b", &["priced-fast".into()], 3600)
        .await
        .unwrap();
    let key_reader = grant_key_with_capabilities(
        &state.store,
        scope,
        owner.operator_id,
        &["priced-fast".into()],
        &["activity:read"],
    )
    .await;

    // 1. Non-streaming chat completion with x-niu-task-id
    let resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key_a.token))
                .header("content-type", "application/json")
                .header("x-niu-task-id", "task-alpha-1")
                .body(Body::from(
                    json!({
                        "model": "priced-fast",
                        "messages": [{"role": "user", "content": "hi"}],
                        "max_tokens": 64
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let attempt_id = resp.headers()["x-niu-attempt-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        resp.headers()["x-niu-generation-id"].to_str().unwrap(),
        attempt_id
    );
    assert_eq!(
        resp.headers()["x-niu-billing-currency"].to_str().unwrap(),
        "USD"
    );
    let body_bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
    let body_str = String::from_utf8(body_bytes.to_vec()).unwrap();
    assert!(!body_str.contains("upstream_inference_cost"));
    assert!(!body_str.contains("cost_details"));
    assert!(!body_str.contains("is_byok"));
    assert!(!body_str.contains("0.999"));
    let body: Value = serde_json::from_str(&body_str).unwrap();
    assert!(body.get("cost").is_none());
    assert_eq!(body["usage"]["cost"].to_string(), "0.002");
    let completion_id = body["id"].as_str().unwrap().to_owned();
    assert!(!completion_id.is_empty());

    wait_for_settled_attempt(&state, scope, Uuid::parse_str(&attempt_id).unwrap()).await;

    // 2. Lookup by UUID, by completion_id, and by OpenRouter GET /v1/generation?id=...
    for uri in [
        format!("/v1/generations/{attempt_id}"),
        format!("/v1/generations/{completion_id}"),
        format!("/v1/generation?id={completion_id}"),
        format!("/v1/generation?id={attempt_id}"),
    ] {
        let gen_resp = app
            .clone()
            .oneshot(
                Request::get(&uri)
                    .header("authorization", format!("Bearer {}", key_a.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gen_resp.status(), StatusCode::OK, "failed URI {uri}");
        let gen_json: Value =
            serde_json::from_slice(&to_bytes(gen_resp.into_body(), 65536).await.unwrap()).unwrap();
        assert_eq!(gen_json["data"]["id"], attempt_id);
        assert_eq!(gen_json["data"]["completion_id"], completion_id);
        assert_eq!(gen_json["data"]["task_id"], "task-alpha-1");
        assert_eq!(gen_json["data"]["total_cost"].to_string(), "0.002");
        assert_eq!(
            gen_json["data"]["customer_charge"]["amount_decimal"],
            "0.002"
        );
        assert_eq!(
            gen_json["data"]["customer_charge"]["cost"].to_string(),
            "0.002"
        );
        assert_eq!(
            gen_json["data"]["customer_charge"]["status_label"],
            "Charged"
        );
    }

    // 3. Key-level isolation: sibling key_b without activity:read cannot read key_a's generation
    let sibling_list = app
        .clone()
        .oneshot(
            Request::get("/v1/generations")
                .header("authorization", format!("Bearer {}", key_b.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sibling_list.status(), StatusCode::OK);
    let sibling_json: Value =
        serde_json::from_slice(&to_bytes(sibling_list.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(sibling_json["data"].as_array().unwrap().len(), 0);

    let sibling_get = app
        .clone()
        .oneshot(
            Request::get(format!("/v1/generations/{attempt_id}"))
                .header("authorization", format!("Bearer {}", key_b.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sibling_get.status(), StatusCode::NOT_FOUND);

    // 4. Key with activity:read can read workspace-wide and filter by task_id
    let reader_list = app
        .clone()
        .oneshot(
            Request::get("/v1/generations?task_id=task-alpha-1")
                .header("authorization", format!("Bearer {}", key_reader.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reader_list.status(), StatusCode::OK);
    let reader_json: Value =
        serde_json::from_slice(&to_bytes(reader_list.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(reader_json["data"].as_array().unwrap().len(), 1);
    assert_eq!(reader_json["data"][0]["id"], attempt_id);

    let reader_miss = app
        .clone()
        .oneshot(
            Request::get("/v1/generations?task_id=other-task")
                .header("authorization", format!("Bearer {}", key_reader.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reader_miss.status(), StatusCode::OK);
    let miss_json: Value =
        serde_json::from_slice(&to_bytes(reader_miss.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(miss_json["data"].as_array().unwrap().len(), 0);

    // 5. Streaming Chat SSE with 90 KiB single delta frame (> 64 KiB old limit) + usage.cost injection
    let sse_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key_a.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "priced-fast",
                        "messages": [{"role": "user", "content": "stream big"}],
                        "max_tokens": 64,
                        "stream": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    assert!(sse_resp.headers().get("x-niu-generation-id").is_some());
    assert_eq!(
        sse_resp.headers()["x-niu-billing-currency"]
            .to_str()
            .unwrap(),
        "USD"
    );
    let sse_bytes = to_bytes(sse_resp.into_body(), 512 * 1024).await.unwrap();
    let sse_text = String::from_utf8(sse_bytes.to_vec()).unwrap();
    assert!(sse_text.contains(&"A".repeat(90 * 1024)));
    assert!(!sse_text.contains("upstream_inference_cost"));
    assert!(!sse_text.contains("cost_details"));
    assert!(!sse_text.contains("is_byok"));
    assert!(!sse_text.contains("0.888"));
    assert!(
        sse_text.contains("\"cost\":0.002"),
        "missing customer cost in SSE: {sse_text}"
    );
    assert!(sse_text.contains("data: [DONE]"));

    upstream_task.abort();
}

/// Covers niu-e8z1.24 (customer 403 error message), niu-e8z1.25 (CORS preflight
/// on /v1/*, /v1beta/*, /catalog/v1/* + same-origin /api/v1/* + Retry-After &
/// x-ratelimit-* headers), and niu-e8z1.35 (/v1/auth/key alias + bounded gzip
/// decompression).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn cors_preflight_rate_limit_headers_auth_key_and_decompression_parity(pool: PgPool) {
    let captured = Captured::default();
    let upstream = Router::new()
        .route("/v1/chat/completions", post(provider))
        .with_state(captured.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    state.operating_mode = crate::state::OperatingMode::Internal;
    let cipher = test_cipher();
    state.vendor_cipher = Some(cipher.clone());

    let org = state.store.create_organization("cors-org").await.unwrap();
    let scope = state.store.create_project(org, "cors-ws").await.unwrap();
    let vid = Uuid::new_v4();
    let vendor = state
        .store
        .create_vendor(VendorInput {
            id: vid,
            name: "cors-conn".into(),
            adapter: "openrouter".into(),
            api_base: format!("http://{address}/v1"),
            enabled: true,
            credential_ciphertext: cipher.seal(vid, "sk-cors-test").unwrap(),
        })
        .await
        .unwrap();
    state
        .store
        .assign_personal_vendor_owner(vid, org, vendor.revision)
        .await
        .unwrap();
    state
        .store
        .upsert_vendor_model(
            vid,
            VendorModelInput {
                alias: "fast".into(),
                upstream_model: "provider-secret-model".into(),
                public_catalog: false,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(scope, "client", &["fast".into()], 3600)
        .await
        .unwrap();

    let app = router(state.clone());

    // 1. CORS preflight on /v1/*, /v1beta/*, /catalog/v1/models without auth
    for (uri, method) in [
        ("/v1/chat/completions", "POST"),
        ("/v1beta/models/gemini-2.5-flash:generateContent", "POST"),
        ("/catalog/v1/models", "GET"),
    ] {
        let preflight = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri(uri)
                    .header("origin", "https://agent.example.com")
                    .header("access-control-request-method", method)
                    .header(
                        "access-control-request-headers",
                        "authorization, content-type, x-niu-api-key, x-niu-task-id, anthropic-version",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            matches!(preflight.status(), StatusCode::OK | StatusCode::NO_CONTENT),
            "OPTIONS {uri} returned {}",
            preflight.status()
        );
        assert_eq!(
            preflight.headers()["access-control-allow-origin"],
            "*",
            "OPTIONS {uri} missing ACAO"
        );
    }

    // 2. /api/v1/* stays strictly same-origin (no CORS headers)
    let admin_preflight = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::OPTIONS)
                .uri("/api/v1/workspaces")
                .header("origin", "https://evil.example.com")
                .header("access-control-request-method", "GET")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        admin_preflight
            .headers()
            .get("access-control-allow-origin")
            .is_none()
    );

    // 3. GET /v1/auth/key alias matches GET /v1/key
    let key_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/key")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let auth_key_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/auth/key")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_resp.status(), StatusCode::OK);
    assert_eq!(auth_key_resp.status(), StatusCode::OK);
    let mut key_json: Value =
        serde_json::from_slice(&to_bytes(key_resp.into_body(), 65536).await.unwrap()).unwrap();
    let mut auth_key_json: Value =
        serde_json::from_slice(&to_bytes(auth_key_resp.into_body(), 65536).await.unwrap()).unwrap();
    key_json["data"]["usage_window"]["window_end"] = Value::Null;
    auth_key_json["data"]["usage_window"]["window_end"] = Value::Null;
    assert_eq!(key_json, auth_key_json);

    // 4. Customer API-key 403 names missing capability, never says "This administrator role"
    let denied = app
        .clone()
        .oneshot(
            Request::get("/v1/events")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let denied_body: Value =
        serde_json::from_slice(&to_bytes(denied.into_body(), 65536).await.unwrap()).unwrap();
    let msg = denied_body["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("events:read"),
        "expected capability name: {msg}"
    );
    assert!(
        !msg.contains("administrator role"),
        "customer 403 must never blame administrator role: {msg}"
    );

    // 5. Gzip-compressed valid request succeeds, gzip bomb exceeding body limit returns 413
    let valid_payload = json!({
        "model": "fast",
        "messages": [{"role": "user", "content": "compressed hello"}]
    })
    .to_string();
    let compressed_valid = gzip_bytes(valid_payload.as_bytes());
    let gzip_ok = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .header("content-encoding", "gzip")
                .body(Body::from(compressed_valid))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gzip_ok.status(), StatusCode::OK);

    // 34 MiB of repeating 'x' compresses to <64 KiB but exceeds 32 MiB DefaultBodyLimit
    let bomb_plain = format!(
        "{{\"model\":\"fast\",\"messages\":[{{\"role\":\"user\",\"content\":\"{}\"}}]}}",
        "x".repeat(34_000_000)
    );
    let compressed_bomb = gzip_bytes(bomb_plain.as_bytes());
    assert!(compressed_bomb.len() < 64 * 1024);
    let gzip_bomb = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .header("content-encoding", "gzip")
                .body(Body::from(compressed_bomb))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gzip_bomb.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 6. Rate-limit headers (x-ratelimit-*) and Retry-After on 429
    let rl_key = state
        .store
        .issue_key(scope, "rl-client", &["fast".into()], 3600)
        .await
        .unwrap();
    state
        .store
        .set_key_request_rate_policy(
            scope,
            rl_key.id,
            Some(1),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let first = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", rl_key.token))
                .header("content-type", "application/json")
                .body(Body::from(valid_payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()["x-ratelimit-limit-requests"], "1");
    assert!(
        first
            .headers()
            .get("x-ratelimit-remaining-requests")
            .is_some()
    );

    let second = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", rl_key.token))
                .header("content-type", "application/json")
                .body(Body::from(valid_payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        second.headers().get("retry-after").is_some(),
        "429 must include Retry-After"
    );
    assert_eq!(second.headers()["x-ratelimit-limit-requests"], "1");

    upstream_task.abort();
}

/// Covers niu-e8z1.23 (commercial public_catalog default + GET /v1/models/{*id}),
/// niu-e8z1.10 (human-readable decimal pricing on /v1/models & /catalog/v1/models),
/// and niu-e8z1.35 (integer Unix `created` timestamp on /v1/models).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn public_commercial_catalog_model_by_id_and_pricing_decimals(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Resale;
    state.vendor_cipher = Some(test_cipher());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();

    let app = router(state.clone());

    let supplier = state
        .store
        .create_provider_business("OpenAI Commercial")
        .await
        .unwrap();
    let vendor_id = Uuid::new_v4();
    let ciphertext = state
        .vendor_cipher
        .as_ref()
        .unwrap()
        .seal(vendor_id, "sk-upstream-secret")
        .unwrap();
    let vendor = state
        .store
        .create_vendor_for_supplier(
            VendorInput {
                id: vendor_id,
                name: "openai-conn".into(),
                adapter: "openai".into(),
                api_base: "https://api.openai.com/v1".into(),
                enabled: true,
                credential_ciphertext: ciphertext,
            },
            false,
            Some(supplier),
        )
        .await
        .unwrap();

    // Commercial discovered import MUST default public_catalog = true!
    let imported = state
        .store
        .import_discovered_vendor_models(
            vendor.id,
            vendor.revision,
            vec![VendorModelInput {
                alias: "openai/gpt-6-luna".into(),
                upstream_model: "gpt-6-luna".into(),
                public_catalog: false,
                enabled: false,
                capabilities: json!({
                    "supports_tool_calls": true,
                    "supports_streaming_tool_calls": true,
                    "supports_structured_output": true,
                    "catalog": {
                        "name": "GPT-6 Luna",
                        "created": 1735689600,
                        "input_modalities": ["text"],
                        "output_modalities": ["text"]
                    }
                }),
                pricing: None,
                expected_revision: None,
            }],
        )
        .await
        .unwrap();
    assert_eq!(imported, 1);

    // Verify commercial import persisted public_catalog = true, then enable with procurement pricing
    let is_public: bool = sqlx::query_scalar(
        "SELECT public_catalog FROM vendor_models WHERE vendor_id=$1 AND alias='openai/gpt-6-luna'",
    )
    .bind(vendor_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        is_public,
        "commercial discovered models must default public_catalog = true"
    );

    let model_rev: i64 = sqlx::query_scalar(
        "SELECT revision FROM vendor_models WHERE vendor_id=$1 AND alias='openai/gpt-6-luna'",
    )
    .bind(vendor_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    state
        .store
        .upsert_vendor_model(
            vendor_id,
            VendorModelInput {
                alias: "openai/gpt-6-luna".into(),
                upstream_model: "gpt-6-luna".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({
                    "supports_tool_calls": true,
                    "supports_streaming_tool_calls": true,
                    "supports_structured_output": true,
                    "catalog": {
                        "name": "GPT-6 Luna",
                        "created": 1735689600,
                        "input_modalities": ["text"],
                        "output_modalities": ["text"]
                    }
                }),
                pricing: Some(json!({
                    "currency": "USD",
                    "api_prompt_rate": 1_000_000_000,
                    "api_completion_rate": 2_000_000_000,
                    "cash_prompt_rate": 1_000_000_000,
                    "cash_completion_rate": 2_000_000_000,
                    "max_input_tokens": 128_000,
                    "max_output_tokens": 16_384
                })),
                expected_revision: Some(model_rev),
            },
        )
        .await
        .unwrap();

    // Publish provider offer + standard retail price via admin endpoint
    let offer_rev = state
        .store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "openai/gpt-6-luna".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='openai/gpt-6-luna'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, auth_resp) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
        json!({"rate_revision": offer_rev}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth_resp}");

    let (status, pub_resp) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/pricing/standard-prices",
        json!({
            "model_alias": "openai/gpt-6-luna",
            "currency": "USD",
            "expected_version": "0",
            "idempotency_key": Uuid::new_v4(),
            "reason": "Initial retail price",
            "schedule": {
                "kind": "text",
                "prompt_rate": "2500000000",
                "completion_rate": "10000000000",
                "cached_prompt_rate": "500000000",
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "context_tiers": [],
                "minimum_charge_nanos": "0",
                "request_fee_nanos": "0"
            }
        }),
    )
    .await;
    assert!(
        matches!(status, StatusCode::OK | StatusCode::CREATED),
        "publish standard failed: {status} {pub_resp}"
    );

    let org = state.store.create_organization("cat-org").await.unwrap();
    let scope = state.store.create_project(org, "cat-ws").await.unwrap();
    let key_all = state
        .store
        .issue_key(scope, "all", &["*".into()], 3600)
        .await
        .unwrap();
    let key_none = state
        .store
        .issue_key(scope, "restricted", &["fast".into()], 3600)
        .await
        .unwrap();

    // 1. /catalog/v1/models returns commercial model with created + decimal pricing
    let cat_resp = app
        .clone()
        .oneshot(
            Request::get("/catalog/v1/models")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cat_resp.status(), StatusCode::OK);
    let cat_json: Value =
        serde_json::from_slice(&to_bytes(cat_resp.into_body(), 256 * 1024).await.unwrap()).unwrap();
    let entry = cat_json["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "openai/gpt-6-luna")
        .expect("commercial model must appear in /catalog/v1/models");
    assert_eq!(entry["created"], 1735689600);
    assert_eq!(entry["customer_pricing"]["prompt_per_million"], "2.5");
    assert_eq!(entry["customer_pricing"]["completion_per_million"], "10");
    assert_eq!(
        entry["customer_pricing"]["cached_prompt_per_million"],
        "0.5"
    );

    // 2. GET /v1/models/{*id} works with BOTH raw slash and percent-encoded %2F
    for uri in [
        "/v1/models/openai/gpt-6-luna",
        "/v1/models/openai%2Fgpt-6-luna",
    ] {
        let model_resp = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header("authorization", format!("Bearer {}", key_all.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(model_resp.status(), StatusCode::OK, "URI {uri} failed");
        let model_json: Value =
            serde_json::from_slice(&to_bytes(model_resp.into_body(), 65536).await.unwrap())
                .unwrap();
        assert_eq!(model_json["id"], "openai/gpt-6-luna");
        assert_eq!(model_json["object"], "model");
        assert_eq!(model_json["created"], 1735689600);
        assert_eq!(model_json["customer_pricing"]["prompt_per_million"], "2.5");
        assert_eq!(
            model_json["customer_pricing"]["completion_per_million"],
            "10"
        );
    }

    // 3. Ungranted key receives 404 on GET /v1/models/{*id}
    let denied_model = app
        .clone()
        .oneshot(
            Request::get("/v1/models/openai/gpt-6-luna")
                .header("authorization", format!("Bearer {}", key_none.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied_model.status(), StatusCode::NOT_FOUND);
}

/// Covers niu-e8z1.10 native Anthropic & Bedrock /v1/chat/completions param
/// mapping and execution without HTTP 501.
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn native_anthropic_and_bedrock_extended_chat_completions(pool: PgPool) {
    let anthropic_seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let bedrock_seen = Arc::new(Mutex::new(Vec::<Value>::new()));

    let a_seen = anthropic_seen.clone();
    let b_seen = bedrock_seen.clone();
    let upstream = Router::new()
        .route(
            "/v1/messages",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let seen = a_seen.clone();
                async move {
                    assert_eq!(headers["x-api-key"], "anthropic-secret-key");
                    seen.lock().unwrap().push(body);
                    Json(json!({
                        "id": "msg_native_1",
                        "type": "message",
                        "role": "assistant",
                        "model": "claude-sonnet-4-5",
                        "content": [
                            {"type": "thinking", "thinking": "Let me look up Paris."},
                            {"type": "tool_use", "id": "toolu_1", "name": "lookup_weather", "input": {"city": "Paris"}}
                        ],
                        "stop_reason": "tool_use",
                        "usage": {
                            "input_tokens": 120,
                            "output_tokens": 45,
                            "cache_read_input_tokens": 30,
                            "cache_creation_input_tokens": 10
                        }
                    }))
                }
            }),
        )
        .route(
            "/model/{model_id}/converse",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let seen = b_seen.clone();
                async move {
                    assert_eq!(headers["authorization"], "Bearer provider-secret-token");
                    seen.lock().unwrap().push(body);
                    Json(json!({
                        "output": {
                            "message": {
                                "role": "assistant",
                                "content": [
                                    {"reasoningContent": {"reasoningText": {"text": "Reasoning on Bedrock."}}},
                                    {"toolUse": {"toolUseId": "toolb_1", "name": "lookup_weather", "input": {"city": "Tokyo"}}}
                                ]
                            }
                        },
                        "stopReason": "tool_use",
                        "usage": {
                            "inputTokens": 90,
                            "outputTokens": 35,
                            "totalTokens": 125
                        }
                    }))
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let cipher = test_cipher();
    state.vendor_cipher = Some(cipher.clone());
    {
        let cfg = Arc::make_mut(&mut state.config);
        cfg.models.insert(
            "bedrock-native".into(),
            crate::config::ModelConfig {
                catalog: Default::default(),
                provider: "bedrock".into(),
                upstream_model: "anthropic.claude-3-5".into(),
                api_key_env: "PROVIDER_KEY".into(),
                public_catalog: false,
                supports_embeddings: false,
                supports_embedding_dimensions: false,
                supports_embedding_base64: false,
                supports_tool_calls: true,
                supports_streaming_tool_calls: false,
                supports_structured_output: true,
                supports_responses: false,
                supports_messages: false,
                supports_messages_streaming: false,
                supports_messages_tools: false,
                supports_messages_streaming_tools: false,
                supports_generate_content: false,
                supports_generate_content_streaming: false,
                supports_decisions: false,
                api_base: Some(format!("http://{address}")),
                pricing: Some(crate::config::RoutePricing {
                    currency: "USD".into(),
                    api_prompt_rate: 1_000_000_000,
                    api_completion_rate: 2_000_000_000,
                    cash_prompt_rate: 1_000_000_000,
                    cash_completion_rate: 2_000_000_000,
                    max_input_tokens: 100_000,
                    max_output_tokens: Some(4_096),
                }),
            },
        );
    }

    let org = state.store.create_organization("native-org").await.unwrap();
    let scope = state.store.create_project(org, "native-ws").await.unwrap();
    state
        .store
        .create_budget(scope, "USD", 50_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff(
            scope,
            &ProviderOfferInput {
                model_alias: "bedrock-native".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    let vid = Uuid::new_v4();
    let vendor = state
        .store
        .create_vendor(VendorInput {
            id: vid,
            name: "anthropic-conn".into(),
            adapter: "anthropic".into(),
            api_base: format!("http://{address}"),
            enabled: true,
            credential_ciphertext: cipher.seal(vid, "anthropic-secret-key").unwrap(),
        })
        .await
        .unwrap();
    state
        .store
        .assign_personal_vendor_owner(vid, org, vendor.revision)
        .await
        .unwrap();
    state
        .store
        .upsert_vendor_model(
            vid,
            VendorModelInput {
                alias: "claude-native".into(),
                upstream_model: "claude-sonnet-4-5".into(),
                public_catalog: false,
                enabled: true,
                capabilities: json!({
                    "supports_tool_calls": true,
                    "supports_structured_output": true
                }),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    let key = state
        .store
        .issue_key(
            scope,
            "native-client",
            &["claude-native".into(), "bedrock-native".into()],
            3600,
        )
        .await
        .unwrap();

    let app = router(state.clone());

    for (model_alias, expected_city) in [("claude-native", "Paris"), ("bedrock-native", "Tokyo")] {
        let req_body = json!({
            "model": model_alias,
            "messages": [{"role": "user", "content": "Check the weather"}],
            "max_completion_tokens": 512,
            "reasoning": {"effort": "low"},
            "seed": 7,
            "user": "agent-42",
            "tools": [{
                "type": "function",
                "function": {
                    "name": "lookup_weather",
                    "description": "Lookup city weather",
                    "parameters": {"type": "object", "properties": {"city": {"type": "string"}}}
                }
            }],
            "tool_choice": {"type": "function", "function": {"name": "lookup_weather"}},
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": "weather",
                    "schema": {"type": "object", "properties": {"city": {"type": "string"}}}
                }
            }
        });
        let resp = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(req_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "model {model_alias} failed");
        let parsed: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 65536).await.unwrap()).unwrap();
        assert_eq!(parsed["model"], model_alias);
        assert_eq!(parsed["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            parsed["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
            "lookup_weather"
        );
        assert!(
            parsed["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"]
                .as_str()
                .unwrap()
                .contains(expected_city)
        );
        assert!(
            parsed["choices"][0]["message"]["reasoning_content"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
    }

    let a_req = &anthropic_seen.lock().unwrap()[0];
    assert_eq!(a_req["max_tokens"], 512);
    assert_eq!(
        a_req["thinking"],
        json!({"type": "enabled", "budget_tokens": 2048})
    );
    assert_eq!(a_req["metadata"]["user_id"], "agent-42");
    assert_eq!(a_req["tools"][0]["name"], "lookup_weather");
    assert_eq!(
        a_req["tool_choice"],
        json!({"type": "tool", "name": "lookup_weather"})
    );
    assert_eq!(a_req["output_config"]["format"]["type"], "json_schema");
    assert!(a_req.get("seed").is_none());

    let b_req = &bedrock_seen.lock().unwrap()[0];
    assert_eq!(b_req["inferenceConfig"]["maxTokens"], 512);
    assert_eq!(
        b_req["additionalModelRequestFields"]["thinking"],
        json!({"type": "enabled", "budget_tokens": 2048})
    );
    assert_eq!(
        b_req["toolConfig"]["tools"][0]["toolSpec"]["name"],
        "lookup_weather"
    );
    assert_eq!(
        b_req["toolConfig"]["toolChoice"],
        json!({"tool": {"name": "lookup_weather"}})
    );
    assert_eq!(b_req["outputConfig"]["textFormat"]["type"], "json_schema");
    assert!(b_req.get("seed").is_none());

    upstream_task.abort();
}

/// Covers niu-e8z1.30 (DELETE /v1/events/{slug} frees 32-subscription quota &
/// cancels pending deliveries, DELETE /v1/evaluations/{slug}, and both
/// /api/v1/workspaces/{workspace}/... DELETE routes).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn delete_event_subscriptions_frees_quota_and_delete_evaluations(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(test_cipher());
    let org = state.store.create_organization("del-org").await.unwrap();
    let scope = state.store.create_project(org, "del-ws").await.unwrap();
    let owner = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: org,
                project_id: None,
            },
            "owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let events_key = grant_key_with_capabilities(
        &state.store,
        scope,
        owner.operator_id,
        &["fast".into()],
        &[
            "events:read",
            "events:write",
            "evaluations:read",
            "evaluations:write",
        ],
    )
    .await;
    let readonly_key = grant_key_with_capabilities(
        &state.store,
        scope,
        owner.operator_id,
        &["fast".into()],
        &["evaluations:read"],
    )
    .await;
    let app = router(state.clone());

    let sub_body = |i: usize| {
        json!({
            "configuration": {
                "slug": format!("sub-{i:02}"),
                "name": format!("Sub {i}"),
                "enabled": true,
                "endpoint": format!("https://hooks.example.com/sub-{i}"),
                "event_types": ["pool.changed"],
                "revision": 0
            }
        })
    };

    // Fill all 32 active subscription slots
    for i in 1..=32 {
        let resp = app
            .clone()
            .oneshot(
                Request::put(format!("/v1/events/sub-{i:02}"))
                    .header("authorization", format!("Bearer {}", events_key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(sub_body(i).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "sub-{i:02} failed");
    }

    // 33rd subscription fails quota
    let over_quota = app
        .clone()
        .oneshot(
            Request::put("/v1/events/sub-33")
                .header("authorization", format!("Bearer {}", events_key.token))
                .header("content-type", "application/json")
                .body(Body::from(sub_body(33).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(over_quota.status(), StatusCode::CONFLICT);

    // Queue a test delivery on sub-01 before deleting it
    let test_deliv = app
        .clone()
        .oneshot(
            Request::post("/v1/events/sub-01/test")
                .header("authorization", format!("Bearer {}", events_key.token))
                .header("content-type", "application/json")
                .body(Body::from(json!({"revision": 1}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(test_deliv.status(), StatusCode::OK);

    // Delete sub-01 via /v1/events/sub-01 -> 204
    let del_sub = app
        .clone()
        .oneshot(
            Request::delete("/v1/events/sub-01")
                .header("authorization", format!("Bearer {}", events_key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_sub.status(), StatusCode::NO_CONTENT);

    // Deleted subscription returns 404 on GET and pending deliveries were cancelled
    let get_deleted = app
        .clone()
        .oneshot(
            Request::get("/v1/events/sub-01")
                .header("authorization", format!("Bearer {}", events_key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_deleted.status(), StatusCode::NOT_FOUND);

    let pending_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workspace_event_deliveries d \
         JOIN workspace_event_subscriptions s ON s.id = d.subscription_id \
         WHERE s.organization_id = $1 AND s.project_id = $2 AND s.slug = 'sub-01' \
           AND d.state IN ('pending', 'sending')",
    )
    .bind(scope.organization_id)
    .bind(scope.project_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        pending_count, 0,
        "pending deliveries must be cancelled on delete"
    );

    // 33rd subscription now succeeds because slot was freed!
    let slot_freed = app
        .clone()
        .oneshot(
            Request::put("/v1/events/sub-33")
                .header("authorization", format!("Bearer {}", events_key.token))
                .header("content-type", "application/json")
                .body(Body::from(sub_body(33).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(slot_freed.status(), StatusCode::OK);

    // Also test admin/workspace review DELETE /api/v1/workspaces/{workspace}/events/{slug}
    let del_admin_sub = app
        .clone()
        .oneshot(
            Request::delete(format!(
                "/api/v1/workspaces/{}/events/sub-02",
                scope.project_id
            ))
            .header("authorization", format!("Bearer {}", owner.token))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_admin_sub.status(), StatusCode::NO_CONTENT);

    // Create two evaluations and verify DELETE on both /v1/evaluations/{slug} and /api/v1/workspaces/{workspace}/evaluations/{slug}
    let eval_body = |slug_name: &str| {
        json!({
            "slug": slug_name,
            "name": slug_name,
            "task": "Check accuracy",
            "rubric": "Exact match",
            "protocol": "chat",
            "revision": 0,
            "samples": [{
                "reference": "s1",
                "request_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            }]
        })
    };
    for slug_name in ["eval-a", "eval-b"] {
        let put_eval = app
            .clone()
            .oneshot(
                Request::put(format!("/v1/evaluations/{slug_name}"))
                    .header("authorization", format!("Bearer {}", events_key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(eval_body(slug_name).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_eval.status(), StatusCode::OK);
    }

    // Readonly key without evaluations:write receives 403 naming 'evaluations:write'
    let eval_denied = app
        .clone()
        .oneshot(
            Request::delete("/v1/evaluations/eval-a")
                .header("authorization", format!("Bearer {}", readonly_key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(eval_denied.status(), StatusCode::FORBIDDEN);
    let eval_denied_body: Value =
        serde_json::from_slice(&to_bytes(eval_denied.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        eval_denied_body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("evaluations:write")
    );

    // Authorized DELETE /v1/evaluations/eval-a -> 204 and GET -> 404
    let del_eval_a = app
        .clone()
        .oneshot(
            Request::delete("/v1/evaluations/eval-a")
                .header("authorization", format!("Bearer {}", events_key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_eval_a.status(), StatusCode::NO_CONTENT);
    let get_eval_a = app
        .clone()
        .oneshot(
            Request::get("/v1/evaluations/eval-a")
                .header("authorization", format!("Bearer {}", events_key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_eval_a.status(), StatusCode::NOT_FOUND);

    // Owner DELETE /api/v1/workspaces/{workspace}/evaluations/eval-b -> 204
    let del_eval_b = app
        .clone()
        .oneshot(
            Request::delete(format!(
                "/api/v1/workspaces/{}/evaluations/eval-b",
                scope.project_id
            ))
            .header("authorization", format!("Bearer {}", owner.token))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_eval_b.status(), StatusCode::NO_CONTENT);
}

/// Covers niu-e8z1.28 (Auto decider markdown code-fence parsing, reasoning-disable
/// flag, owner-funded decider without SpendUnknown, and timed-out POST /v1/decisions
/// releasing concurrency slots cleanly without leaking).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn auto_decider_fences_reasoning_disable_and_decision_timeout_cleanup(pool: PgPool) {
    let seen_bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let delay_ms = Arc::new(Mutex::new(0u64));
    let seen_clone = seen_bodies.clone();
    let delay_clone = delay_ms.clone();

    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let seen = seen_clone.clone();
            let delay = delay_clone.clone();
            async move {
                seen.lock().unwrap().push(body.clone());
                let wait = *delay.lock().unwrap();
                if wait > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                }
                let content = if body["model"] == "decider-upstream" {
                    "```json\n{\"path\":\"deep\",\"confidence\":0.92}\n```"
                } else {
                    "{\"label\":\"billing\"}"
                };
                Json(json!({
                    "id": "chatcmpl-dec-1",
                    "object": "chat.completion",
                    "created": 1700000000,
                    "model": body["model"],
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": content},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 20, "completion_tokens": 12, "total_tokens": 32}
                }))
            }
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    state.operating_mode = crate::state::OperatingMode::Internal;
    let cipher = test_cipher();
    state.operating_mode = crate::state::OperatingMode::Internal;
    state.vendor_cipher = Some(cipher.clone());
    {
        let cfg = Arc::make_mut(&mut state.config);
        let fast = cfg.models.get_mut("fast").unwrap();
        fast.provider = "openrouter".into();
        fast.api_base = Some(format!("http://{address}/v1"));
        fast.supports_structured_output = true;
        fast.catalog.supported_parameters = vec!["reasoning".into()];
    }

    let org = state.store.create_organization("dec-org").await.unwrap();
    let scope = state.store.create_project(org, "dec-ws").await.unwrap();
    let owner = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: org,
                project_id: None,
            },
            "owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Register owner-funded personal connection for decider + deep-model (NO USD customer tariff!)
    let vendor_id = Uuid::new_v4();
    let vendor = state
        .store
        .create_vendor(VendorInput {
            id: vendor_id,
            name: "byok-conn".into(),
            adapter: "openrouter".into(),
            api_base: format!("http://{address}/v1"),
            enabled: true,
            credential_ciphertext: cipher.seal(vendor_id, "sk-byok").unwrap(),
        })
        .await
        .unwrap();
    state
        .store
        .assign_personal_vendor_owner(vendor_id, org, vendor.revision)
        .await
        .unwrap();
    for (alias, upstream_model) in [
        ("decider", "decider-upstream"),
        ("deep-model", "deep-upstream"),
        ("fast", "fast-upstream"),
    ] {
        state
            .store
            .upsert_vendor_model(
                vendor_id,
                VendorModelInput {
                    alias: alias.into(),
                    upstream_model: upstream_model.into(),
                    public_catalog: false,
                    enabled: true,
                    capabilities: json!({
                        "supports_structured_output": true,
                        "catalog": {"supported_parameters": ["reasoning"]}
                    }),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
    }

    let routing_key = grant_key_with_capabilities(
        &state.store,
        scope,
        owner.operator_id,
        &["*".into()],
        &["pools:read", "pools:write"],
    )
    .await;
    let caller_key = state
        .store
        .issue_key(scope, "caller", &["*".into()], 3600)
        .await
        .unwrap();
    // Enforce max_concurrent_requests = 1 on caller_key to prove timeouts release slots!
    state
        .store
        .set_key_concurrency_policy(
            scope,
            caller_key.id,
            Some(1),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let app = router(state.clone());

    // 1. Configure Auto routing policy using owner-funded decider (no USD tariff!)
    let put_pool = app
        .clone()
        .oneshot(
            Request::put("/v1/routing/smart")
                .header("authorization", format!("Bearer {}", routing_key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "slug": "smart",
                        "name": "Smart",
                        "description": "",
                        "enabled": true,
                        "revision": 0,
                        "candidates": [
                            {"alias": "deep-model", "priority": 100, "weight": 1, "enabled": true},
                            {"alias": "fast", "priority": 50, "weight": 1, "enabled": true}
                        ],
                        "rules": [],
                        "default_action": "candidates",
                        "strategy": {
                            "version": 2,
                            "mode": "auto",
                            "auto": {
                                "paths": [
                                    {"id": "deep", "response_type": "text", "candidates": ["deep-model"], "task": ["arch"]},
                                    {"id": "quick", "response_type": "text", "candidates": ["fast"], "task": ["chat"]}
                                ],
                                "decider": {
                                    "model": "decider",
                                    "currency": "USD",
                                    "timeout_ms": 2000,
                                    "max_calls": 1,
                                    "max_input_tokens": 1024,
                                    "max_output_tokens": 256,
                                    "max_spend_nanos": 5000000,
                                    "min_confidence": 0.6,
                                    "on_abstain": "fallback",
                                    "on_failure": "fallback"
                                }
                            }
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_pool.status(), StatusCode::OK);

    // 2. Call routed chat with unmatched context -> owner-funded decider runs, parses ```json``` fence,
    //    receives reasoning: {enabled: false}, and selects `deep-model`!
    let routed = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", caller_key.token))
                .header("content-type", "application/json")
                .header("x-niu-routing-context", r#"{"task":"unmatched"}"#)
                .body(Body::from(
                    json!({
                        "model": "pool/smart",
                        "messages": [{"role": "user", "content": "design a system"}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(routed.status(), StatusCode::OK);
    assert_eq!(
        routed.headers()["x-niu-routing-decision"].to_str().unwrap(),
        "decider_selected"
    );
    let routed_json: Value =
        serde_json::from_slice(&to_bytes(routed.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(routed_json["model"], "deep-model");

    {
        let requests = seen_bodies.lock().unwrap();
        let decider_req = requests
            .iter()
            .find(|r| r["model"] == "decider-upstream")
            .expect("decider upstream must have been called");
        assert_eq!(decider_req["reasoning"], json!({"enabled": false}));
    }

    // 3. Timed-out POST /v1/decisions must NOT leak concurrency slot on caller_key (limit = 1)
    let decision_payload = json!({
        "model": "fast",
        "input": {"text": "invoice question"},
        "output_schema": {
            "type": "object",
            "properties": {"label": {"type": "string", "enum": ["billing", "support"]}},
            "required": ["label"],
            "additionalProperties": false
        },
        "timeout_ms": 80,
        "max_output_tokens": 256
    });
    *delay_ms.lock().unwrap() = 250;
    let timed_out = app
        .clone()
        .oneshot(
            Request::post("/v1/decisions")
                .header("authorization", format!("Bearer {}", caller_key.token))
                .header("content-type", "application/json")
                .body(Body::from(decision_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(timed_out.status(), StatusCode::GATEWAY_TIMEOUT);

    // Wait briefly for the spawned inner timeout handler to finish finalizing its DB row
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    *delay_ms.lock().unwrap() = 0;

    let recovered = app
        .clone()
        .oneshot(
            Request::post("/v1/decisions")
                .header("authorization", format!("Bearer {}", caller_key.token))
                .header("content-type", "application/json")
                .body(Body::from(decision_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        recovered.status(),
        StatusCode::OK,
        "timed-out decision leaked concurrency slot"
    );
    let rec_json: Value =
        serde_json::from_slice(&to_bytes(recovered.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(rec_json["decision"]["label"], "billing");

    upstream_task.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn round5_wave1_cny_cost_legacy_budget_reconciliation_balance_conversion_and_v1_models_metadata(
    pool: PgPool,
) {
    use axum::response::IntoResponse;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_app = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
            if stream {
                let sse = concat!(
                    "data: {\"id\":\"chatcmpl-cny-sse\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"你好\"}}]}\n\n",
                    "data: {\"id\":\"chatcmpl-cny-sse\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500,\"total_tokens\":1500,\"cost\":0.999,\"cost_details\":{\"upstream_inference_cost\":0.5},\"is_byok\":false}}\n\n",
                    "data: [DONE]\n\n"
                );
                axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .unwrap()
            } else {
                Json(json!({
                    "id": "chatcmpl-cny-buf",
                    "object": "chat.completion",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "OK"}, "finish_reason": "stop"}],
                    "usage": {
                        "prompt_tokens": 1000,
                        "completion_tokens": 500,
                        "total_tokens": 1500,
                        "cost": 0.999,
                        "cost_details": {"upstream_inference_cost": 0.5},
                        "is_byok": false
                    }
                }))
                .into_response()
            }
        }),
    );
    let upstream_task = tokio::spawn(async move {
        let _ = axum::serve(listener, upstream_app).await;
    });

    let mut state = test_state(None, pool.clone());
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state.vendor_cipher = Some(test_cipher());
    let app = router(state.clone());

    // Create org + workspace and seed legacy pre-CNY USD balance ($97.93) and
    // legacy USD project_budgets row BEFORE configuring platform_currency = CNY
    // (reproducing the exact production upgrade sequence on https://niu.io).
    let org = state.store.create_organization("wave1-org").await.unwrap();
    let scope = state.store.create_project(org, "wave1-ws").await.unwrap();
    let scope_held = state
        .store
        .create_project(org, "wave1-ws-held")
        .await
        .unwrap();
    state
        .store
        .publish_customer_balance_grant(
            org,
            niu_storage::CustomerBalanceGrantPublication {
                currency: "USD",
                amount_nanos: 97_930_000_000,
                reason: "Legacy USD deposit",
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    state
        .store
        .create_budget(scope, "USD", 10_000_000_000)
        .await
        .unwrap();
    state
        .store
        .create_budget(scope_held, "USD", 10_000_000_000)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE project_budgets SET reserved_nanos=100 \
         WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(org)
    .bind(scope_held.project_id)
    .execute(&pool)
    .await
    .unwrap();

    // Configure CNY as platform currency (matching https://niu.io production).
    state
        .store
        .configure_platform_currency("CNY")
        .await
        .unwrap();

    let (status, vendor) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "Wave1 OpenRouter CNY",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "fixture-secret-key"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor}");
    let vendor_id: Uuid = vendor["data"]["id"].as_str().unwrap().parse().unwrap();

    // 1) Add rich multimodal Chat model with reasoning + messages + responses
    let (status, qwen_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": "qwen/qwen3.8-flash",
            "upstream_model": "qwen/qwen3.8-flash",
            "enabled": true,
            "capabilities": {
                "supports_messages": true,
                "supports_messages_streaming": true,
                "supports_messages_tools": true,
                "supports_messages_streaming_tools": true,
                "supports_responses": true,
                "catalog": {
                    "name": "Qwen 3.8 Flash",
                    "description": "Fast multimodal coding and reasoning model",
                    "context_length": 1_000_000,
                    "max_completion_tokens": 65_536,
                    "input_modalities": ["text", "image", "file"],
                    "output_modalities": ["text"],
                    "supported_parameters": ["tools", "structured_outputs", "reasoning"]
                }
            },
            "pricing": {
                "currency": "CNY",
                "api_prompt_rate": 500_000_000,
                "api_completion_rate": 1_000_000_000,
                "cash_prompt_rate": 500_000_000,
                "cash_completion_rate": 1_000_000_000,
                "max_input_tokens": 1_000_000,
                "max_output_tokens": 65_536
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{qwen_resp}");

    // 2) Add a video-only model (like fastrouter/seedance-2.0) to verify niu-e8z1.42
    let (status, vid_vendor) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "Wave1 FastRouter Video",
            "adapter": "openai",
            "api_base": format!("http://{address}/v1"),
            "api_key": "fixture-secret-key"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vid_vendor}");
    let vid_vendor_id: Uuid = vid_vendor["data"]["id"].as_str().unwrap().parse().unwrap();
    let (status, vid_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vid_vendor_id}/models"),
        json!({
            "alias": "fastrouter/seedance-2.0",
            "upstream_model": "seedance-2.0",
            "enabled": true,
            "capabilities": {
                "catalog": {
                    "name": "Seedance 2.0",
                    "description": "Video generation model",
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["video"]
                },
                "video_schema": {
                    "version": 1,
                    "revision": "seedance-v1",
                    "model_alias": "fastrouter/seedance-2.0",
                    "upstream_model": "seedance-2.0",
                    "channel": "ark-direct-v1",
                    "maximum_body_bytes": 16384,
                    "maximum_content_items": 8,
                    "inputs": {
                        "text": {
                            "maximum_items": 2,
                            "maximum_bytes": 1024,
                            "https": false,
                            "data_mime_types": [],
                            "roles": [],
                            "role_required": false
                        },
                        "image_url": {
                            "maximum_items": 4,
                            "maximum_bytes": 512,
                            "https": true,
                            "data_mime_types": ["image/png"],
                            "roles": ["first_frame", "reference_image"],
                            "role_required": false
                        },
                        "video_url": {
                            "maximum_items": 2,
                            "maximum_bytes": 512,
                            "https": true,
                            "data_mime_types": [],
                            "roles": ["reference_video"],
                            "role_required": false
                        },
                        "audio_url": {
                            "maximum_items": 2,
                            "maximum_bytes": 512,
                            "https": true,
                            "data_mime_types": [],
                            "roles": ["reference_audio"],
                            "role_required": false
                        }
                    },
                    "controls": {
                        "resolution": {"kind": "choice", "values": ["720p"], "default": "720p"},
                        "ratio": {"kind": "choice", "values": ["16:9"], "default": "16:9"},
                        "duration": {"kind": "integer", "minimum": 1, "maximum": 10, "default": 5},
                        "frames_per_second": {"kind": "integer", "minimum": 24, "maximum": 60, "default": 24}
                    },
                    "required_controls": [],
                    "exclusive_controls": [],
                    "callbacks_qualified": false,
                    "output": {
                        "specifications": [{"resolution": "720p", "ratio": "16:9", "width": 1280, "height": 720}],
                        "estimator": "SeedancePixelsV1",
                        "estimator_revision": "pixels-v1"
                    }
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{vid_resp}");

    let supplier = state
        .store
        .create_provider_business("Wave1 Supplier")
        .await
        .unwrap();
    let vendor_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .associate_vendor_supplier(vendor_id, supplier, vendor_rev)
        .await
        .unwrap();

    let mut offer_rates = ProviderOfferInput {
        model_alias: "qwen/qwen3.8-flash".into(),
        currency: "CNY".into(),
        prompt_rate: "500000000".into(),
        completion_rate: "1000000000".into(),
        expected_revision: None,
    };
    let offer_rev = state
        .store
        .publish_provider_offer(supplier, &offer_rates)
        .await
        .unwrap();
    let offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='qwen/qwen3.8-flash'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, auth_resp) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
        json!({"rate_revision": offer_rev}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth_resp}");

    // Publish CNY customer selling price: 1 CNY/M prompt, 2 CNY/M completion.
    // For 1000 prompt + 500 completion => 1_000_000 + 1_000_000 = 2_000_000 nanos = 0.002 CNY.
    offer_rates.prompt_rate = "1000000000".into();
    offer_rates.completion_rate = "2000000000".into();
    state
        .store
        .publish_customer_tariff(scope, &offer_rates)
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff(scope_held, &offer_rates)
        .await
        .unwrap();

    // Seed an active CNY prepaid balance (5 CNY) alongside the legacy stranded USD balance.
    state
        .store
        .publish_customer_balance_grant(
            org,
            niu_storage::CustomerBalanceGrantPublication {
                currency: "CNY",
                amount_nanos: 5_000_000_000,
                reason: "Initial CNY balance",
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let key = state
        .store
        .issue_key(scope, "wave1-key", &["*".into()], 3600)
        .await
        .unwrap();

    // --- Test 1 (niu-e8z1.42): GET /v1/models and GET /v1/models/{id} full metadata ---
    let models_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/models")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(models_resp.status(), StatusCode::OK);
    let models_json: Value =
        serde_json::from_slice(&to_bytes(models_resp.into_body(), 256 * 1024).await.unwrap())
            .unwrap();
    let models = models_json["data"].as_array().unwrap();
    let qwen = models
        .iter()
        .find(|m| m["id"] == "qwen/qwen3.8-flash")
        .expect("qwen/qwen3.8-flash must be in /v1/models");
    assert_eq!(qwen["name"], "Qwen 3.8 Flash");
    assert_eq!(
        qwen["description"],
        "Fast multimodal coding and reasoning model"
    );
    assert_eq!(qwen["max_output_tokens"], 65_536);
    assert_eq!(qwen["architecture"]["modality"], "text+image+file->text");
    assert_eq!(
        qwen["architecture"]["input_modalities"],
        json!(["text", "image", "file"])
    );
    assert_eq!(qwen["architecture"]["output_modalities"], json!(["text"]));
    assert_eq!(qwen["pricing"]["currency"], "CNY");
    assert_eq!(qwen["pricing"]["prompt"], "0.000001");
    assert_eq!(qwen["pricing"]["completion"], "0.000002");
    assert_eq!(qwen["capabilities"]["chat_completions"], true);
    assert_eq!(qwen["capabilities"]["messages"], true);
    assert_eq!(qwen["capabilities"]["responses"], true);
    assert_eq!(qwen["capabilities"]["reasoning"], true);
    assert_eq!(qwen["capabilities"]["video"], false);
    assert_eq!(
        qwen["capabilities"]["input_modalities"],
        json!(["text", "image", "file"])
    );

    // Seedance video model (when visible in internal/own-key or media-priced mode):
    // verify direct video capability projection helper never emits max_output_tokens: 16384.
    let detail_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/models/qwen%2Fqwen3.8-flash")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail_resp.status(), StatusCode::OK);
    let detail_json: Value =
        serde_json::from_slice(&to_bytes(detail_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(detail_json["id"], "qwen/qwen3.8-flash");
    assert_eq!(detail_json["pricing"]["prompt"], "0.000001");
    assert_eq!(detail_json["capabilities"]["messages"], true);

    // Make fastrouter/seedance-2.0 callable in Internal mode and confirm max_output_tokens is null
    let mut internal_state = state.clone();
    internal_state.operating_mode = crate::state::OperatingMode::Internal;
    let internal_app = router(internal_state);
    let video_detail = internal_app
        .oneshot(
            Request::get("/v1/models/fastrouter%2Fseedance-2.0")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(video_detail.status(), StatusCode::OK);
    let video_json: Value =
        serde_json::from_slice(&to_bytes(video_detail.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        video_json["max_output_tokens"].is_null(),
        "video model must not fabricate max_output_tokens: {video_json}"
    );
    assert_eq!(video_json["capabilities"]["video"], true);
    assert_eq!(video_json["capabilities"]["chat_completions"], false);
    assert_eq!(
        video_json["architecture"]["output_modalities"],
        json!(["video"])
    );

    // --- Test 2 (niu-ey6a + niu-e8z1.40): CNY buffered & streaming dispatch ---
    // Must auto-reconcile stale legacy USD project_budgets row (reserved_nanos = 0) -> 200 OK!
    let buf_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "qwen/qwen3.8-flash",
                        "messages": [{"role": "user", "content": "hi"}],
                        "max_tokens": 64
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(buf_resp.status(), StatusCode::OK);
    assert_eq!(
        buf_resp.headers()["x-niu-billing-currency"]
            .to_str()
            .unwrap(),
        "CNY"
    );
    assert_eq!(
        buf_resp.headers()["x-niu-cost-currency"].to_str().unwrap(),
        "CNY"
    );
    assert_eq!(
        buf_resp.headers()["x-niu-cost-nanos"].to_str().unwrap(),
        "2000000"
    );
    let buf_bytes = to_bytes(buf_resp.into_body(), 65536).await.unwrap();
    let buf_str = String::from_utf8(buf_bytes.to_vec()).unwrap();
    assert!(!buf_str.contains("cost_details"));
    assert!(!buf_str.contains("upstream_inference_cost"));
    let buf_json: Value = serde_json::from_str(&buf_str).unwrap();
    assert!(
        buf_json["usage"].get("cost").is_none(),
        "CNY response must omit unlabeled OpenRouter USD usage.cost: {buf_json}"
    );
    assert_eq!(buf_json["usage"]["cost_currency"], "CNY");
    assert_eq!(buf_json["usage"]["niu_cost"]["currency"], "CNY");
    assert_eq!(buf_json["usage"]["niu_cost"]["amount_nanos"], "2000000");
    assert_eq!(buf_json["usage"]["niu_cost"]["amount"].to_string(), "0.002");

    // Verify project_budgets row was reconciled to CNY
    let reconciled_cur: String = sqlx::query_scalar(
        "SELECT currency FROM project_budgets WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(org)
    .bind(scope.project_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reconciled_cur, "CNY");

    // Streaming SSE on CNY must ALSO omit unlabeled usage.cost and emit cost_currency + niu_cost
    let sse_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "qwen/qwen3.8-flash",
                        "messages": [{"role": "user", "content": "hi"}],
                        "max_tokens": 64,
                        "stream": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    assert_eq!(
        sse_resp.headers()["x-niu-cost-currency"].to_str().unwrap(),
        "CNY"
    );
    let sse_text = String::from_utf8(
        to_bytes(sse_resp.into_body(), 65536)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!sse_text.contains("\"cost\":"));
    assert!(!sse_text.contains("cost_details"));
    assert!(sse_text.contains("\"cost_currency\":\"CNY\""));
    assert!(sse_text.contains("\"amount_nanos\":\"2000000\""));

    // Verify niu-ey6a fail-closed invariant: if legacy USD budget has active reserved_nanos > 0,
    // dispatch MUST still fail closed (503) rather than clobbering active holds!
    let held_key = state
        .store
        .issue_key(scope_held, "wave1-held-key", &["*".into()], 3600)
        .await
        .unwrap();
    let blocked_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", held_key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "qwen/qwen3.8-flash",
                        "messages": [{"role": "user", "content": "hi"}],
                        "max_tokens": 64
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // --- Test 3 (niu-e8z1.40): /v1/credits currency flags & atomic USD->CNY conversion ---
    let credits_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/credits")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(credits_resp.status(), StatusCode::OK);
    let credits_json: Value =
        serde_json::from_slice(&to_bytes(credits_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(credits_json["platform_currency"], "CNY");
    let accounts = credits_json["data"].as_array().unwrap();
    let usd_acct = accounts.iter().find(|a| a["currency"] == "USD").unwrap();
    let cny_acct = accounts.iter().find(|a| a["currency"] == "CNY").unwrap();
    assert_eq!(usd_acct["spendable_in_platform_currency"], false);
    assert_eq!(cny_acct["spendable_in_platform_currency"], true);

    let idem_key = Uuid::new_v4();
    let conv_payload = json!({
        "source_currency": "USD",
        "target_currency": "CNY",
        "exchange_rate": "7.0",
        "reason": "Migrate legacy USD balance to CNY platform currency",
        "idempotency_key": idem_key
    });
    let (status, conv_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/organizations/{org}/billing/conversions"),
        conv_payload.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{conv_resp}");
    assert_eq!(conv_resp["data"]["source_amount_nanos"], "97930000000");
    assert_eq!(conv_resp["data"]["target_amount_nanos"], "685510000000");
    assert_eq!(conv_resp["data"]["source_balance_after_nanos"], "0");

    // Exact idempotent replay returns the exact same receipt without double-crediting
    let (status, replay_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/organizations/{org}/billing/conversions"),
        conv_payload,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replay_resp}");
    assert_eq!(replay_resp["data"]["id"], conv_resp["data"]["id"]);

    // Conflicting idempotency key reuse returns 409 Conflict
    let (status, _) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/organizations/{org}/billing/conversions"),
        json!({
            "source_currency": "USD",
            "target_currency": "CNY",
            "exchange_rate": "7.2",
            "reason": "Different rate",
            "idempotency_key": idem_key
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Trying to convert again now that USD balance is 0 returns 402
    let (status, _) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/organizations/{org}/billing/conversions"),
        json!({
            "source_currency": "USD",
            "target_currency": "CNY",
            "exchange_rate": "7.0",
            "reason": "No funds left",
            "idempotency_key": Uuid::new_v4()
        }),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);

    // Listing conversions returns the immutable receipt
    let (status, list_resp) = admin_json(
        &app,
        Method::GET,
        &format!("/api/v1/organizations/{org}/billing/conversions"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list_resp}");
    assert_eq!(list_resp["data"].as_array().unwrap().len(), 1);
    assert_eq!(list_resp["data"][0]["id"], conv_resp["data"]["id"]);

    upstream_task.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn openrouter_multi_protocol_defaults_and_hosted_streamable_http_mcp(pool: PgPool) {
    use axum::routing::get;

    let upstream = Router::new()
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "data": [
                        {
                            "id": "qwen/qwen3.8-flash",
                            "name": "Qwen 3.8 Flash",
                            "context_length": 131072,
                            "architecture": {
                                "modality": "text->text",
                                "input_modalities": ["text"],
                                "output_modalities": ["text"]
                            },
                            "supported_parameters": ["tools", "structured_outputs", "max_tokens", "reasoning"]
                        },
                        {
                            "id": "openai/text-embedding-3-small",
                            "name": "Text Embedding 3 Small",
                            "context_length": 8191,
                            "architecture": {
                                "modality": "text->embeddings",
                                "input_modalities": ["text"],
                                "output_modalities": ["embeddings"]
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "chatcmpl-mcp-1",
                    "object": "chat.completion",
                    "created": 1750000000,
                    "model": body["model"],
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": "hello from chat"},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 12, "completion_tokens": 4, "total_tokens": 16}
                }))
            }),
        )
        .route(
            "/v1/responses",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "resp_or_1",
                    "object": "response",
                    "status": "completed",
                    "model": body["model"],
                    "output": [{
                        "type": "message",
                        "role": "assistant",
                        "status": "completed",
                        "content": [{"type": "output_text", "text": "hello from responses"}]
                    }],
                    "usage": {"input_tokens": 10, "output_tokens": 5, "total_tokens": 15}
                }))
            }),
        )
        .route(
            "/v1/messages",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "msg_or_1",
                    "type": "message",
                    "role": "assistant",
                    "model": body["model"],
                    "content": [{"type": "text", "text": "hello from messages"}],
                    "stop_reason": "end_turn",
                    "usage": {"input_tokens": 11, "output_tokens": 6}
                }))
            }),
        )
        .route(
            "/v1/embeddings",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "object": "list",
                    "model": body["model"],
                    "data": [{
                        "object": "embedding",
                        "index": 0,
                        "embedding": [0.1, 0.2, 0.3]
                    }],
                    "usage": {"prompt_tokens": 4, "total_tokens": 4}
                }))
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    let compiler = crate::vendors::publication::Compiler::new(
        state.config.models.clone(),
        std::iter::once("PROVIDER_KEY".to_owned()).collect(),
    )
    .expect("compile static catalog");
    state.store = state.store.clone().with_route_compiler(Arc::new(compiler));
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("CNY")
        .await
        .unwrap();
    state.vendor_cipher = Some(test_cipher());
    let app = router(state.clone());

    let supplier = state
        .store
        .create_provider_business("OpenRouter")
        .await
        .unwrap();
    let (status, vendor) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "OpenRouter Multi-Protocol",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "openrouter-live-secret"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor}");
    let vendor_id: Uuid = vendor["data"]["id"].as_str().unwrap().parse().unwrap();
    let vendor_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .associate_vendor_supplier(vendor_id, supplier, vendor_rev)
        .await
        .unwrap();

    // 1. Import models from OpenRouter /v1/models (which omits "responses" & "messages" from supported_parameters)
    let (status, import_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/import"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{import_resp}");
    assert_eq!(import_resp["data"]["imported"], 2);

    let saved = state.store.vendor_models(vendor_id).await.unwrap();
    let chat_model = saved
        .iter()
        .find(|m| m.upstream_model == "qwen/qwen3.8-flash")
        .expect("chat model imported");
    let embed_model = saved
        .iter()
        .find(|m| m.upstream_model == "openai/text-embedding-3-small")
        .expect("embedding model imported");

    for flag in [
        "supports_tool_calls",
        "supports_streaming_tool_calls",
        "supports_structured_output",
        "supports_responses",
        "supports_messages",
        "supports_messages_streaming",
        "supports_messages_tools",
        "supports_messages_streaming_tools",
    ] {
        assert_eq!(chat_model.capabilities[flag], true, "chat {flag}");
    }
    assert_eq!(chat_model.capabilities["supports_embeddings"], false);
    assert_eq!(embed_model.capabilities["supports_embeddings"], true);
    assert_eq!(
        embed_model.capabilities["supports_embedding_dimensions"],
        true
    );
    assert_eq!(embed_model.capabilities["supports_embedding_base64"], true);
    assert_eq!(embed_model.capabilities["supports_messages"], false);
    assert_eq!(embed_model.capabilities["supports_responses"], false);

    // 2. Publish commercial offers + retail prices for both models so they are live & callable
    let org = state
        .store
        .create_organization("multi-proto-org")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "multi-proto-ws")
        .await
        .unwrap();
    state
        .store
        .create_budget(scope, "CNY", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_balance_grant(
            org,
            niu_storage::CustomerBalanceGrantPublication {
                currency: "CNY",
                amount_nanos: 50_000_000_000,
                reason: "Multi-protocol test credits",
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Enable imported models via the real admin API before commercial offer authorization.
    for m in [&chat_model, &embed_model] {
        let (status, enabled_resp) = admin_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
            json!({
                "alias": m.alias,
                "upstream_model": m.upstream_model,
                "public_catalog": true,
                "enabled": true,
                "capabilities": m.capabilities,
                "expected_revision": m.revision
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{enabled_resp}");
    }

    for alias in [&chat_model.alias, &embed_model.alias] {
        let offer_rates = ProviderOfferInput {
            model_alias: alias.clone(),
            currency: "CNY".into(),
            prompt_rate: "500000000".into(),
            completion_rate: "1000000000".into(),
            expected_revision: None,
        };
        let offer_rev = state
            .store
            .publish_provider_offer(supplier, &offer_rates)
            .await
            .unwrap();
        let offer_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias=$2",
        )
        .bind(supplier)
        .bind(alias)
        .fetch_one(&pool)
        .await
        .unwrap();
        let (status, auth_resp) = admin_json(
            &app,
            Method::PUT,
            &format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
            json!({"rate_revision": offer_rev}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{auth_resp}");

        let retail = ProviderOfferInput {
            model_alias: alias.clone(),
            currency: "CNY".into(),
            prompt_rate: "1000000000".into(),
            completion_rate: "2000000000".into(),
            expected_revision: None,
        };
        state
            .store
            .publish_customer_tariff(scope, &retail)
            .await
            .unwrap();
    }

    // 3. Simulate a legacy OpenRouter row (supports_responses=false, no supports_messages) via the
    //    real admin API, re-authorize its offer, then clear the v3 backfill marker so
    //    bootstrap_route_registry re-runs the one-time v3 backfill and upgrades it WITHOUT
    //    invalidating its active commercial offer!
    let latest_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendor_models WHERE alias=$1")
        .bind(&chat_model.alias)
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut legacy_caps = chat_model.capabilities.clone();
    if let Some(obj) = legacy_caps.as_object_mut() {
        obj.insert("supports_responses".into(), json!(false));
        obj.remove("supports_messages");
        obj.remove("supports_messages_streaming");
        obj.remove("supports_messages_tools");
        obj.remove("supports_messages_streaming_tools");
    }
    let (status, downgrade_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": chat_model.alias,
            "upstream_model": chat_model.upstream_model,
            "public_catalog": true,
            "enabled": true,
            "capabilities": legacy_caps,
            "expected_revision": latest_rev
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{downgrade_resp}");
    sqlx::query("DELETE FROM registry_capability_backfills WHERE name = 'openrouter_multi_protocol_capabilities_v3'")
        .execute(&pool)
        .await
        .unwrap();
    // Re-authorize offer after manual test SQL mutation, then run bootstrap_route_registry
    let chat_offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias=$2",
    )
    .bind(supplier)
    .bind(&chat_model.alias)
    .fetch_one(&pool)
    .await
    .unwrap();
    let chat_offer_rev: Uuid =
        sqlx::query_scalar("SELECT current_revision FROM provider_offers WHERE id=$1")
            .bind(chat_offer_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, _) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/{supplier}/offers/{chat_offer_id}/authorization"),
        json!({"rate_revision": chat_offer_rev}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    state
        .store
        .bootstrap_route_registry(Vec::new(), None)
        .await
        .unwrap();
    let offer_still_active: bool =
        sqlx::query_scalar("SELECT active FROM provider_offers WHERE id=$1")
            .bind(chat_offer_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        offer_still_active,
        "v3 capability backfill must preserve active commercial offer"
    );

    let key = state
        .store
        .issue_key(
            scope,
            "Multi-Protocol + MCP Key",
            &[chat_model.alias.clone(), embed_model.alias.clone()],
            3600,
        )
        .await
        .unwrap();

    // 4. Verify live /v1/messages, /v1/responses, and /v1/embeddings ALL succeed 200 OK out of the box!
    let msg_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/messages")
                .header("authorization", format!("Bearer {}", key.token))
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "max_tokens": 64,
                        "messages": [{"role": "user", "content": "hi"}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let msg_status = msg_resp.status();
    let msg_body: Value =
        serde_json::from_slice(&to_bytes(msg_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(msg_status, StatusCode::OK, "POST /v1/messages: {msg_body}");
    assert_eq!(msg_body["content"][0]["text"], "hello from messages");

    let responses_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/responses")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "input": "hi"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let resp_status = responses_resp.status();
    let resp_body: Value =
        serde_json::from_slice(&to_bytes(responses_resp.into_body(), 65536).await.unwrap())
            .unwrap();
    assert_eq!(
        resp_status,
        StatusCode::OK,
        "POST /v1/responses: {resp_body}"
    );

    let embed_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/embeddings")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": embed_model.alias,
                        "input": "semantic search query"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let embed_status = embed_resp.status();
    let embed_body: Value =
        serde_json::from_slice(&to_bytes(embed_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(
        embed_status,
        StatusCode::OK,
        "POST /v1/embeddings: {embed_body}"
    );
    assert_eq!(embed_body["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));

    // 5. Verify Hosted Streamable HTTP MCP endpoint (/mcp) end-to-end
    // 5a. CORS preflight
    let preflight = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::OPTIONS)
                .uri("/mcp")
                .header("origin", "https://claude.ai")
                .header("access-control-request-method", "POST")
                .header(
                    "access-control-request-headers",
                    "authorization, content-type, mcp-protocol-version",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(matches!(
        preflight.status(),
        StatusCode::OK | StatusCode::NO_CONTENT
    ));
    assert_eq!(preflight.headers()["access-control-allow-origin"], "*");

    // 5b. Unauthenticated GET/POST /mcp trigger HTTP 401 + RFC 9728 WWW-Authenticate by default;
    //     authenticated (or ?discovery=public) GET -> 405, DELETE -> 204
    let unauth_get_mcp = app
        .clone()
        .oneshot(
            Request::get("/mcp")
                .header("host", "niu.io")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_get_mcp.status(), StatusCode::UNAUTHORIZED);
    assert!(
        unauth_get_mcp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(
                "resource_metadata=\"https://niu.io/.well-known/oauth-protected-resource\""
            )),
        "unauthenticated GET /mcp must return RFC 9728 WWW-Authenticate"
    );
    let unauth_post_mcp = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("host", "niu.io")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": { "protocolVersion": "2025-06-18" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_post_mcp.status(), StatusCode::UNAUTHORIZED);
    assert!(
        unauth_post_mcp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(
                "resource_metadata=\"https://niu.io/.well-known/oauth-protected-resource\""
            )),
        "unauthenticated POST /mcp must return RFC 9728 WWW-Authenticate"
    );

    let get_mcp = app
        .clone()
        .oneshot(
            Request::get("/mcp")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_mcp.status(), StatusCode::METHOD_NOT_ALLOWED);
    let get_mcp_public = app
        .clone()
        .oneshot(
            Request::get("/mcp?discovery=public")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_mcp_public.status(), StatusCode::METHOD_NOT_ALLOWED);
    let del_mcp = app
        .clone()
        .oneshot(Request::delete("/mcp").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(del_mcp.status(), StatusCode::NO_CONTENT);

    // 5c. Explicit ?discovery=public (and X-Niu-Mcp-Public-Discovery: 1) allows unauthenticated
    //     initialize + notification (202) + tools/list (core vs all) + connect_guide
    let init_resp = app
        .clone()
        .oneshot(
            Request::post("/mcp?discovery=public")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": { "protocolVersion": "2025-06-18" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(init_resp.status(), StatusCode::OK);
    assert_eq!(init_resp.headers()["mcp-protocol-version"], "2025-06-18");
    let init_json: Value =
        serde_json::from_slice(&to_bytes(init_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(init_json["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init_json["result"]["serverInfo"]["name"], "niu");

    let notif_resp = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("x-niu-mcp-public-discovery", "1")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/initialized"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(notif_resp.status(), StatusCode::ACCEPTED);

    let list_core = app
        .clone()
        .oneshot(
            Request::post("/mcp?discovery=public")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let list_core_json: Value =
        serde_json::from_slice(&to_bytes(list_core.into_body(), 65536).await.unwrap()).unwrap();
    let core_tools = list_core_json["result"]["tools"].as_array().unwrap();
    let core_names: Vec<&str> = core_tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(core_names.contains(&"create_chat_completion"));
    assert!(core_names.contains(&"get_credits"));
    assert!(!core_names.contains(&"create_embeddings"));
    // Verify create_chat_completion documents reasoning.enabled and reasoning.effort
    let chat_tool = core_tools
        .iter()
        .find(|t| t["name"] == "create_chat_completion")
        .unwrap();
    assert!(
        chat_tool["inputSchema"]["properties"]["reasoning"]["properties"]["enabled"].is_object()
    );
    assert!(
        chat_tool["inputSchema"]["properties"]["reasoning"]["properties"]["effort"].is_object()
    );

    let list_all = app
        .clone()
        .oneshot(
            Request::post("/mcp?toolsets=all&discovery=public")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let list_all_json: Value =
        serde_json::from_slice(&to_bytes(list_all.into_body(), 65536).await.unwrap()).unwrap();
    let all_names: Vec<&str> = list_all_json["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(all_names.contains(&"create_message"));
    assert!(all_names.contains(&"create_response"));
    assert!(all_names.contains(&"create_embeddings"));
    assert!(all_names.contains(&"list_video_models"));

    // 5d. Even with ?discovery=public, calling a protected tool/resource returns HTTP 401 + WWW-Authenticate
    let unauth_key = app
        .clone()
        .oneshot(
            Request::post("/mcp?discovery=public")
                .header("host", "niu.io")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 4,
                        "method": "tools/call",
                        "params": {"name": "inspect_key", "arguments": {}}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_key.status(), StatusCode::UNAUTHORIZED);
    assert!(
        unauth_key
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(
                "resource_metadata=\"https://niu.io/.well-known/oauth-protected-resource\""
            ))
    );

    // 5e. Authenticated MCP tool calls: get_credits, list_models, create_chat_completion, get_generation, resources/read, prompts/get
    let mcp_credits = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 5,
                        "method": "tools/call",
                        "params": {"name": "get_credits", "arguments": {}}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let mcp_credits_json: Value =
        serde_json::from_slice(&to_bytes(mcp_credits.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        mcp_credits_json["result"].get("isError").is_none(),
        "{mcp_credits_json}"
    );
    let credits_data = &mcp_credits_json["result"]["structuredContent"]["data"];
    let first_acct = credits_data["accounts"]
        .as_array()
        .or_else(|| credits_data.as_array())
        .and_then(|arr| arr.first())
        .expect("credits account");
    assert_eq!(first_acct["currency"], "CNY", "{mcp_credits_json}");

    let mcp_recent = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 55,
                        "method": "tools/call",
                        "params": {"name": "list_recent_requests", "arguments": {"limit": 5}}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let mcp_recent_json: Value =
        serde_json::from_slice(&to_bytes(mcp_recent.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        mcp_recent_json["result"].get("isError").is_none(),
        "{mcp_recent_json}"
    );

    let mcp_chat = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 6,
                        "method": "tools/call",
                        "params": {
                            "name": "create_chat_completion",
                            "arguments": {
                                "model": chat_model.alias,
                                "messages": [{"role": "user", "content": "ping via mcp"}]
                            }
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let mcp_chat_json: Value =
        serde_json::from_slice(&to_bytes(mcp_chat.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        mcp_chat_json["result"].get("isError").is_none(),
        "{mcp_chat_json}"
    );
    let chat_struct = &mcp_chat_json["result"]["structuredContent"];
    assert_eq!(
        chat_struct["response"]["choices"][0]["message"]["content"],
        "hello from chat"
    );
    let attempt_id = chat_struct["attempt_id"].as_str().expect("attempt_id");

    // Verify resources/read on niu://generations/{attempt_id} and prompts/get
    let res_gen = app
        .clone()
        .oneshot(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 7,
                        "method": "resources/read",
                        "params": {"uri": format!("niu://generations/{attempt_id}")}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let res_gen_json: Value =
        serde_json::from_slice(&to_bytes(res_gen.into_body(), 65536).await.unwrap()).unwrap();
    let gen_text = res_gen_json["result"]["contents"][0]["text"]
        .as_str()
        .unwrap();
    assert!(gen_text.contains(attempt_id), "{gen_text}");
    assert!(!gen_text.contains("openrouter-live-secret"));

    let prompt_resp = app
        .clone()
        .oneshot(
            Request::post("/mcp?discovery=public")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 8,
                        "method": "prompts/get",
                        "params": {
                            "name": "consult_model",
                            "arguments": {"model": chat_model.alias, "prompt": "Review this diff"}
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let prompt_json: Value =
        serde_json::from_slice(&to_bytes(prompt_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        prompt_json["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains(&chat_model.alias)
    );

    // 6. v0.4.10 multi-SDK model listing & introspection:
    //    x-api-key and x-goog-api-key work on /v1/models, /v1/models/{id}, /v1/key (with workspace_slug & workspace_name), /v1/credits,
    //    and GET /v1beta/models + GET /v1beta/models/{id} return Google GenAI model format!
    for (header_name, header_val) in [
        ("x-api-key", key.token.as_str()),
        ("x-goog-api-key", key.token.as_str()),
    ] {
        let models_resp = app
            .clone()
            .oneshot(
                Request::get("/v1/models")
                    .header(header_name, header_val)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            models_resp.status(),
            StatusCode::OK,
            "GET /v1/models with {header_name}"
        );

        let one_model_resp = app
            .clone()
            .oneshot(
                Request::get(format!("/v1/models/{}", chat_model.alias))
                    .header(header_name, header_val)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            one_model_resp.status(),
            StatusCode::OK,
            "GET /v1/models/{{id}} with {header_name}"
        );

        let key_resp = app
            .clone()
            .oneshot(
                Request::get("/v1/key")
                    .header(header_name, header_val)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            key_resp.status(),
            StatusCode::OK,
            "GET /v1/key with {header_name}"
        );
        let key_json: Value =
            serde_json::from_slice(&to_bytes(key_resp.into_body(), 65536).await.unwrap()).unwrap();
        assert!(
            key_json["data"]["workspace_slug"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "GET /v1/key must expose workspace_slug: {key_json}"
        );
        assert!(
            key_json["data"]["workspace_name"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "GET /v1/key must expose workspace_name: {key_json}"
        );

        let credits_resp = app
            .clone()
            .oneshot(
                Request::get("/v1/credits")
                    .header(header_name, header_val)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            credits_resp.status(),
            StatusCode::OK,
            "GET /v1/credits with {header_name}"
        );
    }

    // Conflicting Authorization + x-api-key must still fail closed with 401.
    let conflict_models = app
        .clone()
        .oneshot(
            Request::get("/v1/models")
                .header("authorization", format!("Bearer {}", key.token))
                .header("x-api-key", "niu_conflicting_key_value")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_models.status(), StatusCode::UNAUTHORIZED);

    // Google GenAI v1beta model listing & retrieval
    let v1beta_list = app
        .clone()
        .oneshot(
            Request::get("/v1beta/models?pageSize=1")
                .header("x-goog-api-key", &key.token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(v1beta_list.status(), StatusCode::OK);
    let v1beta_json: Value =
        serde_json::from_slice(&to_bytes(v1beta_list.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(v1beta_json["models"].as_array().unwrap().len(), 1);
    assert!(
        v1beta_json["models"][0]["name"]
            .as_str()
            .unwrap()
            .starts_with("models/")
    );
    assert_eq!(v1beta_json["nextPageToken"], "1");

    let v1beta_get = app
        .clone()
        .oneshot(
            Request::get(format!("/v1beta/models/{}", chat_model.alias))
                .header("x-goog-api-key", &key.token)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(v1beta_get.status(), StatusCode::OK);
    let v1beta_one: Value =
        serde_json::from_slice(&to_bytes(v1beta_get.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(v1beta_one["name"], format!("models/{}", chat_model.alias));
    assert_eq!(v1beta_one["baseModelId"], chat_model.alias);

    // Reject query ?key= on GET /v1beta/models
    let v1beta_query_key = app
        .clone()
        .oneshot(
            Request::get(format!("/v1beta/models?key={}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(v1beta_query_key.status(), StatusCode::BAD_REQUEST);

    // Compatible reasoning + reasoning_effort succeeds 200 on both /v1/chat/completions and /v1/responses,
    // while contradictory combinations still fail 400.
    let compat_chat = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "messages": [{"role": "user", "content": "hi"}],
                        "reasoning": {"enabled": true},
                        "reasoning_effort": "low"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(compat_chat.status(), StatusCode::OK);

    let conflict_chat = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "messages": [{"role": "user", "content": "hi"}],
                        "reasoning": {"enabled": false},
                        "reasoning_effort": "high"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_chat.status(), StatusCode::BAD_REQUEST);

    let compat_responses = app
        .clone()
        .oneshot(
            Request::post("/v1/responses")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "input": "hi",
                        "reasoning": {"enabled": true},
                        "reasoning_effort": "low"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(compat_responses.status(), StatusCode::OK);

    let conflict_responses = app
        .clone()
        .oneshot(
            Request::post("/v1/responses")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": chat_model.alias,
                        "input": "hi",
                        "reasoning": {"enabled": false},
                        "reasoning_effort": "high"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_responses.status(), StatusCode::BAD_REQUEST);

    upstream_task.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn v049_nullable_max_output_tokens_catalog_sync_and_public_ssr(pool: PgPool) {
    use axum::{
        Json, Router,
        routing::{get, post},
    };
    use std::sync::Mutex;

    let captured_chat_max = Arc::new(Mutex::new(Vec::<i64>::new()));
    let captured_resp_max = Arc::new(Mutex::new(Vec::<i64>::new()));
    let captured_msg_max = Arc::new(Mutex::new(Vec::<i64>::new()));
    let chat_log = captured_chat_max.clone();
    let resp_log = captured_resp_max.clone();
    let msg_log = captured_msg_max.clone();

    let upstream = Router::new()
        .route(
            "/v1/key",
            get(|| async {
                Json(json!({
                    "data": {
                        "label": "sk-or-v049",
                        "is_free_tier": false
                    }
                }))
            }),
        )
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "data": [
                        {
                            "id": "qwen/qwen3.8-flash",
                            "name": "Qwen3.8 Flash",
                            "description": "Fast multimodal reasoning model",
                            "context_length": 1_000_000,
                            "top_provider": {"max_completion_tokens": 131_072},
                            "architecture": {
                                "modality": "text+image->text",
                                "input_modalities": ["text", "image"],
                                "output_modalities": ["text"]
                            },
                            "supported_parameters": ["tools", "structured_outputs", "reasoning", "include_reasoning", "max_tokens"]
                        },
                        {
                            "id": "custom/capped-model",
                            "name": "Custom Capped",
                            "context_length": 262_144,
                            "top_provider": {"max_completion_tokens": 65_536},
                            "architecture": {
                                "modality": "text->text",
                                "input_modalities": ["text"],
                                "output_modalities": ["text"]
                            },
                            "supported_parameters": ["tools", "max_tokens"]
                        }
                    ]
                }))
            }),
        )
        .route(
            "/v1/models/user",
            get(|| async {
                Json(json!({
                    "data": [
                        {
                            "id": "qwen/qwen3.8-flash",
                            "name": "Qwen3.8 Flash",
                            "description": "Fast multimodal reasoning model",
                            "context_length": 1_000_000,
                            "top_provider": {"max_completion_tokens": 131_072},
                            "architecture": {
                                "modality": "text+image->text",
                                "input_modalities": ["text", "image"],
                                "output_modalities": ["text"]
                            },
                            "supported_parameters": ["tools", "structured_outputs", "reasoning", "include_reasoning", "max_tokens"]
                        },
                        {
                            "id": "custom/capped-model",
                            "name": "Custom Capped",
                            "context_length": 262_144,
                            "top_provider": {"max_completion_tokens": 65_536},
                            "architecture": {
                                "modality": "text->text",
                                "input_modalities": ["text"],
                                "output_modalities": ["text"]
                            },
                            "supported_parameters": ["tools", "max_tokens"]
                        }
                    ]
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |Json(body): Json<Value>| {
                let chat_log = chat_log.clone();
                async move {
                    let max_val = body["max_completion_tokens"]
                        .as_i64()
                        .or_else(|| body["max_tokens"].as_i64())
                        .unwrap_or(-1);
                    chat_log.lock().unwrap().push(max_val);
                    Json(json!({
                        "id": "chatcmpl-v049",
                        "object": "chat.completion",
                        "created": 1750000000,
                        "model": body["model"],
                        "choices": [{
                            "index": 0,
                            "message": {"role": "assistant", "content": "ok"},
                            "finish_reason": "stop"
                        }],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14}
                    }))
                }
            }),
        )
        .route(
            "/v1/responses",
            post(move |Json(body): Json<Value>| {
                let resp_log = resp_log.clone();
                async move {
                    resp_log
                        .lock()
                        .unwrap()
                        .push(body["max_output_tokens"].as_i64().unwrap_or(-1));
                    Json(json!({
                        "id": "resp-v049",
                        "object": "response",
                        "status": "completed",
                        "model": body["model"],
                        "output": [{
                            "type": "message",
                            "role": "assistant",
                            "status": "completed",
                            "content": [{"type": "output_text", "text": "ok"}]
                        }],
                        "usage": {"input_tokens": 10, "output_tokens": 4, "total_tokens": 14}
                    }))
                }
            }),
        )
        .route(
            "/v1/messages",
            post(move |Json(body): Json<Value>| {
                let msg_log = msg_log.clone();
                async move {
                    msg_log
                        .lock()
                        .unwrap()
                        .push(body["max_tokens"].as_i64().unwrap_or(-1));
                    Json(json!({
                        "id": "msg-v049",
                        "type": "message",
                        "role": "assistant",
                        "model": body["model"],
                        "content": [{"type": "text", "text": "ok"}],
                        "stop_reason": "end_turn",
                        "usage": {"input_tokens": 10, "output_tokens": 4}
                    }))
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    let compiler = crate::vendors::publication::Compiler::new(
        state.config.models.clone(),
        std::iter::once("PROVIDER_KEY".to_owned()).collect(),
    )
    .expect("compile static catalog");
    state.store = state.store.clone().with_route_compiler(Arc::new(compiler));
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("CNY")
        .await
        .unwrap();
    state.vendor_cipher = Some(test_cipher());
    let app = router(state.clone());

    let supplier = state
        .store
        .create_provider_business("OpenRouter")
        .await
        .unwrap();
    let (status, vendor) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "OpenRouter v049",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "openrouter-v049-secret"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor}");
    let vendor_id: Uuid = vendor["data"]["id"].as_str().unwrap().parse().unwrap();
    let vendor_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .associate_vendor_supplier(vendor_id, supplier, vendor_rev)
        .await
        .unwrap();

    // Seed two commercial models simulating pre-v0.4.9 production state:
    // - qwen/qwen3.8-flash: legacy 16384 max_output_tokens contradicting catalog 131072, empty supported_parameters=[]
    // - custom/capped-model: explicit operator custom override max_output_tokens=8192 (must be preserved!)
    let (status, _) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": "qwen/qwen3.8-flash",
            "upstream_model": "qwen/qwen3.8-flash",
            "public_catalog": true,
            "enabled": true,
            "capabilities": {
                "catalog": {
                    "name": "Qwen3.8 Flash",
                    "description": "Fast multimodal reasoning model",
                    "context_length": 1_000_000,
                    "max_completion_tokens": 131_072,
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"],
                    "supported_parameters": []
                }
            },
            "pricing": {
                "currency": "CNY",
                "api_prompt_rate": 1_000_000,
                "api_completion_rate": 3_000_000,
                "cash_prompt_rate": 1_000_000,
                "cash_completion_rate": 3_000_000,
                "max_input_tokens": 1_000_000,
                "max_output_tokens": 16_384
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": "custom/capped-model",
            "upstream_model": "custom/capped-model",
            "public_catalog": true,
            "enabled": true,
            "capabilities": {
                "catalog": {
                    "name": "Custom Capped",
                    "context_length": 262_144,
                    "max_completion_tokens": 65_536,
                    "input_modalities": ["text"],
                    "output_modalities": ["text"],
                    "supported_parameters": []
                }
            },
            "pricing": {
                "currency": "CNY",
                "api_prompt_rate": 1_000_000,
                "api_completion_rate": 2_000_000,
                "cash_prompt_rate": 1_000_000,
                "cash_completion_rate": 2_000_000,
                "max_input_tokens": 262_144,
                "max_output_tokens": 8_192
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Authorize commercial offers and publish CNY standard prices for both models.
    let mut offer_ids = Vec::new();
    for (alias, prompt_rate, completion_rate) in [
        ("qwen/qwen3.8-flash", 1_155_000_000_i64, 3_619_000_000_i64),
        ("custom/capped-model", 500_000_000_i64, 1_500_000_000_i64),
    ] {
        let offer = ProviderOfferInput {
            model_alias: alias.to_owned(),
            currency: "CNY".into(),
            prompt_rate: (prompt_rate / 2).to_string(),
            completion_rate: (completion_rate / 2).to_string(),
            expected_revision: None,
        };
        let offer_rev = state
            .store
            .publish_provider_offer(supplier, &offer)
            .await
            .unwrap();
        let offer_id: Uuid = sqlx::query_scalar(
            "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias=$2",
        )
        .bind(supplier)
        .bind(alias)
        .fetch_one(&pool)
        .await
        .unwrap();
        let (status, auth_resp) = admin_json(
            &app,
            Method::PUT,
            &format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
            json!({"rate_revision": offer_rev}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{auth_resp}");
        offer_ids.push(offer_id);

        let (status, pub_resp) = admin_json(
            &app,
            Method::POST,
            "/api/v1/admin/pricing/standard-prices",
            json!({
                "model_alias": alias,
                "currency": "CNY",
                "expected_version": "0",
                "idempotency_key": Uuid::new_v4(),
                "reason": "v049 standard CNY price",
                "schedule": {
                    "kind": "text",
                    "prompt_rate": prompt_rate.to_string(),
                    "completion_rate": completion_rate.to_string(),
                    "cached_prompt_rate": "123200000",
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null,
                    "context_tiers": [],
                    "minimum_charge_nanos": "0",
                    "request_fee_nanos": "0"
                }
            }),
        )
        .await;
        assert!(
            matches!(status, StatusCode::OK | StatusCode::CREATED),
            "publish standard failed: {status} {pub_resp}"
        );
    }

    // Re-run startup backfill `nullable_route_max_output_tokens_v1` as on production upgrade.
    sqlx::query(
        "DELETE FROM registry_capability_backfills WHERE name = 'nullable_route_max_output_tokens_v1'",
    )
    .execute(&pool)
    .await
    .unwrap();
    state
        .store
        .bootstrap_route_registry(Vec::new(), None)
        .await
        .unwrap();

    // Offers must remain active after the legacy 16384 backfill.
    for offer_id in &offer_ids {
        let active: bool = sqlx::query_scalar("SELECT active FROM provider_offers WHERE id=$1")
            .bind(offer_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(active, "offer {offer_id} must remain active after backfill");
    }

    let org = state.store.create_organization("v049-org").await.unwrap();
    let scope = state.store.create_project(org, "v049-ws").await.unwrap();
    state
        .store
        .create_budget(scope, "CNY", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_balance_grant(
            org,
            niu_storage::CustomerBalanceGrantPublication {
                currency: "CNY",
                amount_nanos: 50_000_000_000,
                reason: "v049 credits",
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(scope, "v049-key", &["*".into()], 3600)
        .await
        .unwrap();

    // 1. Verify /v1/models before catalog sync:
    //    - qwen/qwen3.8-flash inherits 131072 (not 16384!)
    //    - custom/capped-model preserves explicit override 8192!
    //    - reasoning is still false until catalog_sync refreshes supported_parameters.
    let models_resp = app
        .clone()
        .oneshot(
            Request::get("/v1/models")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(models_resp.status(), StatusCode::OK);
    let models_json: Value =
        serde_json::from_slice(&to_bytes(models_resp.into_body(), 256 * 1024).await.unwrap())
            .unwrap();
    let data = models_json["data"].as_array().unwrap();
    let qwen_before = data
        .iter()
        .find(|m| m["id"] == "qwen/qwen3.8-flash")
        .unwrap();
    let custom_before = data
        .iter()
        .find(|m| m["id"] == "custom/capped-model")
        .unwrap();
    assert_eq!(qwen_before["max_output_tokens"], 131_072);
    assert_eq!(qwen_before["catalog"]["max_completion_tokens"], 131_072);
    assert_eq!(qwen_before["capabilities"]["reasoning"], false);
    assert_eq!(custom_before["max_output_tokens"], 8_192);

    // 2. Verify runtime admission parity across Chat, Responses, and Messages:
    //    65536 passes through unclamped (> legacy 16384!), 200000 clamps cleanly to 131072.
    for (req_max, expected_upstream) in [(65_536_i64, 65_536_i64), (200_000_i64, 131_072_i64)] {
        let chat_res = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "model": "qwen/qwen3.8-flash",
                            "messages": [{"role": "user", "content": "hi"}],
                            "max_completion_tokens": req_max
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(chat_res.status(), StatusCode::OK);
        assert_eq!(
            *captured_chat_max.lock().unwrap().last().unwrap(),
            expected_upstream
        );

        let resp_res = app
            .clone()
            .oneshot(
                Request::post("/v1/responses")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "model": "qwen/qwen3.8-flash",
                            "input": "hi",
                            "max_output_tokens": req_max
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp_res.status(), StatusCode::OK);
        assert_eq!(
            *captured_resp_max.lock().unwrap().last().unwrap(),
            expected_upstream
        );
    }

    let msg_res = app
        .clone()
        .oneshot(
            Request::post("/v1/messages")
                .header("authorization", format!("Bearer {}", key.token))
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "model": "qwen/qwen3.8-flash",
                        "max_tokens": 65_536,
                        "messages": [{"role": "user", "content": "hi"}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(msg_res.status(), StatusCode::OK);
    assert_eq!(*captured_msg_max.lock().unwrap().last().unwrap(), 65_536);

    // 3. Run background catalog metadata sync: must populate supported_parameters,
    //    flip capabilities.reasoning to true, and preserve active commercial offers.
    let updated = crate::vendors::catalog_sync::sync_once(&state, true).await;
    assert_eq!(
        updated, 2,
        "both models with empty supported_parameters should refresh"
    );
    for offer_id in &offer_ids {
        let active: bool = sqlx::query_scalar("SELECT active FROM provider_offers WHERE id=$1")
            .bind(offer_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(
            active,
            "offer {offer_id} must stay active after catalog_sync"
        );
    }

    let models_after = app
        .clone()
        .oneshot(
            Request::get("/v1/models")
                .header("authorization", format!("Bearer {}", key.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(models_after.status(), StatusCode::OK);
    let after_json: Value = serde_json::from_slice(
        &to_bytes(models_after.into_body(), 256 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let qwen_after = after_json["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "qwen/qwen3.8-flash")
        .unwrap();
    assert_eq!(qwen_after["capabilities"]["reasoning"], true);
    assert_eq!(qwen_after["max_output_tokens"], 131_072);
    let params = qwen_after["catalog"]["supported_parameters"]
        .as_array()
        .unwrap();
    assert!(params.iter().any(|v| v == "reasoning"), "{params:?}");
    assert!(params.iter().any(|v| v == "tools"), "{params:?}");

    // 4. Verify live SSR /pricing and /models HTML injection against PG17 AppState.
    let tmp_html = std::env::temp_dir().join(format!("niu-ssr-{}.html", Uuid::new_v4()));
    std::fs::write(
        &tmp_html,
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"UTF-8\"/><title>Niu</title></head><body><main class=\"route-loading\"></main><script>window.__reactRouterContext = {};</script></body></html>",
    )
    .unwrap();
    let pricing_resp =
        crate::web::static_site::render_public_page_for_test(&state, &tmp_html, true).await;
    assert_eq!(pricing_resp.status(), StatusCode::OK);
    let pricing_html = String::from_utf8(
        to_bytes(pricing_resp.into_body(), 256 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(
        pricing_html
            .contains("<title>Pricing — Niu | Transparent Pay-As-You-Go AI Model Rates</title>")
    );
    assert!(pricing_html.contains("qwen/qwen3.8-flash"));
    assert!(pricing_html.contains("¥1.155"));
    assert!(pricing_html.contains("¥3.619"));
    assert!(pricing_html.contains("131.1K"));
    assert!(pricing_html.contains("Reasoning"));
    assert!(pricing_html.contains("application/ld+json"));

    let models_ssr_resp =
        crate::web::static_site::render_public_page_for_test(&state, &tmp_html, false).await;
    assert_eq!(models_ssr_resp.status(), StatusCode::OK);
    let models_ssr_html = String::from_utf8(
        to_bytes(models_ssr_resp.into_body(), 256 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(
        models_ssr_html
            .contains("<title>Models — Niu | Unified Multi-Protocol AI Model Catalog</title>")
    );
    assert!(models_ssr_html.contains("<h1>Niu Model Catalog</h1>"));
    assert!(models_ssr_html.contains("qwen/qwen3.8-flash"));

    let _ = std::fs::remove_file(&tmp_html);
    upstream_task.abort();
}
