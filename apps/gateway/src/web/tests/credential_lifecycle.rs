use super::*;
use axum::{
    extract::{Path as AxumPath, State as AxumState},
    http::{HeaderMap, Method, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use std::sync::atomic::{AtomicUsize, Ordering};

const ADMIN: &str = "niu-test-admin-token-that-is-long-1234";
const MASTER: &str = "vendor-test-master-secret-at-least-32-characters";

type HeaderMockFn = Arc<Mutex<Box<dyn Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync>>>;
type JsonMockFn = Arc<Mutex<Box<dyn Fn(&HeaderMap, &Value) -> (StatusCode, String) + Send + Sync>>>;
type PathMockFn = Arc<Mutex<Box<dyn Fn(&HeaderMap, &str) -> (StatusCode, String) + Send + Sync>>>;

#[derive(Clone)]
struct MockUpstreamState {
    key_calls: Arc<AtomicUsize>,
    models_calls: Arc<AtomicUsize>,
    user_models_calls: Arc<AtomicUsize>,
    chat_calls: Arc<AtomicUsize>,
    gemini_gen_calls: Arc<Mutex<Vec<String>>>,
    key_behavior: HeaderMockFn,
    models_behavior: HeaderMockFn,
    user_models_behavior: HeaderMockFn,
    chat_behavior: JsonMockFn,
    gemini_gen_behavior: PathMockFn,
}

impl MockUpstreamState {
    fn new() -> Self {
        Self {
            key_calls: Arc::new(AtomicUsize::new(0)),
            models_calls: Arc::new(AtomicUsize::new(0)),
            user_models_calls: Arc::new(AtomicUsize::new(0)),
            chat_calls: Arc::new(AtomicUsize::new(0)),
            gemini_gen_calls: Arc::new(Mutex::new(Vec::new())),
            key_behavior: Arc::new(Mutex::new(Box::new(|_| {
                (StatusCode::NOT_FOUND, r#"{"error":"not found"}"#.to_owned())
            }))),
            models_behavior: Arc::new(Mutex::new(Box::new(|_| {
                (
                    StatusCode::OK,
                    r#"{"data":[{"id":"openai/gpt-4o"}]}"#.to_owned(),
                )
            }))),
            user_models_behavior: Arc::new(Mutex::new(Box::new(|_| {
                (
                    StatusCode::OK,
                    r#"{"data":[{"id":"openai/gpt-4o"}]}"#.to_owned(),
                )
            }))),
            chat_behavior: Arc::new(Mutex::new(Box::new(|_, _| {
                (
                    StatusCode::OK,
                    r#"{"id":"chatcmpl-1","choices":[{"index":0,"message":{"role":"assistant","content":"OK"}}]}"#.to_owned(),
                )
            }))),
            gemini_gen_behavior: Arc::new(Mutex::new(Box::new(|_, _| {
                (
                    StatusCode::OK,
                    r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.to_owned(),
                )
            }))),
        }
    }

    fn set_key<F>(&self, f: F)
    where
        F: Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync + 'static,
    {
        *self.key_behavior.lock().unwrap() = Box::new(f);
    }

    fn set_models<F>(&self, f: F)
    where
        F: Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync + 'static,
    {
        *self.models_behavior.lock().unwrap() = Box::new(f);
    }

    fn set_user_models<F>(&self, f: F)
    where
        F: Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync + 'static,
    {
        *self.user_models_behavior.lock().unwrap() = Box::new(f);
    }

    fn set_chat<F>(&self, f: F)
    where
        F: Fn(&HeaderMap, &Value) -> (StatusCode, String) + Send + Sync + 'static,
    {
        *self.chat_behavior.lock().unwrap() = Box::new(f);
    }

    fn set_gemini_gen<F>(&self, f: F)
    where
        F: Fn(&HeaderMap, &str) -> (StatusCode, String) + Send + Sync + 'static,
    {
        *self.gemini_gen_behavior.lock().unwrap() = Box::new(f);
    }
}

async fn spawn_mock_upstream(mock: MockUpstreamState) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let app =
        Router::new()
            .route(
                "/v1/key",
                get(
                    |AxumState(m): AxumState<MockUpstreamState>, h: HeaderMap| async move {
                        m.key_calls.fetch_add(1, Ordering::SeqCst);
                        let (status, body) = (m.key_behavior.lock().unwrap())(&h);
                        (
                            status,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            body,
                        )
                            .into_response()
                    },
                ),
            )
            .route(
                "/v1/models",
                get(
                    |AxumState(m): AxumState<MockUpstreamState>, h: HeaderMap| async move {
                        m.models_calls.fetch_add(1, Ordering::SeqCst);
                        let (status, body) = (m.models_behavior.lock().unwrap())(&h);
                        let ct = if body.trim_start().starts_with('<') {
                            "text/html"
                        } else {
                            "application/json"
                        };
                        (status, [(axum::http::header::CONTENT_TYPE, ct)], body).into_response()
                    },
                ),
            )
            .route(
                "/v1/models/user",
                get(
                    |AxumState(m): AxumState<MockUpstreamState>, h: HeaderMap| async move {
                        m.user_models_calls.fetch_add(1, Ordering::SeqCst);
                        let (status, body) = (m.user_models_behavior.lock().unwrap())(&h);
                        (
                            status,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            body,
                        )
                            .into_response()
                    },
                ),
            )
            .route(
                "/v1/chat/completions",
                post(
                    |AxumState(m): AxumState<MockUpstreamState>,
                     h: HeaderMap,
                     Json(b): Json<Value>| async move {
                        m.chat_calls.fetch_add(1, Ordering::SeqCst);
                        let (status, body) = (m.chat_behavior.lock().unwrap())(&h, &b);
                        (
                            status,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            body,
                        )
                            .into_response()
                    },
                ),
            )
            .route(
                "/v1/models/{action}",
                post(
                    |AxumState(m): AxumState<MockUpstreamState>,
                     AxumPath(action): AxumPath<String>,
                     h: HeaderMap| async move {
                        m.gemini_gen_calls.lock().unwrap().push(action.clone());
                        let (status, body) = (m.gemini_gen_behavior.lock().unwrap())(&h, &action);
                        (
                            status,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            body,
                        )
                            .into_response()
                    },
                ),
            )
            .with_state(mock);
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (base, handle)
}

async fn api_call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    api_call_with_headers(app, method, path, body, &[]).await
}

async fn api_call_with_headers(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {ADMIN}"));
    for (k, v) in extra_headers {
        req = req.header(*k, *v);
    }
    let body_bytes = match body {
        Some(v) => {
            req = req.header("content-type", "application/json");
            axum::body::Body::from(v.to_string())
        }
        None => axum::body::Body::empty(),
    };
    let resp = app
        .clone()
        .oneshot(req.body(body_bytes).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn attach_active_commercial_model(
    state: &AppState,
    pool: &PgPool,
    provider_id: Uuid,
    vendor_id: Uuid,
    alias: &str,
    upstream_model: &str,
) {
    state
        .store
        .upsert_vendor_model(
            vendor_id,
            niu_storage::VendorModelInput {
                alias: alias.into(),
                upstream_model: upstream_model.into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_rev = state
        .store
        .publish_provider_offer(
            provider_id,
            &niu_storage::ProviderOfferInput {
                model_alias: alias.into(),
                currency: "USD".into(),
                prompt_rate: "2500".into(),
                completion_rate: "10000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias=$2",
    )
    .bind(provider_id)
    .bind(alias)
    .fetch_one(pool)
    .await
    .unwrap();
    state
        .store
        .enable_authorized_provider_offer(
            provider_id,
            offer_id,
            offer_rev,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn preset_connect_private_proof_duplicate_protection_and_list_sql(pool: PgPool) {
    let mock = MockUpstreamState::new();
    let (base, server) = spawn_mock_upstream(mock.clone()).await;

    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap(),
    ));
    state
        .preset_endpoint_overrides
        .insert("openrouter".into(), base.clone());
    state
        .preset_endpoint_overrides
        .insert("google".into(), base.clone());
    let app = router(state.clone());

    // 1. Fresh DB: GET /api/v1/admin/providers and /connections both return 200 OK.
    let (st_p, providers_resp) = api_call(&app, Method::GET, "/api/v1/admin/providers", None).await;
    assert_eq!(st_p, StatusCode::OK, "{providers_resp}");
    let (st_c, conns_resp) = api_call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/connections",
        None,
    )
    .await;
    assert_eq!(st_c, StatusCode::OK, "{conns_resp}");

    // 2. OpenRouter: public /models returns 200 without auth while /key returns 404 -> MUST NOT fall back to /models!
    mock.set_key(|_| (StatusCode::NOT_FOUND, r#"{"error":"not found"}"#.into()));
    mock.set_models(|_| (StatusCode::OK, r#"{"data":[{"id":"a/b"}]}"#.into()));
    let (st, body) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "sk-or-v1-should-not-verify-404A" })),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");
    assert_eq!(
        mock.models_calls.load(Ordering::SeqCst),
        0,
        "must never fall back to public /models for OpenRouter auth"
    );
    let transient_id: Uuid = body["data"]["id"].as_str().unwrap().parse().unwrap();
    state.store.retire_vendor(transient_id).await.unwrap();

    // 3. OpenRouter: 200 empty body or disabled key must NOT verify.
    mock.set_key(|_| (StatusCode::OK, String::new()));
    let (st, body) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "sk-or-v1-empty-body-check-0001" })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::ACCEPTED,
        "empty 200 must never verify: {body}"
    );
    let empty_id: Uuid = body["data"]["id"].as_str().unwrap().parse().unwrap();
    state.store.retire_vendor(empty_id).await.unwrap();

    mock.set_key(|_| {
        (
            StatusCode::OK,
            r#"{"data":{"disabled":true,"label":"revoked"}}"#.into(),
        )
    });
    let (st, body) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "sk-or-v1-disabled-key-check-0002" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["type"], "credential_disabled");

    // 4. OpenRouter: real authenticated /key payload verifies and creates key cleanly.
    mock.set_key(|h| {
        if h.get("authorization").and_then(|v| v.to_str().ok())
            == Some("Bearer sk-or-v1-valid-openrouter-4Q6Z")
        {
            (
                StatusCode::OK,
                r#"{"data":{"label":"prod","usage":1.25,"limit":100,"limit_remaining":98.75,"disabled":false}}"#.into(),
            )
        } else {
            (
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"message":"User not found.","code":401}}"#.into(),
            )
        }
    });
    let (st, created) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "  sk-or-v1-valid-openrouter-4Q6Z  " })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    assert_eq!(created["data"]["credential_hint"], "•••• 4Q6Z");
    assert_eq!(created["data"]["verification_status"], "verified");
    assert!(created["data"]["last_used_at"].is_null());

    // 5. Duplicate submission returns 200 duplicate with ZERO extra upstream call.
    let calls_before = mock.key_calls.load(Ordering::SeqCst);
    let (st_dup, dup) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "sk-or-v1-valid-openrouter-4Q6Z" })),
    )
    .await;
    assert_eq!(st_dup, StatusCode::OK, "{dup}");
    assert_eq!(dup["outcome"], "duplicate");
    assert_eq!(dup["data"]["id"], created["data"]["id"]);
    assert_eq!(mock.key_calls.load(Ordering::SeqCst), calls_before);

    // 6. Legacy POST /connections with different adapter & same key MUST NOT bypass dedupe.
    let (st_legacy, _) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(json!({
            "name": "Bypass attempt",
            "adapter": "openai",
            "api_base": base,
            "api_key": "sk-or-v1-valid-openrouter-4Q6Z"
        })),
    )
    .await;
    assert_eq!(st_legacy, StatusCode::CONFLICT);

    // 7. Google AI Studio: 400 API_KEY_INVALID -> credential_rejected; 403 geo -> region_or_access_restricted;
    //    403 WAF HTML -> transient (NOT definitive key rejection).
    mock.set_models(|h| match h.get("x-goog-api-key").and_then(|v| v.to_str().ok()) {
        Some("AIzaSyInvalidKey00001") => (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"code":400,"status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#.into(),
        ),
        Some("AIzaSyRegionBlocked02") => (
            StatusCode::FORBIDDEN,
            r#"{"error":{"code":403,"message":"User location is not supported for the API use; region not supported"}}"#.into(),
        ),
        Some("AIzaSyWafChallenge003") => (
            StatusCode::FORBIDDEN,
            "<!DOCTYPE html><html><title>Just a moment...</title></html>".into(),
        ),
        Some("AIzaSyValidFirst7K2P") | Some("AIzaSyValidSecond7K2P") => (
            StatusCode::OK,
            r#"{"models":[{"name":"models/gemini-2.5-pro"}]}"#.into(),
        ),
        _ => (
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"message":"invalid"}}"#.into(),
        ),
    });

    let (st, body) = api_call_with_headers(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyInvalidKey00001" })),
        &[("idempotency-key", "connect-invalid-idem-1")],
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["type"], "credential_rejected");

    // Read-only /jobs lookup returns terminal failed state cleanly for recovery.
    let (st_job_fail, body_job_fail) = api_call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/jobs?operation=connect&idempotency_key=connect-invalid-idem-1&preset=google",
        None,
    )
    .await;
    assert_eq!(st_job_fail, StatusCode::OK, "{body_job_fail}");
    assert_eq!(body_job_fail["data"]["status"], "failed", "{body_job_fail}");
    assert_eq!(
        body_job_fail["data"]["last_error_code"],
        "credential_rejected"
    );

    let (st_job_404, _) = api_call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/jobs?operation=connect&idempotency_key=never-submitted-idem&preset=google",
        None,
    )
    .await;
    assert_eq!(st_job_404, StatusCode::NOT_FOUND);

    let (st, body) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyRegionBlocked02" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["type"], "region_or_access_restricted");

    let (st, body) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyWafChallenge003" })),
    )
    .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["data"]["verification_status"], "transient_error");

    // 8. Distinct keys with identical last-4 suffix both work with separate ordinals.
    let (st1, g1) = api_call_with_headers(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyValidFirst7K2P" })),
        &[("idempotency-key", "connect-google-ok-idem-1")],
    )
    .await;
    assert_eq!(st1, StatusCode::CREATED, "{g1}");

    // Read-only /jobs lookup returns succeeded job + created vendor record.
    let (st_job_ok, body_job_ok) = api_call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/jobs?operation=connect&idempotency_key=connect-google-ok-idem-1&preset=google",
        None,
    )
    .await;
    assert_eq!(st_job_ok, StatusCode::OK, "{body_job_ok}");
    assert_eq!(body_job_ok["data"]["status"], "succeeded", "{body_job_ok}");
    assert_eq!(body_job_ok["vendor"]["id"], g1["data"]["id"]);

    // 8b. Presets endpoint exposes verified key URLs (niu-b5il.44) & model families (niu-b5il.43).
    let (st_presets, body_presets) =
        api_call(&app, Method::GET, "/api/v1/admin/providers/presets", None).await;
    assert_eq!(st_presets, StatusCode::OK, "{body_presets}");
    let presets = body_presets["data"].as_array().unwrap();
    let qiniu_p = presets.iter().find(|p| p["id"] == "qiniu").unwrap();
    assert_eq!(
        qiniu_p["api_key_url"],
        "https://portal.qiniu.com/ai-inference/api-key"
    );
    assert_eq!(qiniu_p["api_key_url_kind"], "direct");
    let fastrouter_p = presets.iter().find(|p| p["id"] == "fastrouter").unwrap();
    assert_eq!(
        fastrouter_p["api_key_url"],
        "https://fastrouter-docs.wecitytech.com/en/docs/quickstart/get-api-key"
    );
    assert_eq!(fastrouter_p["api_key_url_kind"], "guide");
    let babelark_p = presets.iter().find(|p| p["id"] == "babelark").unwrap();
    assert!(babelark_p.get("api_key_url").is_none());
    let google_p = presets.iter().find(|p| p["id"] == "google").unwrap();
    assert!(
        google_p["model_families"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "gemini")
    );
    let (st2, g2) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyValidSecond7K2P" })),
    )
    .await;
    assert_eq!(st2, StatusCode::CREATED, "{g2}");
    assert_eq!(g1["data"]["credential_hint"], "•••• 7K2P");
    assert_eq!(g2["data"]["credential_hint"], "•••• 7K2P");
    assert_ne!(g1["data"]["id"], g2["data"]["id"]);
    assert_ne!(g1["data"]["key_ordinal"], g2["data"]["key_ordinal"]);

    // 9. Preset endpoint cannot be mutated via legacy PUT /connections/{id}.
    let g1_id = g1["data"]["id"].as_str().unwrap();
    let g1_rev = g1["data"]["revision"].as_i64().unwrap();
    let (st_put, _) = api_call(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/connections/{g1_id}"),
        Some(json!({
            "name": "Google AI Studio",
            "api_base": "https://evil.example.com/v1beta",
            "enabled": true,
            "expected_revision": g1_rev
        })),
    )
    .await;
    assert_eq!(st_put, StatusCode::BAD_REQUEST);

    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn replace_requires_real_execution_proof_and_tracks_versioned_last_used_at(pool: PgPool) {
    let mock = MockUpstreamState::new();
    mock.set_models(|_| {
        (
            StatusCode::OK,
            r#"{"models":[{"name":"models/gemini-2.5-pro"},{"name":"models/gemini-2.5-flash"}]}"#
                .into(),
        )
    });
    mock.set_gemini_gen(|h, action| {
        let key = h.get("x-goog-api-key").and_then(|v| v.to_str().ok());
        match (key, action) {
            // Zero-quota key can SEE models in GET /models, but fails real generateContent with limit: 0!
            (Some("AIzaSyZeroQuotaKey2222"), _) => (
                StatusCode::TOO_MANY_REQUESTS,
                r#"{"error":{"code":429,"message":"You exceeded your current quota, limit: 0"}}"#
                    .into(),
            ),
            // Partial failure key passes flash, hits pre-execution 429 rate limit on pro!
            (Some("AIzaSyPartialKey3333"), "gemini-2.5-flash:generateContent") => (
                StatusCode::OK,
                r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.into(),
            ),
            (Some("AIzaSyPartialKey3333"), "gemini-2.5-pro:generateContent") => (
                StatusCode::TOO_MANY_REQUESTS,
                r#"{"error":{"message":"rate limit exceeded, please retry"}}"#.into(),
            ),
            (Some("AIzaSyFullValidKey4444"), _) => (
                StatusCode::OK,
                r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.into(),
            ),
            _ => (
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"message":"invalid api key"}}"#.into(),
            ),
        }
    });
    let (base, server) = spawn_mock_upstream(mock.clone()).await;

    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap(),
    ));
    state
        .preset_endpoint_overrides
        .insert("google".into(), base.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // 1. Connect Google AI Studio Key 1 and attach TWO active commercial models.
    let (st, created) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyOriginalKey1111" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let vendor_id: Uuid = created["data"]["id"].as_str().unwrap().parse().unwrap();
    let provider_id: Uuid = created["provider_id"].as_str().unwrap().parse().unwrap();
    let rev1 = created["data"]["revision"].as_i64().unwrap();

    attach_active_commercial_model(
        &state,
        &pool,
        provider_id,
        vendor_id,
        "google/gemini-2.5-pro",
        "gemini-2.5-pro",
    )
    .await;
    attach_active_commercial_model(
        &state,
        &pool,
        provider_id,
        vendor_id,
        "google/gemini-2.5-flash",
        "gemini-2.5-flash",
    )
    .await;

    // Record a real dispatched business attempt at rev1 (bind route before dispatch).
    let scope = state.store.default_workspace().await.unwrap();
    let op_id = Uuid::new_v4();
    let att_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO operations(id, organization_id, project_id, model_alias) \
         VALUES($1, $2, $3, 'google/gemini-2.5-pro')",
    )
    .bind(op_id)
    .bind(scope.organization_id)
    .bind(scope.project_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attempts(id, organization_id, project_id, operation_id, resource_id, offer_revision, execution, usage_confidence, settlement) \
         VALUES($1, $2, $3, $4, 'google/gemini-2.5-pro', 'rev1', 'not_sent', 'unknown', 'unresolved')",
    )
    .bind(att_id)
    .bind(scope.organization_id)
    .bind(scope.project_id)
    .bind(op_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO managed_attempt_routes(attempt_id, vendor_id, model_alias, vendor_revision, model_revision) \
         VALUES($1, $2, 'google/gemini-2.5-pro', $3, 1)",
    )
    .bind(att_id)
    .bind(vendor_id)
    .bind(rev1)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE attempts \
         SET execution = 'confirmed_completed', \
             usage_confidence = 'provider_reported', \
             prompt_tokens = 12, \
             completion_tokens = 6, \
             dispatched_at = now() - interval '2 minutes', \
             completed_at = now() - interval '1 minute' \
         WHERE id = $1",
    )
    .bind(att_id)
    .execute(&pool)
    .await
    .unwrap();

    // 2. Zero-quota Google key passes GET /models BUT fails real generateContent -> MUST REJECT & keep Key 1!
    let (st_q, q_body) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyZeroQuotaKey2222",
            "expected_revision": rev1
        })),
    )
    .await;
    assert_eq!(st_q, StatusCode::UNPROCESSABLE_ENTITY, "{q_body}");
    assert_eq!(
        q_body["error"]["type"],
        "credential_quota_or_account_blocked"
    );
    let unchanged = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged["credential_hint"], "•••• 1111");
    assert_eq!(unchanged["revision"], rev1);

    // 3. Partial-failure key passes flash (alphabetically first), hits 503 on pro ->
    //    MUST defer (202), keep Key 1 active, AND checkpoint `gemini-2.5-flash` in
    //    `provider_credential_job_probes` so retry skips flash and probes ONLY pro!
    mock.gemini_gen_calls.lock().unwrap().clear();
    let (st_part, part_body) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyPartialKey3333",
            "expected_revision": rev1
        })),
    )
    .await;
    assert_eq!(st_part, StatusCode::ACCEPTED, "{part_body}");
    let part_job_id: Uuid = part_body["job_id"].as_str().unwrap().parse().unwrap();
    let still_old = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(still_old["credential_hint"], "•••• 1111");
    assert_eq!(still_old["revision"], rev1);

    // Now pro recovers; run worker and verify flash was NOT re-probed!
    mock.gemini_gen_calls.lock().unwrap().clear();
    mock.set_gemini_gen(|_, _| {
        (
            StatusCode::OK,
            r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.into(),
        )
    });
    sqlx::query(
        "UPDATE provider_credential_jobs SET next_attempt_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(part_job_id)
    .execute(&pool)
    .await
    .unwrap();
    let processed =
        crate::vendors::credential_lifecycle::process_due_credential_jobs(&state, "retry-worker")
            .await;
    assert_eq!(processed, 1);
    let retried_calls = mock.gemini_gen_calls.lock().unwrap().clone();
    assert_eq!(
        retried_calls,
        vec!["gemini-2.5-pro:generateContent".to_owned()],
        "already-verified model must be checkpointed and not re-probed"
    );

    // 4. After swap completes: new key has null `last_used_at`, while version 1 preserves historical attribution!
    let swapped = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(swapped["credential_hint"], "•••• 3333");
    assert_eq!(swapped["revision"], rev1 + 1);
    assert_eq!(swapped["credential_effective_revision"], rev1 + 1);
    assert!(swapped["last_used_at"].is_null(), "{swapped}");

    let versions = state
        .store
        .vendor_credential_versions(vendor_id)
        .await
        .unwrap();
    assert_eq!(versions.len(), 2, "{versions:?}");
    assert_eq!(versions[0]["credential_hint"], "•••• 1111");
    assert_eq!(versions[0]["business_attempt_count"], 1);
    assert!(versions[0]["last_used_at"].is_string());
    assert_eq!(versions[1]["credential_hint"], "•••• 3333");
    assert_eq!(versions[1]["business_attempt_count"], 0);
    assert!(versions[1]["last_used_at"].is_null());

    // 5. OpenRouter active-model replace proves BOTH /models/user AND real /chat/completions execution!
    state
        .preset_endpoint_overrides
        .insert("openrouter".into(), base.clone());
    let app_or = router(state.clone());
    mock.set_key(|_| {
        (
            StatusCode::OK,
            r#"{"data":{"label":"or","usage":0,"limit":20,"limit_remaining":20,"disabled":false}}"#
                .into(),
        )
    });
    mock.set_user_models(
        |h| match h.get("authorization").and_then(|v| v.to_str().ok()) {
            Some("Bearer sk-or-v1-missing-scope-0001") => (
                StatusCode::OK,
                r#"{"data":[{"id":"openai/gpt-4o-mini"}]}"#.into(),
            ),
            _ => (
                StatusCode::OK,
                r#"{"data":[{"id":"openai/gpt-4o"},{"id":"openai/gpt-4o-mini"}]}"#.into(),
            ),
        },
    );
    mock.set_chat(|h, _| match h.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer sk-or-v1-no-credit-0002") => (
            StatusCode::PAYMENT_REQUIRED,
            r#"{"error":{"code":402,"message":"Insufficient credits"}}"#.into(),
        ),
        _ => (
            StatusCode::OK,
            r#"{"id":"chatcmpl-or","choices":[{"index":0,"message":{"role":"assistant","content":"OK"}}]}"#.into(),
        ),
    });
    let (st_or, or_created) = api_call(
        &app_or,
        Method::POST,
        "/api/v1/admin/providers/presets/openrouter/keys",
        Some(json!({ "api_key": "sk-or-v1-live-active-OR01" })),
    )
    .await;
    assert_eq!(st_or, StatusCode::CREATED, "{or_created}");
    let or_vid: Uuid = or_created["data"]["id"].as_str().unwrap().parse().unwrap();
    let or_pid: Uuid = or_created["provider_id"].as_str().unwrap().parse().unwrap();
    let or_rev = or_created["data"]["revision"].as_i64().unwrap();
    attach_active_commercial_model(
        &state,
        &pool,
        or_pid,
        or_vid,
        "openai/gpt-4o",
        "openai/gpt-4o",
    )
    .await;

    // Missing model in /models/user -> 422 credential_scope_insufficient!
    let (st_m, body_m) = api_call(
        &app_or,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{or_vid}/replace"),
        Some(json!({ "api_key": "sk-or-v1-missing-scope-0001", "expected_revision": or_rev })),
    )
    .await;
    assert_eq!(st_m, StatusCode::UNPROCESSABLE_ENTITY, "{body_m}");
    assert_eq!(body_m["error"]["type"], "credential_scope_insufficient");

    // Passes /key & /models/user BUT fails real /chat/completions with 402 -> 422 credential_quota_or_account_blocked!
    let (st_c, body_c) = api_call(
        &app_or,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{or_vid}/replace"),
        Some(json!({ "api_key": "sk-or-v1-no-credit-0002", "expected_revision": or_rev })),
    )
    .await;
    assert_eq!(st_c, StatusCode::UNPROCESSABLE_ENTITY, "{body_c}");
    assert_eq!(
        body_c["error"]["type"],
        "credential_quota_or_account_blocked"
    );

    // Passes /key, /models/user, AND real /chat/completions -> swaps cleanly!
    let (st_s, body_s) = api_call(
        &app_or,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{or_vid}/replace"),
        Some(json!({ "api_key": "sk-or-v1-live-next-OR02", "expected_revision": or_rev })),
    )
    .await;
    assert_eq!(st_s, StatusCode::OK, "{body_s}");
    assert_eq!(body_s["outcome"], "replaced");
    assert_eq!(body_s["data"]["credential_hint"], "•••• OR02");

    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn per_model_pause_impact_health_exclusion_and_concurrent_pause_guard(pool: PgPool) {
    let mock = MockUpstreamState::new();
    mock.set_models(|_| {
        (
            StatusCode::OK,
            r#"{"models":[{"name":"models/gemini-2.5-pro"},{"name":"models/gemini-2.5-flash"}]}"#
                .into(),
        )
    });
    let (base, server) = spawn_mock_upstream(mock.clone()).await;

    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap(),
    ));
    state
        .preset_endpoint_overrides
        .insert("google".into(), base.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // Create two sibling Google keys under the same provider.
    let (st1, k1) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSySiblingKeyA1111" })),
    )
    .await;
    assert_eq!(st1, StatusCode::CREATED, "{k1}");
    let (st2, k2) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSySiblingKeyB2222" })),
    )
    .await;
    assert_eq!(st2, StatusCode::CREATED, "{k2}");

    let k1_id: Uuid = k1["data"]["id"].as_str().unwrap().parse().unwrap();
    let k1_rev = k1["data"]["revision"].as_i64().unwrap();
    let k2_id: Uuid = k2["data"]["id"].as_str().unwrap().parse().unwrap();
    let k2_rev = k2["data"]["revision"].as_i64().unwrap();
    let provider_id: Uuid = k1["provider_id"].as_str().unwrap().parse().unwrap();

    attach_active_commercial_model(
        &state,
        &pool,
        provider_id,
        k1_id,
        "google/gemini-2.5-pro",
        "gemini-2.5-pro",
    )
    .await;
    attach_active_commercial_model(
        &state,
        &pool,
        provider_id,
        k1_id,
        "google/gemini-2.5-flash",
        "gemini-2.5-flash",
    )
    .await;

    // 1. Mark Sibling Key 2 unhealthy ONLY for `google/gemini-2.5-pro`.
    //    Pause impact for Key 1 MUST evaluate per model: flash is taken over, pro is INTERRUPTED!
    sqlx::query(
        "INSERT INTO vendor_model_health(vendor_id, model_alias, status, http_status, consecutive_failures, unhealthy_until) \
         VALUES($1, 'google/gemini-2.5-pro', 'refused', 403, 1, now() + interval '1 hour')",
    )
    .bind(k2_id)
    .execute(&pool)
    .await
    .unwrap();

    let (st_imp, impact) = api_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{k1_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st_imp, StatusCode::OK, "{impact}");
    let taken: Vec<&str> = impact["data"]["taken_over_models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["model_id"].as_str())
        .collect();
    let interrupted: Vec<&str> = impact["data"]["interrupted_models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["model_id"].as_str())
        .collect();
    assert_eq!(taken, vec!["google/gemini-2.5-flash"], "{impact}");
    assert_eq!(interrupted, vec!["google/gemini-2.5-pro"], "{impact}");
    assert_eq!(impact["data"]["has_interruption"], true);

    // 2. Clear Key 2's health exclusion so preview shows ZERO interruption.
    //    Then concurrently pause Key 2 BEFORE Key 1 confirms pause with allow_interruption=false ->
    //    MUST fail closed with 409 `pause_impact_changed`!
    sqlx::query("DELETE FROM vendor_model_health WHERE vendor_id = $1")
        .bind(k2_id)
        .execute(&pool)
        .await
        .unwrap();
    let (st_imp2, impact2) = api_call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{k1_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st_imp2, StatusCode::OK, "{impact2}");
    assert_eq!(impact2["data"]["has_interruption"], false);

    // Sibling Key 2 gets paused concurrently first (zero interruption while Key 1 is still active).
    let (st_p2, _) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{k2_id}/pause"),
        Some(json!({
            "expected_revision": k2_rev,
            "allow_interruption": false,
            "confirmed_interrupted_models": []
        })),
    )
    .await;
    assert_eq!(st_p2, StatusCode::OK);

    // Now Key 1 attempts pause expecting zero interruption -> MUST fail closed with 409!
    let (st_p1_blocked, blocked_body) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{k1_id}/pause"),
        Some(json!({
            "expected_revision": k1_rev,
            "allow_interruption": false,
            "confirmed_interrupted_models": []
        })),
    )
    .await;
    assert_eq!(st_p1_blocked, StatusCode::CONFLICT, "{blocked_body}");
    assert_eq!(blocked_body["error"]["type"], "pause_impact_changed");
    assert_eq!(
        blocked_body["data"]["interrupted_models"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let k1_still_on = state
        .store
        .vendor_detail_json(k1_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(k1_still_on["enabled"], true);

    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn crash_recovery_unique_reservation_public_models_guard_and_retry_exhaustion(pool: PgPool) {
    let mock = MockUpstreamState::new();
    mock.set_models(|_| {
        (
            StatusCode::OK,
            r#"{"models":[{"name":"models/gemini-2.5-flash"}]}"#.into(),
        )
    });
    let (base, server) = spawn_mock_upstream(mock.clone()).await;

    let mut state = test_state(None, pool.clone());
    let cipher = Arc::new(crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap());
    state.vendor_cipher = Some(cipher.clone());
    state
        .preset_endpoint_overrides
        .insert("google".into(), base.clone());
    let app = router(state.clone());

    // 1. Crashed first-time `connect` (`vendor_id = NULL`, expired running lease, AEAD candidate persisted).
    let secret = "AIzaSyCrashRecoveryKey9999";
    let fp = cipher.credential_equality_token(
        niu_storage::VendorAccessScope::Commercial,
        None,
        &base,
        secret,
    );
    let job_id = Uuid::new_v4();
    let sealed = cipher
        .seal_connect_job_candidate(
            job_id,
            niu_storage::VendorAccessScope::Commercial,
            None,
            "google",
            &base,
            secret,
        )
        .unwrap();
    let begin = state
        .store
        .begin_preset_connect_job(niu_storage::ConnectBeginInput {
            job_id,
            preset_id: "google".into(),
            adapter: "gemini".into(),
            api_base: base.clone(),
            access_scope: niu_storage::VendorAccessScope::Commercial,
            personal_owner: None,
            provider_id_hint: None,
            request_scope_key: "commercial:shared:google".into(),
            idempotency_key: None,
            lease_owner: "crashed-worker".into(),
            lease_seconds: 60,
            candidate_ciphertext: sealed,
            candidate_hint: Some("•••• 9999".into()),
            candidate_fingerprint: fp.clone(),
        })
        .await
        .unwrap();
    assert!(matches!(
        begin,
        niu_storage::ConnectBeginOutcome::Started { .. }
    ));

    // Startup validation authenticates the pending connect candidate!
    crate::vendors::validate_saved_credentials(&state.store, Some(&cipher))
        .await
        .expect("startup validation must authenticate pending connect candidate");

    // Expire lease as if the process crashed, then recover via worker.
    sqlx::query(
        "UPDATE provider_credential_jobs SET lease_expires_at = now() - interval '5 minutes' WHERE id = $1",
    )
    .bind(job_id)
    .execute(&pool)
    .await
    .unwrap();
    let processed = crate::vendors::credential_lifecycle::process_due_credential_jobs(
        &state,
        "recovered-worker",
    )
    .await;
    assert_eq!(processed, 1);

    let (status, vendor_id, has_candidate, lease_gen): (String, Option<Uuid>, bool, i64) =
        sqlx::query_as(
            "SELECT status, vendor_id, candidate_ciphertext IS NOT NULL, lease_generation \
             FROM provider_credential_jobs WHERE id = $1",
        )
        .bind(job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "succeeded");
    assert!(vendor_id.is_some());
    assert!(!has_candidate);
    assert_eq!(lease_gen, 2);

    // 2. Retry exhaustion on replace keeps live key active, clears next_check_at, and uses factual copy.
    let vendor_id = vendor_id.unwrap();
    let detail = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    let rev = detail["revision"].as_i64().unwrap();
    mock.set_models(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":"overloaded"}"#.into(),
        )
    });
    let (st_rep, rep_body) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyTransientReplace8888",
            "expected_revision": rev
        })),
    )
    .await;
    assert_eq!(st_rep, StatusCode::ACCEPTED, "{rep_body}");
    let rep_job_id: Uuid = rep_body["job_id"].as_str().unwrap().parse().unwrap();

    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET attempt_count = $2, next_attempt_at = now() - interval '1 minute' \
         WHERE id = $1",
    )
    .bind(rep_job_id)
    .bind(niu_storage::MAX_CREDENTIAL_JOB_ATTEMPTS)
    .execute(&pool)
    .await
    .unwrap();
    let _ =
        crate::vendors::credential_lifecycle::process_due_credential_jobs(&state, "exhaust-worker")
            .await;

    let (job_status, err_code, err_msg, has_ct): (String, Option<String>, Option<String>, bool) =
        sqlx::query_as(
            "SELECT status, last_error_code, last_error, candidate_ciphertext IS NOT NULL \
             FROM provider_credential_jobs WHERE id = $1",
        )
        .bind(rep_job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(job_status, "failed");
    assert_eq!(
        err_code.as_deref(),
        Some(niu_storage::RETRY_EXHAUSTED_ERROR_CODE)
    );
    let err_msg = err_msg.unwrap_or_default();
    assert!(
        !err_msg.contains("Check upstream availability"),
        "{err_msg}"
    );
    assert!(!err_msg.contains("submit the key again"), "{err_msg}");
    assert!(err_msg.contains("current key remains active"), "{err_msg}");
    assert!(!has_ct);

    // 3. Custom endpoint with public /models fails closed and never overwrites live custom key.
    mock.set_models(|_| (StatusCode::OK, r#"{"data":[{"id":"public-model"}]}"#.into()));
    let (st_cust, cust_created) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(json!({
            "name": "Custom Public Catalog",
            "adapter": "openai",
            "api_base": base,
            "api_key": "sk-custom-original-1111"
        })),
    )
    .await;
    assert_eq!(st_cust, StatusCode::CREATED, "{cust_created}");
    let cust_id: Uuid = cust_created["data"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let cust_rev = cust_created["data"]["revision"].as_i64().unwrap();

    let (st_cust_rep, cust_rep_body) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{cust_id}/replace"),
        Some(json!({
            "api_key": "sk-custom-unverified-2222",
            "expected_revision": cust_rev
        })),
    )
    .await;
    assert_eq!(st_cust_rep, StatusCode::ACCEPTED, "{cust_rep_body}");
    let cust_after = state
        .store
        .vendor_detail_json(cust_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cust_after["credential_hint"], "•••• 1111");
    assert_eq!(cust_after["revision"], cust_rev);

    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn execution_probe_intent_prevents_blind_resend_caps_budget_and_tracks_video_honestly(
    pool: PgPool,
) {
    let mock = MockUpstreamState::new();
    let (base, server) = spawn_mock_upstream(mock.clone()).await;
    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap(),
    ));
    state
        .preset_endpoint_overrides
        .insert("google".to_owned(), base.clone());
    let app = router(state.clone());

    mock.set_models(|_| {
        (
            StatusCode::OK,
            r#"{"models":[{"name":"models/gemini-3.8-flash"},{"name":"models/veo-3-video"}]}"#
                .into(),
        )
    });

    // Connect initial Google key.
    let (st_c, created) = api_call(
        &app,
        Method::POST,
        "/api/v1/admin/providers/presets/google/keys",
        Some(json!({ "api_key": "AIzaSyProbeBaseKey1111" })),
    )
    .await;
    assert_eq!(st_c, StatusCode::CREATED, "{created}");
    let vendor_id: Uuid = created["data"]["id"].as_str().unwrap().parse().unwrap();
    let provider_id: Uuid = created["provider_id"].as_str().unwrap().parse().unwrap();
    let rev1 = created["data"]["revision"].as_i64().unwrap();

    // Attach 1 executable text model + 1 video-only model.
    attach_active_commercial_model(
        &state,
        &pool,
        provider_id,
        vendor_id,
        "google/gemini-3.8-flash",
        "gemini-3.8-flash",
    )
    .await;
    // Attach video-only model (must NEVER be marked execution-verified!).
    sqlx::query(
        "INSERT INTO vendor_models(alias, vendor_id, upstream_model, public_catalog, enabled, capabilities) \
         VALUES('google/veo-3-video', $1, 'veo-3-video', true, true, '{\"video_schema\":{}}'::jsonb)",
    )
    .bind(vendor_id)
    .execute(&pool)
    .await
    .unwrap();
    let video_rev = state
        .store
        .publish_provider_offer(
            provider_id,
            &niu_storage::ProviderOfferInput {
                model_alias: "google/veo-3-video".into(),
                currency: "USD".into(),
                prompt_rate: "0".into(),
                completion_rate: "0".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let video_offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='google/veo-3-video'",
    )
    .bind(provider_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    state
        .store
        .enable_authorized_provider_offer(
            provider_id,
            video_offer,
            video_rev,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // 1. Uncertain execution (HTTP 504 Gateway Timeout after sending) ->
    //    MUST commit `'may_have_executed'`, keep old key active, record internal
    //    uncertain reserve, AND refuse blind resend on lease recovery!
    mock.set_gemini_gen(|_, _| {
        (
            StatusCode::GATEWAY_TIMEOUT,
            r#"{"error":{"message":"upstream gateway timeout"}}"#.into(),
        )
    });
    let (st_u, body_u) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyUncertainKey2222",
            "expected_revision": rev1
        })),
    )
    .await;
    assert_eq!(st_u, StatusCode::ACCEPTED, "{body_u}");
    assert_eq!(body_u["outcome"], "verification_uncertain", "{body_u}");
    assert_eq!(
        body_u["error"]["type"],
        niu_storage::UNCERTAIN_PROBE_ERROR_CODE
    );
    let uncertain_job_id: Uuid = body_u["job_id"].as_str().unwrap().parse().unwrap();
    assert_eq!(mock.gemini_gen_calls.lock().unwrap().len(), 1);

    // Live key MUST be unchanged, last_used_at MUST remain null (probes are NOT business traffic!).
    let v_after_u = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v_after_u["credential_hint"], "•••• 1111");
    assert_eq!(v_after_u["revision"], rev1);
    assert!(v_after_u["last_used_at"].is_null(), "{v_after_u}");

    // Durable probe row is `'may_have_executed'` with internal reserved cost > 0.
    let (p_state, p_attempts, p_reserved): (String, i32, i64) = sqlx::query_as(
        "SELECT execution_state, dispatch_attempts, reserved_cost_nanos \
         FROM provider_credential_job_probes \
         WHERE job_id = $1 AND model_alias = 'google/gemini-3.8-flash'",
    )
    .bind(uncertain_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(p_state, "may_have_executed");
    assert_eq!(p_attempts, 1);
    assert!(p_reserved > 0);

    let expense = state
        .store
        .provider_verification_expense_summary(vendor_id)
        .await
        .unwrap();
    assert_eq!(
        expense["by_currency"][0]["uncertain_probes"], 1,
        "{expense}"
    );
    assert!(
        expense["by_currency"][0]["uncertain_reserved_cost_nanos"]
            .as_i64()
            .unwrap()
            > 0,
        "{expense}"
    );

    // Simulate expired lease reclaim on the uncertain job -> recovery MUST reconcile
    // `'may_have_executed'` BEFORE touching upstream: 0 additional execute calls, 0 swap!
    let dummy_ct = state
        .vendor_cipher
        .as_deref()
        .unwrap()
        .seal_job_candidate(uncertain_job_id, vendor_id, rev1, "AIzaSyUncertainKey2222")
        .unwrap();
    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET status = 'running', candidate_ciphertext = $2, \
             lease_expires_at = now() - interval '2 minutes', finished_at = NULL \
         WHERE id = $1",
    )
    .bind(uncertain_job_id)
    .bind(&dummy_ct)
    .execute(&pool)
    .await
    .unwrap();
    let claimed =
        crate::vendors::credential_lifecycle::process_due_credential_jobs(&state, "reconcile-w1")
            .await;
    assert_eq!(claimed, 1);
    assert_eq!(
        mock.gemini_gen_calls.lock().unwrap().len(),
        1,
        "uncertain probe MUST NEVER be blindly resent on recovery"
    );
    let v_after_rec = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v_after_rec["credential_hint"], "•••• 1111");
    assert_eq!(v_after_rec["revision"], rev1);

    // 1b. Post-send HTTP 503 (any 5xx) on a billable probe MUST ALSO stay
    //     `'may_have_executed'` and NEVER be auto-retried as confirmed-not-executed!
    mock.set_gemini_gen(|_, _| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":{"message":"upstream temporarily unavailable"}}"#.into(),
        )
    });
    let calls_before_503 = mock.gemini_gen_calls.lock().unwrap().len();
    let (st_503_u, body_503_u) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyUncertain503Key2223",
            "expected_revision": rev1
        })),
    )
    .await;
    assert_eq!(st_503_u, StatusCode::ACCEPTED, "{body_503_u}");
    assert_eq!(
        body_503_u["outcome"], "verification_uncertain",
        "{body_503_u}"
    );
    assert_eq!(
        body_503_u["error"]["type"],
        niu_storage::UNCERTAIN_PROBE_ERROR_CODE
    );
    let uncertain_503_job_id: Uuid = body_503_u["job_id"].as_str().unwrap().parse().unwrap();
    let p_503_state: String = sqlx::query_scalar(
        "SELECT execution_state FROM provider_credential_job_probes \
         WHERE job_id = $1 AND model_alias = 'google/gemini-3.8-flash'",
    )
    .bind(uncertain_503_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(p_503_state, "may_have_executed");
    assert_eq!(
        mock.gemini_gen_calls.lock().unwrap().len(),
        calls_before_503 + 1
    );

    // 2. Confirmed pre-execution transient failure (HTTP 429 rate limit) -> marks
    //    `'confirmed_not_executed'` (`settled_cost_nanos = 0`) and DOES retry
    //    safely in background when upstream recovers, recording real token
    //    cost AND recording video-only model strictly as `'catalog_only_unprobed'`!
    mock.set_gemini_gen(|_, _| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":{"message":"rate limit exceeded, please retry"}}"#.into(),
        )
    });
    let (st_429, body_429) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyRecoverableKey3333",
            "expected_revision": rev1
        })),
    )
    .await;
    assert_eq!(st_429, StatusCode::ACCEPTED, "{body_429}");
    assert_eq!(body_429["outcome"], "pending_verification", "{body_429}");
    let rec_job_id: Uuid = body_429["job_id"].as_str().unwrap().parse().unwrap();
    let (state_429, settled_429): (String, i64) = sqlx::query_as(
        "SELECT execution_state, settled_cost_nanos \
         FROM provider_credential_job_probes \
         WHERE job_id = $1 AND model_alias = 'google/gemini-3.8-flash'",
    )
    .bind(rec_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state_429, "confirmed_not_executed");
    assert_eq!(settled_429, 0);

    // Now upstream succeeds with real usageMetadata!
    mock.set_gemini_gen(|_, _| {
        (
            StatusCode::OK,
            r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":3}}"#.into(),
        )
    });
    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET next_attempt_at = now() - interval '10 seconds' \
         WHERE id = $1",
    )
    .bind(rec_job_id)
    .execute(&pool)
    .await
    .unwrap();
    let recovered =
        crate::vendors::credential_lifecycle::process_due_credential_jobs(&state, "recover-w2")
            .await;
    assert_eq!(recovered, 1);

    let v_after_swap = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v_after_swap["credential_hint"], "•••• 3333");
    assert_eq!(v_after_swap["revision"], rev1 + 1);

    // Verify executable model is `'confirmed_verified'` with real tokens & settled cost,
    // AND video-only model is strictly `'catalog_only_unprobed'` (NEVER in execution_verified_models!).
    let (txt_state, txt_pt, txt_ct, txt_cost): (String, i64, i64, i64) = sqlx::query_as(
        "SELECT execution_state, prompt_tokens, completion_tokens, settled_cost_nanos \
         FROM provider_credential_job_probes \
         WHERE job_id = $1 AND model_alias = 'google/gemini-3.8-flash'",
    )
    .bind(rec_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(txt_state, "confirmed_verified");
    assert_eq!(txt_pt, 12);
    assert_eq!(txt_ct, 3);
    assert!(txt_cost > 0);

    let (vid_state, vid_kind, vid_dispatches): (String, String, i32) = sqlx::query_as(
        "SELECT execution_state, probe_kind, dispatch_attempts \
         FROM provider_credential_job_probes \
         WHERE job_id = $1 AND model_alias = 'google/veo-3-video'",
    )
    .bind(rec_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(vid_state, "catalog_only_unprobed");
    assert_eq!(vid_kind, "catalog_only");
    assert_eq!(vid_dispatches, 0);

    let job_detail: Value =
        sqlx::query_scalar("SELECT detail FROM provider_credential_jobs WHERE id = $1")
            .bind(rec_job_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        job_detail["execution_verified_models"],
        json!(["gemini-3.8-flash"]),
        "{job_detail}"
    );
    assert_eq!(
        job_detail["catalog_only_unprobed_models"],
        json!(["veo-3-video"]),
        "{job_detail}"
    );

    // 3. Multi-batch (>20 active models) MUST NOT fail at item #21: preserves verified
    //    progress & encrypted candidate across batches and completes automatically!
    let mut catalog_entries = vec![
        json!({"name": "models/gemini-3.8-flash"}),
        json!({"name": "models/veo-3-video"}),
    ];
    for idx in 1..=21 {
        let model_name = format!("gemini-batch-{idx:02}");
        let alias = format!("google/{model_name}");
        catalog_entries.push(json!({"name": format!("models/{model_name}")}));
        attach_active_commercial_model(&state, &pool, provider_id, vendor_id, &alias, &model_name)
            .await;
    }
    let big_catalog = json!({"models": catalog_entries}).to_string();
    mock.set_models(move |_| (StatusCode::OK, big_catalog.clone()));

    let rev2 = rev1 + 1;
    let (st_mb, body_mb) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyMultiBatchKey5555",
            "expected_revision": rev2
        })),
    )
    .await;
    assert_eq!(st_mb, StatusCode::ACCEPTED, "{body_mb}");
    assert_eq!(body_mb["outcome"], "pending_verification", "{body_mb}");
    let mb_job_id: Uuid = body_mb["job_id"].as_str().unwrap().parse().unwrap();

    // After batch 1 (20 models verified), job is `'queued'` (NOT failed!) with candidate preserved!
    let (mb_status, mb_has_ct, mb_verified_count): (String, bool, i64) = sqlx::query_as(
        "SELECT j.status, j.candidate_ciphertext IS NOT NULL, \
                (SELECT COUNT(*) FROM provider_credential_job_probes p \
                 WHERE p.job_id = j.id AND p.execution_state = 'confirmed_verified') \
         FROM provider_credential_jobs j WHERE j.id = $1",
    )
    .bind(mb_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mb_status, "queued");
    assert!(
        mb_has_ct,
        "encrypted candidate must be preserved across batches"
    );
    assert_eq!(mb_verified_count, 20);

    // Run batch 2 via background worker -> verifies remaining 2 executable models & swaps atomically!
    sqlx::query(
        "UPDATE provider_credential_jobs \
         SET next_attempt_at = now() - interval '10 seconds' \
         WHERE id = $1",
    )
    .bind(mb_job_id)
    .execute(&pool)
    .await
    .unwrap();
    let mb_claimed =
        crate::vendors::credential_lifecycle::process_due_credential_jobs(&state, "batch-w2").await;
    assert_eq!(mb_claimed, 1);
    let v_after_mb = state
        .store
        .vendor_detail_json(vendor_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v_after_mb["credential_hint"], "•••• 5555");
    assert_eq!(v_after_mb["revision"], rev2 + 1);

    // 4. Per-job currency spend cap stops BEFORE sending an excessively expensive probe!
    let (flash_offer_id, flash_current_rev): (Uuid, Uuid) = sqlx::query_as(
        "SELECT id, current_revision FROM provider_offers WHERE provider_id=$1 AND model_alias='google/gemini-3.8-flash'",
    )
    .bind(provider_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let flash_offer_rev = state
        .store
        .publish_provider_offer(
            provider_id,
            &niu_storage::ProviderOfferInput {
                model_alias: "google/gemini-3.8-flash".into(),
                currency: "USD".into(),
                prompt_rate: "8000000000000".into(), // 8,000 USD / 1M tokens -> 64 tokens = 0.512 USD > 0.25 USD cap!
                completion_rate: "8000000000000".into(),
                expected_revision: Some(flash_current_rev),
            },
        )
        .await
        .unwrap();
    state
        .store
        .enable_authorized_provider_offer(
            provider_id,
            flash_offer_id,
            flash_offer_rev,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let count_before_cap = mock.gemini_gen_calls.lock().unwrap().len();
    let (st_cap, body_cap) = api_call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/replace"),
        Some(json!({
            "api_key": "AIzaSyOverBudgetKey6666",
            "expected_revision": rev2 + 1
        })),
    )
    .await;
    assert_eq!(st_cap, StatusCode::ACCEPTED, "{body_cap}");
    assert_eq!(body_cap["outcome"], "verification_uncertain", "{body_cap}");
    assert_eq!(
        body_cap["error"]["type"],
        niu_storage::BUDGET_EXCEEDED_ERROR_CODE
    );
    assert_eq!(
        mock.gemini_gen_calls.lock().unwrap().len(),
        count_before_cap,
        "budget-exceeded probe MUST NOT be dispatched to upstream"
    );

    server.abort();
}
