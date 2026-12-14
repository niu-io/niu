use super::*;
use axum::{
    extract::State as AxumState,
    http::{HeaderMap, Method, StatusCode},
    response::IntoResponse,
    routing::get,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const ADMIN: &str = "niu-test-admin-token-that-is-long-1234";
const MASTER: &str = "vendor-test-master-secret-at-least-32-characters";

type DiscoveryHandlerFn =
    Arc<Mutex<Box<dyn Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync>>>;

#[derive(Clone)]
struct DiscoveryMock {
    calls: Arc<AtomicUsize>,
    handler: DiscoveryHandlerFn,
}

impl DiscoveryMock {
    fn new(
        f: impl Fn(&HeaderMap) -> (StatusCode, String) + Send + Sync + 'static,
    ) -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            handler: Arc::new(Mutex::new(Box::new(f))),
        }
    }

    async fn spawn(self) -> (String, Self) {
        let state = self.clone();
        let app = Router::new()
            .route(
                "/v1/models",
                get(|AxumState(s): AxumState<DiscoveryMock>, headers: HeaderMap| async move {
                    s.calls.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = (s.handler.lock().unwrap())(&headers);
                    (status, [("content-type", "application/json")], body).into_response()
                }),
            )
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}/v1"), self)
    }
}

fn setup_resale_state(pool: &PgPool) -> (AppState, Router) {
    let config: AppConfig = toml::from_str("").expect("valid empty test config");
    let admin_tokens =
        TokenSet::parse("NIU_ADMIN_TOKENS", ADMIN.into()).expect("valid test admin token");
    let mut state = AppState::new(
        config,
        niu_storage::Store::from_pool(pool.clone()),
        admin_tokens,
        HashMap::new(),
    );
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(MASTER).unwrap(),
    ));
    let app = router(state.clone());
    (state, app)
}

async fn call_json(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {ADMIN}"));
    let body = if let Some(payload) = body {
        req = req.header("content-type", "application/json");
        axum::body::Body::from(payload.to_string())
    } else {
        axum::body::Body::empty()
    };
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn discovery_receipts_separate_empty_timeout_451_and_multikey_mixed_l1(pool: PgPool) {
    let (state, app) = setup_resale_state(&pool);

    // 0. Before any keys are configured: admin /api/v1/models reports no_configured_sources.
    let (st, models_empty) = call_json(&app, Method::GET, "/api/v1/models", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(models_empty["catalog_state"], "no_configured_sources");

    // Local upstream returning distinct outcomes per API key.
    let (api_base, mock) = DiscoveryMock::new(|headers| {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        match auth {
            "Bearer sk-empty-key-1111" => (StatusCode::OK, r#"{"data":[]}"#.to_owned()),
            "Bearer sk-rejected-key-2222" => (
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"message":"invalid key"}}"#.to_owned(),
            ),
            "Bearer sk-timeout-key-3333" => (
                StatusCode::GATEWAY_TIMEOUT,
                r#"{"error":{"message":"gateway timeout"}}"#.to_owned(),
            ),
            "Bearer sk-region-key-4444" => (
                StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS,
                r#"{"error":{"message":"unavailable for legal reasons"}}"#.to_owned(),
            ),
            "Bearer sk-unsupported-key-5555" => (
                StatusCode::NOT_FOUND,
                r#"{"error":{"message":"not found"}}"#.to_owned(),
            ),
            _ => (StatusCode::OK, r#"{"data":[{"id":"demo-chat-1"}]}"#.to_owned()),
        }
    })
    .spawn()
    .await;

    // 1. Multi-key mixed provider (L1 134–135): Key 1 empty, Key 2 401 rejected.
    let (st, prov) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(json!({ "name": "Mixed MultiKey Provider" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prov}");
    let prov_id = prov["data"]["id"].as_str().unwrap().to_owned();
    let prov_slug = prov["data"]["slug"].as_str().unwrap().to_owned();

    let (st, k1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(json!({
            "supplier_id": prov_id,
            "name": "Key Empty",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-empty-key-1111"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let k1_id = k1["data"]["id"].as_str().unwrap().to_owned();

    let (st, k2) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(json!({
            "supplier_id": prov_id,
            "name": "Key Rejected",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-rejected-key-2222"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let k2_id = k2["data"]["id"].as_str().unwrap().to_owned();

    // Mark Key 2 verified beforehand so we can prove a listing 401 does NOT revoke/invalidate it.
    sqlx::query("UPDATE vendors SET verification_status = 'verified' WHERE id = $1::uuid")
        .bind(&k2_id)
        .execute(&pool)
        .await
        .unwrap();

    // Before reconciliation runs: GET /api/v1/admin/providers has ZERO upstream side effects.
    let calls_before_get = mock.calls.load(Ordering::SeqCst);
    let (st, _) = call_json(&app, Method::GET, "/api/v1/admin/providers", None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call_json(&app, Method::GET, "/api/v1/admin/models", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        mock.calls.load(Ordering::SeqCst),
        calls_before_get,
        "GET routes must never trigger upstream discovery side effects"
    );

    // Run deterministic background reconciliation once.
    let claimed = crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    assert_eq!(claimed, 2);

    // Inspect provider discovery summary (L1 invariants).
    let (st, list_body) = call_json(&app, Method::GET, "/api/v1/admin/providers", None).await;
    assert_eq!(st, StatusCode::OK);
    let mixed = list_body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some(prov_id.as_str()))
        .unwrap();
    let disc = &mixed["discovery"];
    assert_eq!(disc["status"], "auth_failed");
    assert_eq!(disc["credential_status"], "mixed");
    assert_eq!(disc["active_keys"], 2);
    assert_eq!(disc["rejected_keys"], 1);
    assert_eq!(disc["empty_keys"], 1);
    // Incomplete coverage across keys MUST NOT collapse to 0 or splice timestamps across keys.
    assert!(disc["discovered_models"].is_null());
    assert!(disc["last_attempt_at"].is_null());
    assert!(disc["next_check_at"].is_null());
    let receipts = disc["receipts"].as_array().unwrap();
    assert_eq!(receipts.len(), 2);
    let r1 = receipts.iter().find(|r| r["vendor_id"] == k1_id).unwrap();
    let r2 = receipts.iter().find(|r| r["vendor_id"] == k2_id).unwrap();
    assert_eq!(r1["status"], "succeeded_empty");
    assert_eq!(r1["discovered_count"], 0);
    assert!(r1["last_attempt_at"].is_string());
    assert!(r1["next_check_at"].is_string());
    assert_eq!(r2["status"], "credential_rejected");
    assert!(r2["discovered_count"].is_null());
    assert!(r2["last_attempt_at"].is_string());
    assert!(r2["next_check_at"].is_string());
    // Listing 401 must NOT overwrite vendors.verification_status to 'failed'.
    assert_eq!(r2["verification_status"], "verified");

    // Global /api/v1/admin/models exposes configured_sources & providers status cleanly (.56).
    let (st, admin_models) = call_json(&app, Method::GET, "/api/v1/admin/models", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(admin_models["configured_sources"]["configured_keys"], 2);
    assert_eq!(admin_models["configured_sources"]["active_keys"], 2);
    assert_eq!(admin_models["configured_sources"]["affected_keys"], 1);
    let scoped_url = format!("/api/v1/admin/models?provider={prov_slug}");
    let (st, scoped_models) = call_json(&app, Method::GET, &scoped_url, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(scoped_models["provider"]["slug"], prov_slug);
    assert_eq!(scoped_models["provider"]["discovery"]["active_keys"], 2);
    assert_eq!(scoped_models["provider"]["discovery"]["rejected_keys"], 1);

    // Pause Key 2 -> stops new work, clears next_check_at, preserves historical 401 receipt,
    // and removes Key 2 from provider active/affected failure counts (.57 / M1 140–141).
    let (st, pause_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{k2_id}/pause"),
        Some(json!({ "expected_revision": 1, "allow_interruption": true })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "pause Key 2: {pause_resp}");

    let (st, after_pause_list) = call_json(&app, Method::GET, "/api/v1/admin/providers", None).await;
    assert_eq!(st, StatusCode::OK);
    let mixed_after_pause = after_pause_list["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some(prov_id.as_str()))
        .unwrap();
    let disc_paused = &mixed_after_pause["discovery"];
    assert_eq!(disc_paused["active_keys"], 1, "{disc_paused}");
    assert_eq!(disc_paused["affected_keys"], 0, "{disc_paused}");
    assert_eq!(disc_paused["rejected_keys"], 0, "{disc_paused}");
    assert_eq!(disc_paused["status"], "empty", "{disc_paused}");
    let r2_paused = disc_paused["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["vendor_id"] == k2_id)
        .unwrap();
    assert_eq!(r2_paused["enabled"], false);
    assert_eq!(
        r2_paused["status"], "credential_rejected",
        "historical lookup outcome must be preserved when paused"
    );
    assert!(
        r2_paused["last_attempt_at"].is_string(),
        "historical lookup timestamp must be preserved when paused"
    );
    assert!(
        r2_paused["next_check_at"].is_null(),
        "paused key must NEVER promise a scheduled retry: {r2_paused}"
    );
    let calls_before_paused_reconcile = mock.calls.load(Ordering::SeqCst);
    let claimed_paused =
        crate::vendors::discovery::reconcile_due_once(&state, "paused-worker").await;
    assert_eq!(claimed_paused, 0);
    assert_eq!(
        mock.calls.load(Ordering::SeqCst),
        calls_before_paused_reconcile,
        "paused key must never trigger new upstream discovery calls"
    );

    // Unknown provider slug returns 404.
    let (st, _) = call_json(&app, Method::GET, "/api/v1/admin/models?provider=does-not-exist", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // 2. Single-key timeout (504), region restriction (451), and unsupported (404).
    for (pname, key, expected_status, expect_next_check, expected_http) in [
        ("Timeout Provider", "sk-timeout-key-3333", "timeout", true, Some(504)),
        ("Region Provider", "sk-region-key-4444", "region_restricted", true, Some(451)),
        ("Unsupported Provider", "sk-unsupported-key-5555", "unsupported", false, Some(404)),
    ] {
        let (st, p) = call_json(
            &app,
            Method::POST,
            "/api/v1/admin/providers",
            Some(json!({ "name": pname })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{p}");
        let pid = p["data"]["id"].as_str().unwrap().to_owned();
        let (st, _) = call_json(
            &app,
            Method::POST,
            "/api/v1/admin/providers/connections",
            Some(json!({
                "supplier_id": pid,
                "name": pname,
                "adapter": "openai",
                "api_base": api_base,
                "api_key": key
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let claimed = crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
        assert_eq!(claimed, 1);

        let (st, list_body) = call_json(&app, Method::GET, "/api/v1/admin/providers", None).await;
        assert_eq!(st, StatusCode::OK);
        let item = list_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"].as_str() == Some(pid.as_str()))
            .unwrap();
        let d = &item["discovery"];
        assert_eq!(d["status"], expected_status, "{pname}: {d}");
        assert!(d["discovered_models"].is_null(), "{pname} must never count as 0");
        assert_eq!(d["has_confirmed_receipt"], false);
        assert_eq!(d["next_check_at"].is_string(), expect_next_check, "{pname}: {d}");
        assert_eq!(
            d["http_status"].as_i64(),
            expected_http,
            "{pname}: {d}"
        );
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn discovery_stale_write_guards_and_current_version_execution_evidence(pool: PgPool) {
    let (state, app) = setup_resale_state(&pool);
    let (api_base, _mock) = DiscoveryMock::new(|_| {
        (
            StatusCode::OK,
            r#"{"data":[{"id":"demo-model-v1","name":"Demo Model v1"}]}"#.to_owned(),
        )
    })
    .spawn()
    .await;

    let (st, prov) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        Some(json!({ "name": "Guarded Provider" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prov}");
    let prov_id: Uuid = prov["data"]["id"].as_str().unwrap().parse().unwrap();
    let prov_slug = prov["data"]["slug"].as_str().unwrap().to_owned();

    let (st, k1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(json!({
            "supplier_id": prov_id,
            "name": "Key 1",
            "adapter": "openai",
            "api_base": api_base,
            "api_key": "sk-guard-key-1111"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let v1_id: Uuid = k1["data"]["id"].as_str().unwrap().parse().unwrap();

    // Claim discovery at rev 1, then rotate credential_effective_revision to 2 -> stale write MUST fail.
    let claims = state
        .store
        .claim_due_vendor_discovery("stale-worker", 60, 8)
        .await
        .unwrap();
    assert_eq!(claims.len(), 1);
    let claim = &claims[0];
    assert_eq!(claim.vendor_id, v1_id);
    assert_eq!(claim.credential_version, 1);

    sqlx::query(
        "UPDATE vendors SET credential_effective_revision = 2, credential_rotated_at = statement_timestamp() WHERE id = $1",
    )
    .bind(v1_id)
    .execute(&pool)
    .await
    .unwrap();

    let stale_ok = state
        .store
        .record_vendor_discovery_success(
            claim.vendor_id,
            claim.generation,
            claim.credential_version,
            "instance_reported",
            &[niu_storage::DiscoveredCatalogModel {
                upstream_model: "demo-model-v1".to_owned(),
                canonical_model_id: "demo-model-v1".to_owned(),
                display_name: Some("Demo Model v1".to_owned()),
                catalog_metadata: json!({}),
                initial_unpriced_stage: niu_storage::ModelReadinessStage::CheckingPricing,
                initial_unpriced_error_code: Some("missing_procurement_basis".to_owned()),
            }],
            Some(3600),
        )
        .await
        .unwrap();
    assert!(
        !stale_ok,
        "stale discovery completion from rev 1 must be rejected after rotation to rev 2"
    );

    // Enqueue fresh discovery for rev 2 and reconcile -> succeeds cleanly for rev 2!
    assert!(state.store.enqueue_vendor_discovery(v1_id).await.unwrap());
    let claimed = crate::vendors::discovery::reconcile_due_once(&state, "rev2-worker").await;
    assert_eq!(claimed, 1);

    // Create a route + active offer + retail price WITHOUT execution evidence -> MUST stay `verifying`, NOT `ready`.
    let (st, _) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{v1_id}/models"),
        Some(json!({
            "alias": "demo-model-v1",
            "upstream_model": "demo-model-v1",
            "public_catalog": true,
            "enabled": true,
            "capabilities": { "catalog": { "name": "Demo Model v1" } }
        })),
    )
    .await;
    assert!(st.is_success(), "upsert route status={st}");

    // Seed an active offer authorization + retail price head directly to isolate execution-evidence check.
    let offer_id = Uuid::new_v4();
    let offer_rev_id = Uuid::new_v4();
    let auth_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO provider_offers (id, provider_id, model_alias, vendor_id, active)
        VALUES ($1, $2, 'demo-model-v1', $3, false)
        "#,
    )
    .bind(offer_id)
    .bind(prov_id)
    .bind(v1_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO provider_offer_revisions (id, offer_id, currency, prompt_rate, completion_rate, rate_kind)
        VALUES ($1, $2, 'USD', 1000, 2000, 'text')
        "#,
    )
    .bind(offer_rev_id)
    .bind(offer_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_offers SET current_revision = $2 WHERE id = $1")
        .bind(offer_id)
        .bind(offer_rev_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        r#"
        INSERT INTO provider_offer_authorizations (id, provider_id, offer_id, rate_revision, actor_kind)
        VALUES ($1, $2, $3, $4, 'installation')
        "#,
    )
    .bind(auth_id)
    .bind(prov_id)
    .bind(offer_id)
    .bind(offer_rev_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_offers SET current_authorization = $2 WHERE id = $1")
        .bind(offer_id)
        .bind(auth_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE provider_offers SET active = true WHERE id = $1")
        .bind(offer_id)
        .execute(&pool)
        .await
        .unwrap();
    let retail_head_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO platform_retail_price_heads (id, model_alias, currency, rate_kind, dimensions, meter, version)
        VALUES ($1, 'demo-model-v1', 'USD', 'text', '{}'::jsonb, '', 0)
        "#,
    )
    .bind(retail_head_id)
    .execute(&pool)
    .await
    .unwrap();

    // Without execution evidence on rev 2, model MUST NOT report ready!
    let (st, before_exec) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/models?provider={prov_slug}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(before_exec["summary"]["ready"], 0, "{before_exec}");
    assert_eq!(before_exec["data"][0]["stage"], "verifying", "{before_exec}");
    assert_eq!(before_exec["data"][0]["ready_on_scope"], false);

    // Record real current-version execution evidence for rev 2 -> now becomes `ready`!
    state
        .store
        .upsert_vendor_model_readiness_stage(
            v1_id,
            prov_id,
            "demo-model-v1",
            "demo-model-v1",
            Some("demo-model-v1"),
            Some("Demo Model v1"),
            niu_storage::ModelReadinessStage::Ready,
            2,
            Some("demo-model-v1-202612"),
            None,
            None,
            Some(json!({ "stage": "verifying", "outcome": "verified" })),
        )
        .await
        .unwrap();

    let (st, after_exec) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/models?provider={prov_slug}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(after_exec["summary"]["ready"], 1, "{after_exec}");
    assert_eq!(after_exec["data"][0]["stage"], "ready", "{after_exec}");
    assert_eq!(after_exec["data"][0]["ready_on_scope"], true);
    assert_eq!(
        after_exec["data"][0]["sources"][0]["observed_model_version"],
        "demo-model-v1-202612"
    );

    // Rotate again to rev 3 -> MUST NOT borrow rev 2's `last_verified_at` or `Ready` status!
    sqlx::query(
        "UPDATE vendors SET credential_effective_revision = 3, credential_rotated_at = statement_timestamp() + interval '1 second' WHERE id = $1",
    )
    .bind(v1_id)
    .execute(&pool)
    .await
    .unwrap();
    let (st, after_rotate) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/models?provider={prov_slug}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        after_rotate["summary"]["ready"], 0,
        "rev 3 must not borrow rev 2 execution verification: {after_rotate}"
    );
    assert!(
        after_rotate["data"][0]["sources"][0]["last_verified_at"].is_null(),
        "rev 3 must not inherit rev 2 last_verified_at: {after_rotate}"
    );
}
