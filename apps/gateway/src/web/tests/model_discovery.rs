use super::*;
use axum::{
    extract::State as AxumState,
    http::{HeaderMap, Method, StatusCode},
    response::IntoResponse,
    routing::get,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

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
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());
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
    state
        .store
        .publish_retail_standard(
            niu_storage::RetailStandardPublication {
                model_alias: "demo-model-v1".into(),
                currency: "USD".into(),
                schedule: niu_storage::RetailSchedule::Text(niu_storage::TextRetailSchedule {
                    prompt_rate: "100000000".into(),
                    completion_rate: "200000000".into(),
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: Vec::new(),
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "test".into(),
            },
            niu_storage::OperatorAuditActor::Installation,
        )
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

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn custom_connect_terms_waiver_dual_source_takeover_and_restart_end_to_end(pool: PgPool) {
    use axum::routing::post;
    use std::sync::atomic::AtomicUsize;

    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // Seed two isolated workspaces (Org/Workspace 1 and Org/Workspace 2) + workspace API keys
    // so we verify strict R1/V1 two-workspace isolation (never globally free!).
    let (st, org1_resp) = call_json(
        &app,
        Method::POST,
        "/api/v1/organizations",
        Some(json!({ "name": "Alpha Studio" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{org1_resp}");
    let org1_id: Uuid = org1_resp["id"].as_str().unwrap().parse().unwrap();
    let (st, ws1_resp) = call_json(
        &app,
        Method::POST,
        "/api/v1/workspaces",
        Some(json!({ "organization_id": org1_id, "name": "Alpha Workspace" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws1_resp}");
    let ws1_id: Uuid = ws1_resp["id"].as_str().unwrap().parse().unwrap();
    let (st, key1_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{ws1_id}/keys"),
        Some(json!({ "name": "Alpha Key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{key1_resp}");
    let ws1_api_key = key1_resp["token"].as_str().unwrap().to_owned();

    let (st, org2_resp) = call_json(
        &app,
        Method::POST,
        "/api/v1/organizations",
        Some(json!({ "name": "Beta Studio" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{org2_resp}");
    let org2_id: Uuid = org2_resp["id"].as_str().unwrap().parse().unwrap();
    let (st, ws2_resp) = call_json(
        &app,
        Method::POST,
        "/api/v1/workspaces",
        Some(json!({ "organization_id": org2_id, "name": "Beta Workspace" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws2_resp}");
    let ws2_id: Uuid = ws2_resp["id"].as_str().unwrap().parse().unwrap();
    let (st, key2_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{ws2_id}/keys"),
        Some(json!({ "name": "Beta Key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{key2_resp}");
    let ws2_api_key = key2_resp["token"].as_str().unwrap().to_owned();

    // Spawn 3 real local OpenAI-compatible HTTP servers:
    // - Server A & Server B: exact same verified model `Qwen2.5-0.5B-Instruct`
    // - Server C: same display/upstream name `Qwen2.5-0.5B-Instruct`, but DIFFERENT observed model revision!
    let spawn_qwen_server = |expected_bearer: &'static str,
                             reply_text: &'static str,
                             observed_model: &'static str| async move {
        let chat_calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = chat_calls.clone();
        let router = Router::new()
            .route(
                "/v1/models",
                get(move |headers: HeaderMap| async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth != expected_bearer {
                        return (
                            StatusCode::UNAUTHORIZED,
                            [("content-type", "application/json")],
                            r#"{"error":{"message":"invalid api key"}}"#,
                        )
                            .into_response();
                    }
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
                    )
                        .into_response()
                }),
            )
            .route(
                "/v1/chat/completions",
                post(move |headers: HeaderMap| {
                    let calls = calls_ref.clone();
                    async move {
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth != expected_bearer {
                            return (
                                StatusCode::UNAUTHORIZED,
                                [("content-type", "application/json")],
                                r#"{"error":{"message":"invalid api key"}}"#,
                            )
                                .into_response();
                        }
                        calls.fetch_add(1, Ordering::SeqCst);
                        let body = json!({
                            "id": "chatcmpl-test",
                            "object": "chat.completion",
                            "model": observed_model,
                            "choices": [{
                                "index": 0,
                                "message": { "role": "assistant", "content": reply_text },
                                "finish_reason": "stop"
                            }],
                            "usage": {
                                "prompt_tokens": 42,
                                "completion_tokens": 6,
                                "total_tokens": 48
                            }
                        })
                        .to_string();
                        (
                            StatusCode::OK,
                            [("content-type", "application/json")],
                            body,
                        )
                            .into_response()
                    }
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{addr}/v1"), chat_calls)
    };

    let (base_a, calls_a) =
        spawn_qwen_server("Bearer sk-qwen-server-a-1111", "FROM_A", "Qwen2.5-0.5B-Instruct").await;
    let (base_b, calls_b) =
        spawn_qwen_server("Bearer sk-qwen-server-b-2222", "FROM_B", "Qwen2.5-0.5B-Instruct").await;
    let (base_c, _calls_c) = spawn_qwen_server(
        "Bearer sk-qwen-server-c-3333",
        "FROM_C",
        "Qwen2.5-0.5B-Instruct-incompatible-rev2",
    )
    .await;

    // 1. One-step custom connect (.60): wrong key MUST fail cleanly with ZERO orphan provider!
    let (st, bad_conn) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": base_a, "api_key": "sk-wrong-key" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad_conn}");
    let prov_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_businesses WHERE deleted_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(prov_count, 0, "failed custom connect must not leave orphan provider");

    // 2. Connect Server A via one-step custom connect + run discovery -> awaiting_pricing (.59) + known_model_names (.43).
    let (st, conn_a) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": base_a, "api_key": "sk-qwen-server-a-1111" })),
    )
    .await;
    assert!(st.is_success(), "connect A failed ({st}): {conn_a}");
    let prov_a_id: Uuid = conn_a["provider_id"].as_str().unwrap().parse().unwrap();
    let vendor_a_id: Uuid = conn_a["data"]["id"].as_str().unwrap().parse().unwrap();

    // Run discovery + readiness pass -> MUST land in awaiting_pricing with NO fake pricing timestamp!
    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;

    let (st, providers_list) = call_json(&app, Method::GET, "/api/v1/admin/providers", None).await;
    assert_eq!(st, StatusCode::OK);
    let prov_a_item = providers_list["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == prov_a_id.to_string())
        .unwrap();
    assert!(
        prov_a_item["known_model_names"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "Qwen2.5-0.5B-Instruct"),
        ".43: known_model_names must include discovered model: {prov_a_item}"
    );
    assert_eq!(prov_a_item["discovery"]["awaiting_pricing_models"], 1, "{prov_a_item}");
    assert_eq!(prov_a_item["discovery"]["checking_pricing_models"], 0, "{prov_a_item}");
    assert!(
        prov_a_item["discovery"]["discovered_models_detail"][0]["pricing_checked_at"].is_null(),
        ".59: pricing_checked_at must be NULL when no price feed exists: {prov_a_item}"
    );

    // 3. P1 (.64) + I1 (.45) + Q1 (.65) + R1 (.66/.59):
    //    Preview zero-fee clause -> returns selling_authorization_proposal with both workspaces!
    let (st, preview_a) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms/preview"),
        Some(json!({ "clause_text": "本地自建无上游费用" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{preview_a}");
    assert_eq!(preview_a["data"]["ready_to_authorize"], true, "{preview_a}");
    assert_eq!(
        preview_a["data"]["selling_authorization_proposal"]["recommended_rule_kind"],
        "workspace_waiver",
        "{preview_a}"
    );

    //    P0 .78 / W1 209–210: Reject broad `standard_text` waiver AND stale non-discovered model scope!
    let (st_broad, broad_err) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms"),
        Some(json!({
            "clause_text": "这台自建服务不收取费用。",
            "selling_authorization": {
                "scope_type": "workspace",
                "workspace_id": ws2_id,
                "scope_kind": "standard_text",
                "rule_kind": "workspace_waiver"
            }
        })),
    )
    .await;
    assert_eq!(st_broad, StatusCode::BAD_REQUEST, "standard_text waiver must be rejected: {broad_err}");

    let (st_stale, stale_err) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms"),
        Some(json!({
            "clause_text": "这台自建服务不收取费用。",
            "selling_authorization": {
                "scope_type": "workspace",
                "workspace_id": ws2_id,
                "scope_kind": "models",
                "models": ["nonexistent/stale-model"],
                "rule_kind": "workspace_waiver"
            }
        })),
    )
    .await;
    assert_eq!(st_stale, StatusCode::CONFLICT, "stale model scope must be rejected: {stale_err}");

    //    Authorize procurement terms + explicit exact-model workspace_waiver for Workspace 2 ONLY!
    let req_terms = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/admin/providers/{prov_a_id}/terms"))
        .header("authorization", format!("Bearer {ADMIN}"))
        .header("content-type", "application/json")
        .header("idempotency-key", "terms-qwen-a-1")
        .body(axum::body::Body::from(
            json!({
                "clause_text": "这台自建服务不收取费用。",
                "selling_authorization": {
                    "scope_type": "workspace",
                    "workspace_id": ws2_id,
                    "scope_kind": "models",
                    "models": ["Qwen2.5-0.5B-Instruct"],
                    "rule_kind": "workspace_waiver"
                }
            })
            .to_string(),
        ))
        .unwrap();
    let resp_terms = app.clone().oneshot(req_terms).await.unwrap();
    assert_eq!(resp_terms.status(), StatusCode::CREATED);
    let terms_body: Value =
        serde_json::from_slice(&resp_terms.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(terms_body["reconcile_queued"], true);
    assert!(terms_body["selling_policy"]["id"].is_string(), "{terms_body}");
    assert_eq!(
        terms_body["selling_policy"]["model_scope"]["kind"],
        "models",
        "W1 .78: inline waiver MUST stay exact model scope, never standard_text: {terms_body}"
    );
    assert_eq!(
        terms_body["selling_policy"]["model_scope"]["models"],
        json!(["Qwen2.5-0.5B-Instruct"]),
        "{terms_body}"
    );

    //    Replay same Idempotency-Key -> returns identical term id without creating duplicate!
    let req_terms_replay = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/admin/providers/{prov_a_id}/terms"))
        .header("authorization", format!("Bearer {ADMIN}"))
        .header("content-type", "application/json")
        .header("idempotency-key", "terms-qwen-a-1")
        .body(axum::body::Body::from(
            json!({
                "clause_text": "这台自建服务不收取费用。",
                "selling_authorization": {
                    "scope_type": "workspace",
                    "workspace_id": ws2_id,
                    "scope_kind": "models",
                    "models": ["Qwen2.5-0.5B-Instruct"],
                    "rule_kind": "workspace_waiver"
                }
            })
            .to_string(),
        ))
        .unwrap();
    let resp_replay = app.clone().oneshot(req_terms_replay).await.unwrap();
    assert_eq!(resp_replay.status(), StatusCode::CREATED);
    let replay_body: Value =
        serde_json::from_slice(&resp_replay.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(replay_body["data"]["id"], terms_body["data"]["id"]);

    // Run readiness reconciler -> materializes route + 0/0 offer + Workspace 2 customer_tariffs + runs ONE live probe!
    let worked = crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    assert!(worked >= 1);
    assert_eq!(calls_a.load(Ordering::SeqCst), 1, "must execute exactly ONE live probe on A");

    // 4. Verify GET /api/v1/admin/pricing/policies (.73 / V1) returns enriched ready waiver!
    let (st, pols) = call_json(&app, Method::GET, "/api/v1/admin/pricing/policies", None).await;
    assert_eq!(st, StatusCode::OK, "{pols}");
    assert_eq!(pols["data"][0]["effective_state"], "ready", "{pols}");
    assert_eq!(pols["data"][0]["callable_models"][0], "Qwen2.5-0.5B-Instruct", "{pols}");

    // 5. Connect Server B (compatible Qwen) + authorize zero-fee procurement ONLY (NO second selling auth!) -> S1 (.68)!
    let (st, conn_b) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": base_b, "api_key": "sk-qwen-server-b-2222" })),
    )
    .await;
    assert!(st.is_success(), "connect B failed ({st}): {conn_b}");
    let prov_b_id: Uuid = conn_b["provider_id"].as_str().unwrap().parse().unwrap();
    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    let (st, terms_b) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_b_id}/terms"),
        Some(json!({ "clause_text": "本地自建无上游费用" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{terms_b}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    assert_eq!(calls_b.load(Ordering::SeqCst), 1, "must execute exactly ONE live probe on B");

    // 6. Connect Server C (incompatible observed revision!) -> MUST be isolated as `mismatch_suspended`, NOT merged!
    let (st, conn_c) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": base_c, "api_key": "sk-qwen-server-c-3333" })),
    )
    .await;
    assert!(st.is_success(), "connect C failed ({st}): {conn_c}");
    let prov_c_id: Uuid = conn_c["provider_id"].as_str().unwrap().parse().unwrap();
    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    let (st, terms_c) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_c_id}/terms"),
        Some(json!({ "clause_text": "本地自建无上游费用" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{terms_c}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;

    // Admin models MUST show ONE canonical `Qwen2.5-0.5B-Instruct` with 2 ready sources (A & B) and C suspended!
    let (st, admin_models) = call_json(&app, Method::GET, "/api/v1/admin/models", None).await;
    assert_eq!(st, StatusCode::OK, "{admin_models}");
    assert_eq!(admin_models["data"].as_array().unwrap().len(), 1, "S1: must be ONE canonical model: {admin_models}");
    assert_eq!(admin_models["data"][0]["canonical_model_id"], "Qwen2.5-0.5B-Instruct");
    assert_eq!(admin_models["data"][0]["ready_provider_count"], 2, "{admin_models}");
    assert!(
        admin_models["data"][0]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["provider_id"] == prov_c_id.to_string() && s["stage"] == "mismatch_suspended"),
        "S1: incompatible Server C must be mismatch_suspended: {admin_models}"
    );

    // BN1 (.153): Provider-scoped `/api/v1/admin/models?provider={prov_a_id}` filters
    // which models appear while preserving ALL authorized sources (with prov A first)
    // and true combined ready provider count (2, never 1)!
    let (st_scoped, scoped_a) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/models?provider={prov_a_id}"),
        None,
    )
    .await;
    assert_eq!(st_scoped, StatusCode::OK, "{scoped_a}");
    assert_eq!(scoped_a["data"].as_array().unwrap().len(), 1);
    assert_eq!(scoped_a["data"][0]["ready_on_scope"], true);
    assert_eq!(scoped_a["data"][0]["ready_providers_globally"], 2, "{scoped_a}");
    assert_eq!(scoped_a["data"][0]["ready_provider_count"], 2, "{scoped_a}");
    assert_eq!(scoped_a["data"][0]["provider_count"], 3, "{scoped_a}");
    let scoped_sources = scoped_a["data"][0]["sources"].as_array().unwrap();
    assert_eq!(
        scoped_sources[0]["provider_id"],
        prov_a_id.to_string(),
        "BN1: filtered provider must appear first in sources: {scoped_a}"
    );
    assert!(
        scoped_sources
            .iter()
            .any(|s| s["provider_id"] == prov_b_id.to_string() && s["stage"] == "ready"),
        "BN1: other ready provider B must remain visible in scoped sources: {scoped_a}"
    );

    // 7. SIMULATE FULL GATEWAY RESTART (brand-new AppState + Router on the SAME PG17 pool)!
    let (mut _restarted_state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut _restarted_state).await;
    let restarted_app = router(_restarted_state.clone());

    //    Workspace 1 (Alpha, NOT granted waiver) -> `/v1/models` MUST be EMPTY (never globally free!).
    let ws1_models_resp = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/v1/models")
                .header("authorization", format!("Bearer {ws1_api_key}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ws1_models_resp.status(), StatusCode::OK);
    let ws1_models: Value = serde_json::from_slice(
        &ws1_models_resp.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(
        ws1_models["data"].as_array().unwrap().len(),
        0,
        "R1/V1: unauthorized Workspace 1 must NOT see Workspace 2's waived model: {ws1_models}"
    );

    //    Workspace 2 (Beta, authorized waiver) -> `/v1/models` MUST show EXACTLY ONE `Qwen2.5-0.5B-Instruct`!
    let ws2_models_resp = restarted_app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/v1/models")
                .header("authorization", format!("Bearer {ws2_api_key}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ws2_models_resp.status(), StatusCode::OK);
    let ws2_models: Value = serde_json::from_slice(
        &ws2_models_resp.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(ws2_models["data"].as_array().unwrap().len(), 1, "{ws2_models}");
    assert_eq!(ws2_models["data"][0]["id"], "Qwen2.5-0.5B-Instruct");

    //    Workspace 2 executes a REAL chat completion after restart -> 200 OK!
    let chat_req = || {
        Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header("authorization", format!("Bearer {ws2_api_key}"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({
                    "model": "Qwen2.5-0.5B-Instruct",
                    "messages": [{ "role": "user", "content": "ping" }]
                })
                .to_string(),
            ))
            .unwrap()
    };
    let chat1 = restarted_app.clone().oneshot(chat_req()).await.unwrap();
    let chat1_status = chat1.status();
    let chat1_bytes = chat1.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        chat1_status,
        StatusCode::OK,
        "chat1 failed: {}",
        String::from_utf8_lossy(&chat1_bytes)
    );

    // 8. Pause Server A -> pause impact MUST show automatic takeover by Server B (`has_interruption == false`),
    //    AND Workspace 2 chat completion MUST seamlessly route to Server B (`FROM_B`) with 200 OK!
    let (st, impact_a) = call_json(
        &restarted_app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{vendor_a_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{impact_a}");
    assert_eq!(impact_a["data"]["automatic_takeover"], true, "S1 182: {impact_a}");
    assert_eq!(impact_a["data"]["has_interruption"], false, "S1 182: {impact_a}");
    let rev_a = impact_a["data"]["revision"].as_i64().unwrap();
    let (st, pause_a) = call_json(
        &restarted_app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_a_id}/pause"),
        Some(json!({ "expected_revision": rev_a })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{pause_a}");

    let chat_after_pause = restarted_app.clone().oneshot(chat_req()).await.unwrap();
    let chat_after_pause_status = chat_after_pause.status();
    let chat_after_pause_bytes = chat_after_pause
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(
        chat_after_pause_status,
        StatusCode::OK,
        "chat_after_pause failed: {}",
        String::from_utf8_lossy(&chat_after_pause_bytes)
    );
    let chat_after_pause_body: Value = serde_json::from_slice(&chat_after_pause_bytes).unwrap();
    assert_eq!(
        chat_after_pause_body["choices"][0]["message"]["content"],
        "FROM_B",
        "S1: pausing A must transparently serve from B: {chat_after_pause_body}"
    );

    // Admin models `observed_active_provider` MUST now report Server B (real observed traffic, S1 183)!
    let (st, admin_after_pause) =
        call_json(&restarted_app, Method::GET, "/api/v1/admin/models", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        admin_after_pause["data"][0]["observed_active_provider"]["provider_id"],
        prov_b_id.to_string(),
        "S1 183: observed_active_provider must reflect real winning traffic on B: {admin_after_pause}"
    );

    // 9. P0 .79 (W1 213–214 / V1 206): Direct workspace-session invocation with ZERO API keys!
    //    Create a 3rd org/workspace with 0 API keys, grant exact-model waiver to it, and verify:
    //    - Entitled owner session sends via X-Niu-Workspace-Id -> 200 OK, 0 keys minted, durable audit & $0.00 settlement!
    //    - Read-only viewer in same org -> 403 Forbidden!
    //    - Owner targeting unauthorized Workspace 1 -> 403 Forbidden!
    //    - After session revocation -> 401 Unauthorized!
    let (st, org3_resp) = call_json(
        &restarted_app,
        Method::POST,
        "/api/v1/organizations",
        Some(json!({ "name": "ZeroKey Studio" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{org3_resp}");
    let org3_id: Uuid = org3_resp["id"].as_str().unwrap().parse().unwrap();
    let (st, ws3_resp) = call_json(
        &restarted_app,
        Method::POST,
        "/api/v1/workspaces",
        Some(json!({ "organization_id": org3_id, "name": "ZeroKey Workspace" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws3_resp}");
    let ws3_id: Uuid = ws3_resp["id"].as_str().unwrap().parse().unwrap();

    // Grant exact-model waiver to ZeroKey Studio's workspace (ws3_id) — still ZERO API keys!
    let (st, pol3) = call_json(
        &restarted_app,
        Method::POST,
        "/api/v1/admin/pricing/policies",
        Some(json!({
            "scope_type": "workspace",
            "workspace_id": ws3_id,
            "scope_kind": "models",
            "models": ["Qwen2.5-0.5B-Instruct"],
            "rule_kind": "workspace_waiver"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{pol3}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &_restarted_state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;

    let owner_session = _restarted_state
        .store
        .create_operator(
            niu_storage::OperatorScope {
                organization_id: org3_id,
                project_id: Some(ws3_id),
            },
            "ZeroKey Owner",
            niu_storage::OperatorRole::Owner,
            3600,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let viewer_session = _restarted_state
        .store
        .create_operator(
            niu_storage::OperatorScope {
                organization_id: org3_id,
                project_id: Some(ws3_id),
            },
            "ZeroKey Viewer",
            niu_storage::OperatorRole::Viewer,
            3600,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let session_chat_req = |bearer: &str, target_ws: Uuid| {
        Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header("authorization", format!("Bearer {bearer}"))
            .header("x-niu-workspace-id", target_ws.to_string())
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({
                    "model": "Qwen2.5-0.5B-Instruct",
                    "messages": [{ "role": "user", "content": "hello zero keys" }]
                })
                .to_string(),
            ))
            .unwrap()
    };

    // Entitled owner succeeds with 0 API keys!
    let ws3_resp = restarted_app
        .clone()
        .oneshot(session_chat_req(&owner_session.token, ws3_id))
        .await
        .unwrap();
    let ws3_status = ws3_resp.status();
    let ws3_attempt_hdr = ws3_resp
        .headers()
        .get("x-niu-attempt-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let ws3_bytes = ws3_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        ws3_status,
        StatusCode::OK,
        "zero-key workspace session call failed: {}",
        String::from_utf8_lossy(&ws3_bytes)
    );
    let ws3_attempt_id: Uuid = ws3_attempt_hdr.unwrap().parse().unwrap();
    let ws3_body: Value = serde_json::from_slice(&ws3_bytes).unwrap();
    assert_eq!(ws3_body["choices"][0]["message"]["content"], "FROM_B");

    // Verify ZERO API keys were minted in ZeroKey Studio, AND durable audit + $0.00 settlement exist!
    let ws3_key_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM api_keys WHERE organization_id = $1 AND project_id = $2",
    )
    .bind(org3_id)
    .bind(ws3_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ws3_key_count, 0, "P0 .79: must NEVER silently mint a durable API key");

    let (attempt_key_id, attempt_op_id, attempt_sess_id, attempt_actor): (
        Option<Uuid>,
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT api_key_id, session_operator_id, session_id, session_actor FROM attempts WHERE id = $1",
    )
    .bind(ws3_attempt_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(attempt_key_id, None);
    assert_eq!(attempt_op_id, Some(owner_session.operator_id));
    assert_eq!(attempt_sess_id, Some(owner_session.session.id));
    assert_eq!(
        attempt_actor.as_deref(),
        Some(format!("operator:{}", owner_session.operator_id).as_str())
    );

    let ws3_charge: (i64, String) = sqlx::query_as(
        "SELECT amount_nanos, currency FROM customer_charges WHERE attempt_id = $1",
    )
    .bind(ws3_attempt_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ws3_charge.0, 0, "waived session call must settle at $0.00");

    // Read-only viewer MUST be rejected (403 Forbidden — no privilege escalation!)
    let viewer_resp = restarted_app
        .clone()
        .oneshot(session_chat_req(&viewer_session.token, ws3_id))
        .await
        .unwrap();
    assert_eq!(viewer_resp.status(), StatusCode::FORBIDDEN);

    // Owner targeting another org's workspace MUST be rejected (403 Forbidden!)
    let cross_ws_resp = restarted_app
        .clone()
        .oneshot(session_chat_req(&owner_session.token, ws1_id))
        .await
        .unwrap();
    assert_eq!(cross_ws_resp.status(), StatusCode::FORBIDDEN);

    // Revoke owner's session -> MUST be rejected immediately (401 Unauthorized!)
    _restarted_state
        .store
        .revoke_operator_session(
            owner_session.operator_id,
            owner_session.session.id,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let revoked_resp = restarted_app
        .clone()
        .oneshot(session_chat_req(&owner_session.token, ws3_id))
        .await
        .unwrap();
    assert_eq!(revoked_resp.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn same_endpoint_unpriced_second_key_never_borrows_first_key_offer_p0_86(pool: PgPool) {
    use axum::routing::post;
    use std::sync::atomic::AtomicUsize;

    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // Two distinct live keys with the EXACT SAME suffix ("AAAA") pointing to the SAME endpoint!
    let key1_secret = "sk-same-endpoint-key1-AAAA";
    let key2_secret = "sk-same-endpoint-key2-AAAA";
    let key1_chat_hits = Arc::new(AtomicUsize::new(0));
    let key2_chat_hits = Arc::new(AtomicUsize::new(0));
    let k1_ref = key1_chat_hits.clone();
    let k2_ref = key2_chat_hits.clone();

    let upstream = Router::new()
        .route(
            "/v1/models",
            get(move |headers: HeaderMap| async move {
                let auth = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth != format!("Bearer {key1_secret}")
                    && auth != format!("Bearer {key2_secret}")
                {
                    return (
                        StatusCode::UNAUTHORIZED,
                        [("content-type", "application/json")],
                        r#"{"error":{"message":"invalid key"}}"#,
                    )
                        .into_response();
                }
                (
                    StatusCode::OK,
                    [("content-type", "application/json")],
                    r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
                )
                    .into_response()
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap| {
                let k1 = k1_ref.clone();
                let k2 = k2_ref.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    let served_by = if auth == format!("Bearer {key1_secret}") {
                        k1.fetch_add(1, Ordering::SeqCst);
                        "KEY1"
                    } else if auth == format!("Bearer {key2_secret}") {
                        k2.fetch_add(1, Ordering::SeqCst);
                        "KEY2"
                    } else {
                        return (
                            StatusCode::UNAUTHORIZED,
                            [("content-type", "application/json")],
                            r#"{"error":{"message":"invalid key"}}"#,
                        )
                            .into_response();
                    };
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        json!({
                            "id": format!("chatcmpl-{}", Uuid::new_v4()),
                            "object": "chat.completion",
                            "created": 1_700_000_000,
                            "model": "Qwen2.5-0.5B-Instruct",
                            "choices": [{
                                "index": 0,
                                "message": { "role": "assistant", "content": served_by },
                                "finish_reason": "stop"
                            }],
                            "usage": { "prompt_tokens": 42, "completion_tokens": 6, "total_tokens": 48 }
                        })
                        .to_string(),
                    )
                        .into_response()
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    // Create two workspaces: Paid (with standard retail price + funds) and Waived ($0.00 waiver).
    let (st, org_paid) = call_json(
        &app,
        Method::POST,
        "/api/v1/organizations",
        Some(json!({ "name": "Paid Org" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{org_paid}");
    let org_paid_id: Uuid = org_paid["id"].as_str().unwrap().parse().unwrap();
    let (st, ws_paid) = call_json(
        &app,
        Method::POST,
        "/api/v1/workspaces",
        Some(json!({ "organization_id": org_paid_id, "name": "Paid WS" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws_paid}");
    let ws_paid_id: Uuid = ws_paid["id"].as_str().unwrap().parse().unwrap();
    state
        .store
        .create_budget(
            niu_storage::TenantScope {
                organization_id: org_paid_id,
                project_id: ws_paid_id,
            },
            "USD",
            1_000_000_000,
        )
        .await
        .unwrap();
    let (st, pol_paid) = call_json(
        &app,
        Method::PUT,
        &format!("/api/v1/organizations/{org_paid_id}/billing/accounts/USD/policy"),
        Some(json!({ "unlimited_credit": true, "expected_revision": "0" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{pol_paid}");
    let (st, k_paid) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{ws_paid_id}/keys"),
        Some(json!({ "name": "Paid Key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{k_paid}");
    let paid_token = k_paid["token"].as_str().unwrap().to_owned();

    let (st, org_waived) = call_json(
        &app,
        Method::POST,
        "/api/v1/organizations",
        Some(json!({ "name": "Waived Org" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{org_waived}");
    let org_waived_id: Uuid = org_waived["id"].as_str().unwrap().parse().unwrap();
    let (st, ws_waived) = call_json(
        &app,
        Method::POST,
        "/api/v1/workspaces",
        Some(json!({ "organization_id": org_waived_id, "name": "Waived WS" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws_waived}");
    let ws_waived_id: Uuid = ws_waived["id"].as_str().unwrap().parse().unwrap();
    let (st, k_waived) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{ws_waived_id}/keys"),
        Some(json!({ "name": "Waived Key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{k_waived}");
    let waived_token = k_waived["token"].as_str().unwrap().to_owned();

    // 1. Connect Key #1 -> authorize zero-fee purchase terms + waived workspace + standard paid price ($1/$2 per M).
    let (st, conn1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key1_secret })),
    )
    .await;
    assert!(st.is_success(), "connect key1 failed ({st}): {conn1}");
    let prov_id: Uuid = conn1["provider_id"].as_str().unwrap().parse().unwrap();
    let key1_id: Uuid = conn1["data"]["id"].as_str().unwrap().parse().unwrap();

    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    let (st, t1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key1_id,
            "clause_text": "这台自建服务不收取费用",
            "selling_authorization": {
                "scope_type": "workspace",
                "workspace_id": ws_waived_id,
                "scope_kind": "models",
                "models": ["Qwen2.5-0.5B-Instruct"],
                "rule_kind": "workspace_waiver"
            }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{t1}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;

    // Publish $1 / $2 per 1M token standard retail price for Paid workspace.
    state
        .store
        .publish_retail_standard(
            niu_storage::RetailStandardPublication {
                model_alias: "Qwen2.5-0.5B-Instruct".into(),
                currency: "USD".into(),
                schedule: niu_storage::RetailSchedule::Text(niu_storage::TextRetailSchedule {
                    prompt_rate: "1000000000".into(),
                    completion_rate: "2000000000".into(),
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: Vec::new(),
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "p0-86-test".into(),
            },
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // 2. Add Key #2 on the EXACT SAME provider & SAME api_base — leave Key #2 in awaiting_pricing (0 active offers)!
    let (st, conn2) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key2_secret, "provider_id": prov_id })),
    )
    .await;
    assert!(st.is_success(), "connect key2 failed ({st}): {conn2}");
    let key2_id: Uuid = conn2["data"]["id"].as_str().unwrap().parse().unwrap();
    assert_ne!(key1_id, key2_id);

    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    let key2_offer_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_offers WHERE vendor_id = $1 AND active")
            .bind(key2_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(key2_offer_count, 0, "Key #2 must have 0 active offers before terms");
    assert_eq!(key2_chat_hits.load(Ordering::SeqCst), 0, "unpriced Key #2 must not be probed");

    // Reset Key #1 counter (1 live probe already ran) before real customer workload.
    key1_chat_hits.store(0, Ordering::SeqCst);

    // 3. Execute 6 Paid calls + 3 Waived calls (exact .86 reproduction!) ->
    //    ALL 9 MUST dispatch ONLY to Key #1 and bind ONLY Key #1's offer!
    for (idx, tok) in [
        paid_token.as_str(),
        paid_token.as_str(),
        paid_token.as_str(),
        paid_token.as_str(),
        paid_token.as_str(),
        paid_token.as_str(),
        waived_token.as_str(),
        waived_token.as_str(),
        waived_token.as_str(),
    ]
    .iter()
    .enumerate()
    {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {tok}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "Qwen2.5-0.5B-Instruct",
                            "messages": [{ "role": "user", "content": format!("call {idx}") }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "call {idx} failed: {}",
            String::from_utf8_lossy(&body)
        );
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            parsed["choices"][0]["message"]["content"], "KEY1",
            "P0 .86: unpriced Key #2 MUST NEVER receive traffic (call {idx})"
        );
    }

    assert_eq!(key1_chat_hits.load(Ordering::SeqCst), 9);
    assert_eq!(
        key2_chat_hits.load(Ordering::SeqCst),
        0,
        "P0 .86: unpriced Key #2 must receive ZERO live dispatches"
    );

    // Verify 100% 1-to-1 match between managed_attempt_routes.vendor_id and provider_offers.vendor_id!
    let mismatched_rows: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM managed_attempt_routes mar
        JOIN provider_attempt_offers pao ON pao.attempt_id = mar.attempt_id
        JOIN provider_offers po ON po.id = pao.offer_id
        WHERE mar.vendor_id IS DISTINCT FROM po.vendor_id
        "#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        mismatched_rows, 0,
        "P0 .86: managed_attempt_routes.vendor_id MUST ALWAYS equal provider_offers.vendor_id"
    );

    // Pause impact on Key #1 MUST warn of interruption because unpriced Key #2 cannot take over!
    let (st, impact_before) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{key1_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{impact_before}");
    assert_eq!(
        impact_before["data"]["has_interruption"], true,
        "P0 .86: unpriced Key #2 must not promise automatic takeover: {impact_before}"
    );

    // 4. Now authorize Key #2's OWN procurement terms -> Key #2 gets its OWN route + active offer + probe
    //    and joins canonical pool! Pausing Key #1 then routes to Key #2 with Key #2's OWN offer!
    let (st, t2) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key2_id,
            "clause_text": "这台自建服务不收取费用"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{t2}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    assert_eq!(key2_chat_hits.load(Ordering::SeqCst), 1, "Key #2 should run 1 live verification probe");

    // Pause Key #1 -> impact NOW confirms automatic takeover by authorized Key #2!
    let (st, impact_after) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{key1_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{impact_after}");
    assert_eq!(impact_after["data"]["automatic_takeover"], true, "{impact_after}");
    let rev1 = impact_after["data"]["revision"].as_i64().unwrap();
    let (st, _) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{key1_id}/pause"),
        Some(json!({ "expected_revision": rev1 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let resp_k2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/chat/completions")
                .header("authorization", format!("Bearer {paid_token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": "Qwen2.5-0.5B-Instruct",
                        "messages": [{ "role": "user", "content": "after pause k1" }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let st_k2 = resp_k2.status();
    let bytes_k2 = resp_k2.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(st_k2, StatusCode::OK, "{}", String::from_utf8_lossy(&bytes_k2));
    let parsed_k2: Value = serde_json::from_slice(&bytes_k2).unwrap();
    assert_eq!(parsed_k2["choices"][0]["message"]["content"], "KEY2");

    // Verify PostgreSQL records Key #2 on BOTH managed_attempt_routes AND provider_attempt_offers!
    let k2_bound_count: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM managed_attempt_routes mar
        JOIN provider_attempt_offers pao ON pao.attempt_id = mar.attempt_id
        JOIN provider_offers po ON po.id = pao.offer_id
        WHERE mar.vendor_id = $1 AND po.vendor_id = $1
        "#,
    )
    .bind(key2_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        k2_bound_count, 1,
        "P0 .86: dispatch on Key #2 MUST bind Key #2's own offer"
    );

    let mismatched_after: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM managed_attempt_routes mar
        JOIN provider_attempt_offers pao ON pao.attempt_id = mar.attempt_id
        JOIN provider_offers po ON po.id = pao.offer_id
        WHERE mar.vendor_id IS DISTINCT FROM po.vendor_id
        "#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mismatched_after, 0);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn ab1_af1_ac1_ad1_agreements_schedules_ordinals_and_reconciliations(pool: PgPool) {
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    let key1_secret = "sk-ab1-key1-7K2P";
    let key2_secret = "sk-ab1-key2-7K2P";
    let upstream = Router::new().route(
        "/v1/models",
        get(move |headers: HeaderMap| async move {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {key1_secret}") && auth != format!("Bearer {key2_secret}") {
                return (
                    StatusCode::UNAUTHORIZED,
                    [("content-type", "application/json")],
                    r#"{"error":{"message":"invalid"}}"#,
                )
                    .into_response();
            }
            (
                StatusCode::OK,
                [("content-type", "application/json")],
                r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
            )
                .into_response()
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    // Connect Key #1 and Key #2 to the same custom endpoint (same suffix 7K2P).
    let (st, conn1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key1_secret })),
    )
    .await;
    assert!(st.is_success(), "{conn1}");
    let prov_id: Uuid = conn1["provider_id"].as_str().unwrap().parse().unwrap();
    let key1_id: Uuid = conn1["data"]["id"].as_str().unwrap().parse().unwrap();

    let (st, conn2) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key2_secret, "provider_id": prov_id })),
    )
    .await;
    assert!(st.is_success(), "{conn2}");
    let key2_id: Uuid = conn2["data"]["id"].as_str().unwrap().parse().unwrap();

    // Pause Key #1 -> verify `/terms` preserves persisted `key_ordinal = 2` on Key #2 (AC1 .90)!
    let (st, impact1) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{key1_id}/impact"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{impact1}");
    let rev1 = impact1["data"]["revision"].as_i64().unwrap();
    let (st, _) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{key1_id}/pause"),
        Some(json!({ "expected_revision": rev1 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, terms_list) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{terms_list}");
    let enabled_keys = terms_list["enabled_keys"].as_array().unwrap();
    assert_eq!(enabled_keys.len(), 1);
    assert_eq!(enabled_keys[0]["vendor_id"], key2_id.to_string());
    assert_eq!(
        enabled_keys[0]["key_ordinal"], 2,
        "AC1 .90: Key #2 MUST retain persisted key_ordinal = 2 after Key #1 is paused"
    );

    // AB1 .89: `下浮20%` -> 8000 bps; `上浮20%` -> blocked 400 with 12000 preview; `七到八折` -> blocked 400; `另收5%手续费` -> blocked 400; `另收原价5%手续费` -> 8500 bps; `只对前100万Token` -> blocked 400!
    let (st, p_down) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key2_id, "clause_text": "按官方价下浮20%" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_down}");
    assert_eq!(p_down["data"]["ready_to_authorize"], true);
    assert_eq!(p_down["data"]["discount_bps"], 8000);
    assert_eq!(p_down["data"]["readback"]["example_payable"], "80");

    let (st, p_up) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key2_id, "clause_text": "按官方价上浮20%" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_up}");
    assert_eq!(p_up["data"]["ready_to_authorize"], false);
    assert_eq!(p_up["data"]["payable_bps_preview"], 12000);
    assert!(p_up["data"]["discount_bps"].is_null());

    for blocked_clause in [
        "按官方价上浮20%",
        "按官方价打七到八折",
        "按官方价打八折，另收5%手续费",
        "只对前100万Token按官方价八折",
    ] {
        let (st, resp) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms"),
            Some(json!({ "vendor_id": key2_id, "clause_text": blocked_clause })),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "Direct write MUST reject '{blocked_clause}': {resp}"
        );
    }

    // AF1 256: explicit fee base "官方价打八折，另收原价5%手续费" -> 8500 bps (85%)!
    let (st, p_addon) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key2_id, "clause_text": "官方价打八折，另收原价5%手续费" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_addon}");
    assert_eq!(p_addon["data"]["ready_to_authorize"], true);
    assert_eq!(p_addon["data"]["discount_bps"], 8500);

    // AF1 End dates: "按官方价打八折，下月底结束" MUST NOT invent a future start date, and MUST store exclusive end!
    let (st, p_end) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key2_id, "clause_text": "按官方价打八折，下月底结束" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_end}");
    assert_eq!(p_end["data"]["ready_to_authorize"], true);
    assert_eq!(p_end["data"]["discount_bps"], 8000);
    assert_eq!(p_end["data"]["effective_from_is_future"], false);
    assert!(p_end["data"]["effective_from"].is_null(), "Must not invent a future start: {p_end}");
    assert!(p_end["data"]["effective_until"].as_str().is_some());
    assert!(p_end["data"]["effective_until_inclusive_local_date"].as_str().is_some());

    // Stale preview digest MUST be rejected with 409 Conflict!
    let (st, stale_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key2_id,
            "clause_text": "按官方价打八折，下月底结束",
            "expected_preview_digest": "deadbeef-stale"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{stale_resp}");

    // AF1 253: "下个月起按官方价打八折" resolves a future start date and saves as scheduled (not effective today)!
    let (st, p_next) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key2_id, "clause_text": "下个月起按官方价打八折" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_next}");
    assert_eq!(p_next["data"]["ready_to_authorize"], true);
    assert_eq!(p_next["data"]["effective_from_is_future"], true);
    let next_start = p_next["data"]["effective_from"].as_str().unwrap().to_owned();
    let next_digest = p_next["data"]["preview_digest"].as_str().unwrap().to_owned();

    let (st, saved_next) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key2_id,
            "clause_text": "下个月起按官方价打八折",
            "effective_from": next_start,
            "expected_preview_digest": next_digest
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{saved_next}");
    let saved_from = saved_next["data"]["effective_from"].as_str().unwrap();
    assert_eq!(&saved_from[..10], &next_start[..10]);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn ah1_aj1_draft_persistence_monthly_minimum_and_threshold_mismatch(pool: PgPool) {
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("CNY")
        .await
        .unwrap();
    let app = router(state.clone());

    let key1_secret = "sk-ah1-key1-9A01";
    let upstream = Router::new().route(
        "/v1/models",
        get(move |headers: HeaderMap| async move {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {key1_secret}") {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            (
                StatusCode::OK,
                [("content-type", "application/json")],
                r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
            )
                .into_response()
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let (st, conn1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key1_secret })),
    )
    .await;
    assert!(st.is_success(), "{conn1}");
    let prov_id: Uuid = conn1["provider_id"].as_str().unwrap().parse().unwrap();
    let key1_id: Uuid = conn1["data"]["id"].as_str().unwrap().parse().unwrap();

    // 1. Activate an open-ended 90% baseline agreement.
    let (st, base) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": "全账户按官方价打九折" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{base}");
    assert_eq!(base["data"]["status"], "active");
    assert_eq!(base["data"]["discount_bps"], 9000);
    let base_id = base["data"]["id"].as_str().unwrap().to_owned();

    // 2. AH1 262: Incomplete duration + minimum ("官方价打八折，限前三个月，每月最低消费1000元")
    //    MUST fail direct activation (400), preserve 90% active baseline, and allow `save_as_draft: true`!
    let ah1_incomplete = "官方价打八折，限前三个月，每月最低消费1000元";
    let (st, reject_ah1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": ah1_incomplete })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{reject_ah1}");

    let (st, draft1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": ah1_incomplete, "save_as_draft": true })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{draft1}");
    assert_eq!(draft1["data"]["status"], "draft");
    assert_eq!(draft1["draft_saved"], true);

    // 3. AJ1 271–272 P0: Distinct threshold ($1,000) vs payable charge ($500)
    //    MUST NEVER collapse threshold 1000 into payable minimum or activate!
    let aj1_clause = "按官方价八折，全账户每月折后不足1000美元按500美元收取";
    let (st, preview_aj1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key1_id, "clause_text": aj1_clause })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{preview_aj1}");
    assert_eq!(preview_aj1["data"]["ready_to_authorize"], false);
    assert_eq!(preview_aj1["data"]["can_save_draft"], true);
    assert!(preview_aj1["data"]["monthly_minimum_spend_nanos"].is_null());
    assert_eq!(
        preview_aj1["data"]["readback"]["monthly_minimum"]["threshold_charge_mismatch"],
        true
    );
    assert_eq!(
        preview_aj1["data"]["readback"]["monthly_minimum"]["amount_display"],
        "1,000"
    );
    assert_eq!(
        preview_aj1["data"]["readback"]["monthly_minimum"]["charge_amount_display"],
        "500"
    );

    let (st, reject_aj1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": aj1_clause })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{reject_aj1}");

    let (st, draft_aj1) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": aj1_clause, "save_as_draft": true })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{draft_aj1}");
    assert_eq!(draft_aj1["data"]["status"], "draft");

    // Verify 90% baseline is STILL active with effective_until = NULL after both drafts!
    let (st, list_after_drafts) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{list_after_drafts}");
    let terms = list_after_drafts["data"].as_array().unwrap();
    let baseline_row = terms.iter().find(|t| t["id"] == base_id).unwrap();
    assert_eq!(baseline_row["status"], "active");
    assert!(baseline_row["effective_until"].is_null(), "Draft MUST NOT cap baseline: {baseline_row}");

    // 4. AH1 264–265: Complete bounded Jan–Mar 2027 80% + account post-discount 1000元 minimum
    //    activates cleanly, caps baseline to 2027-01-01, resumes 90% on 2027-04-01, and retires draft!
    let ah1_complete = "2027年1月至3月按官方价八折，全账户每月折后不足1000元按1000元收取。";
    let (st, p_complete) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
        Some(json!({ "vendor_id": key1_id, "clause_text": ah1_complete })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p_complete}");
    assert_eq!(p_complete["data"]["ready_to_authorize"], true);
    assert_eq!(p_complete["data"]["discount_bps"], 8000);
    assert_eq!(p_complete["data"]["monthly_minimum_spend_nanos"], "1000000000000");
    assert_eq!(p_complete["data"]["monthly_minimum_currency"], "CNY");
    assert_eq!(p_complete["data"]["monthly_minimum_basis"], "post_discount_account_aggregate");
    assert_eq!(p_complete["data"]["readback"]["resumed_baseline"]["discount_bps"], 9000);

    let (st, saved_complete) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key1_id, "clause_text": ah1_complete })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{saved_complete}");
    assert_eq!(saved_complete["data"]["status"], "active");
    assert_eq!(saved_complete["data"]["monthly_minimum_spend_nanos"], 1_000_000_000_000_i64);
    assert_eq!(saved_complete["data"]["effective_from"], "2027-01-01T00:00:00Z");
    assert_eq!(saved_complete["data"]["effective_until"], "2027-04-01T00:00:00Z");

    let (st, list_final) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{list_final}");
    let final_terms = list_final["data"].as_array().unwrap();
    // Active drafts retired once activated; 3 active windows: baseline (capped Jan 1), Jan-Mar 80%, Apr 1+ 90%!
    assert!(
        final_terms.iter().all(|t| t["status"] != "draft"),
        "Activating complete terms should retire prior pending draft: {list_final}"
    );
    let apr_resume = final_terms
        .iter()
        .find(|t| t["status"] == "active" && t["effective_from"] == "2027-04-01T00:00:00Z")
        .expect("90% baseline resumption on 2027-04-01 MUST exist");
    assert_eq!(apr_resume["discount_bps"], 9000);
    // AK1 .102 (273): Future months (Jan–Mar 2027 in Dec 2026) MUST emit ZERO reconciliation / shortfall rows!
    assert_eq!(
        list_final["monthly_minimum_reconciliations"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "AK1 .102: Future months MUST NEVER generate shortfall or reconciliation rows: {list_final}"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn aa1_x1_ag1_failover_operation_logs_and_rotation_recovery(pool: PgPool) {
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    let key_a = "sk-aa1-keyA-1111";
    let key_b = "sk-aa1-keyB-2222";
    let key_c = "sk-aa1-keyC-3333";
    let b_revoked = Arc::new(AtomicBool::new(false));
    let a_hits = Arc::new(AtomicUsize::new(0));
    let b_hits = Arc::new(AtomicUsize::new(0));
    let c_hits = Arc::new(AtomicUsize::new(0));

    let b_rev_m = b_revoked.clone();
    let b_rev_c = b_revoked.clone();
    let a_h = a_hits.clone();
    let b_h = b_hits.clone();
    let c_h = c_hits.clone();

    let upstream = Router::new()
        .route(
            "/v1/models",
            get(move |headers: HeaderMap| {
                let b_rev = b_rev_m.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    let ok = auth == format!("Bearer {key_a}")
                        || auth == format!("Bearer {key_c}")
                        || (auth == format!("Bearer {key_b}") && !b_rev.load(Ordering::SeqCst));
                    if !ok {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(_body): Json<Value>| {
                let b_rev = b_rev_c.clone();
                let a_h = a_h.clone();
                let b_h = b_h.clone();
                let c_h = c_h.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    let tag = if auth == format!("Bearer {key_a}") {
                        a_h.fetch_add(1, Ordering::SeqCst);
                        "KEY_A"
                    } else if auth == format!("Bearer {key_b}") {
                        b_h.fetch_add(1, Ordering::SeqCst);
                        if b_rev.load(Ordering::SeqCst) {
                            return (
                                StatusCode::UNAUTHORIZED,
                                [("content-type", "application/json")],
                                r#"{"error":{"message":"key B revoked"}}"#,
                            )
                                .into_response();
                        }
                        "KEY_B"
                    } else if auth == format!("Bearer {key_c}") {
                        c_h.fetch_add(1, Ordering::SeqCst);
                        "KEY_C"
                    } else {
                        return StatusCode::UNAUTHORIZED.into_response();
                    };
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        json!({
                            "id": format!("chatcmpl-{tag}"),
                            "object": "chat.completion",
                            "created": 1700000000,
                            "model": "Qwen2.5-0.5B-Instruct",
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": tag}, "finish_reason": "stop"}],
                            "usage": {"prompt_tokens": 20, "completion_tokens": 5, "total_tokens": 25}
                        })
                        .to_string(),
                    )
                        .into_response()
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    // Connect Key A and Key B to the same endpoint, authorize both with zero-fee terms + workspace waiver.
    let (st, conn_a) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key_a })),
    )
    .await;
    assert!(st.is_success(), "{conn_a}");
    let prov_id: Uuid = conn_a["provider_id"].as_str().unwrap().parse().unwrap();
    let key_a_id: Uuid = conn_a["data"]["id"].as_str().unwrap().parse().unwrap();

    let (st, conn_b) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base, "api_key": key_b, "provider_id": prov_id })),
    )
    .await;
    assert!(st.is_success(), "{conn_b}");
    let key_b_id: Uuid = conn_b["data"]["id"].as_str().unwrap().parse().unwrap();

    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;

    let org_id = state.store.create_organization("AA1 Org").await.unwrap();
    let scope = state
        .store
        .create_project(org_id, "AA1 Workspace")
        .await
        .unwrap();
    let (st, pol) = call_json(
        &app,
        Method::PUT,
        &format!("/api/v1/organizations/{org_id}/billing/accounts/USD/policy"),
        Some(json!({ "unlimited_credit": true, "expected_revision": "0" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{pol}");
    let (st, ws_key_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{}/keys", scope.project_id),
        Some(json!({ "name": "aa1-key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ws_key_resp}");
    let ws_token = ws_key_resp["token"].as_str().unwrap().to_owned();

    // Authorize Key A with inline workspace waiver, and Key B with its own zero-fee terms
    // (Key B automatically inherits the workspace waiver for the same canonical model!).
    let (st, t_a) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key_a_id,
            "clause_text": "这台自建服务不收取费用",
            "selling_authorization": {
                "scope_type": "workspace",
                "workspace_id": scope.project_id,
                "scope_kind": "models",
                "models": ["Qwen2.5-0.5B-Instruct"],
                "rule_kind": "workspace_waiver"
            }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{t_a}");
    let (st, t_b) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": key_b_id,
            "clause_text": "这台自建服务不收取费用"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{t_b}");
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    *state.route_registry.write().await = None;
    let ready_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM vendor_model_readiness WHERE provider_id = $1 AND stage = 'ready'",
    )
    .bind(prov_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ready_before, 2, "Both Key A and Key B must be ready before failover test");

    // Revoke Key B! Then send 6 live workspace requests:
    // AA1 .88: ALL 6 MUST return 200 via Key A (ZERO 401s to client!), Key B hit at most ONCE!
    a_hits.store(0, Ordering::SeqCst);
    b_hits.store(0, Ordering::SeqCst);
    b_revoked.store(true, Ordering::SeqCst);

    for idx in 0..6 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {ws_token}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "Qwen2.5-0.5B-Instruct",
                            "messages": [{ "role": "user", "content": format!("failover {idx}") }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "AA1 .88: call {idx} must seamlessly fail over to Key A without returning 401: {}",
            String::from_utf8_lossy(&body)
        );
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["choices"][0]["message"]["content"], "KEY_A");
    }
    assert_eq!(a_hits.load(Ordering::SeqCst), 6);
    assert!(
        b_hits.load(Ordering::SeqCst) <= 1,
        "AA1 .88: revoked Key B must isolate after at most 1 confirmed 401 (got {})",
        b_hits.load(Ordering::SeqCst)
    );

    // X1 .81: Even after cooldown_until expires in the past, Key B stays isolated until recovery evidence!
    sqlx::query("UPDATE vendor_cooldowns SET cooldown_until = now() - INTERVAL '1 hour' WHERE vendor_id = $1")
        .bind(key_b_id)
        .execute(&pool)
        .await
        .unwrap();
    let still_isolated: bool = sqlx::query_scalar("SELECT niu_vendor_cooldown_active($1)")
        .bind(key_b_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    if b_hits.load(Ordering::SeqCst) > 0 {
        assert!(
            still_isolated,
            "X1 .81: expired cooldown timer MUST NOT re-admit revoked Key B without recovery evidence"
        );
    }

    // X1 .80: Workspace activity list MUST show EXACTLY 6 operations (never 7 with an extra red failover attempt)!
    let activity = state
        .store
        .gateway_activity(scope, None, 50, &niu_storage::GatewayActivityFilter::default())
        .await
        .unwrap();
    assert_eq!(
        activity.len(),
        6,
        "X1 .80: 6 succeeded operations must show as 6 rows without internal failover noise: {activity:?}"
    );

    // AA1 .87: Workspace active incidents MUST be empty because every workspace operation succeeded!
    let ws_incidents = state.store.workspace_active_incidents(scope).await.unwrap();
    assert_eq!(
        ws_incidents["data"].as_array().unwrap().len(),
        0,
        "AA1 .87: workspace must not see alerts when automatic failover succeeded: {ws_incidents}"
    );

    // AG1 .95/.96: Replace revoked Key B with healthy Key C -> retires old incident cleanly,
    // and saving Key C's new terms activates Key C's offer (updating existing offer revision) -> Key C serves!
    let rev_b: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id = $1")
        .bind(key_b_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (st, rep) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{key_b_id}/replace"),
        Some(json!({ "api_key": key_c, "expected_revision": rev_b })),
    )
    .await;
    assert!(st.is_success(), "{rep}");

    let open_incidents_after_replace: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM connection_incidents WHERE vendor_id = $1 AND resolved_at IS NULL",
    )
    .bind(key_b_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        open_incidents_after_replace, 0,
        "AG1 .95: replacing Key B with Key C must retire prior-revision active incidents"
    );

    let (st, terms_c) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({ "vendor_id": key_b_id, "clause_text": "这台自建服务不收取费用" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{terms_c}");
    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    let c_stage: String = sqlx::query_scalar(
        "SELECT stage FROM vendor_model_readiness WHERE vendor_id = $1 AND canonical_model_id = 'Qwen2.5-0.5B-Instruct'",
    )
    .bind(key_b_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        c_stage, "ready",
        "AG1 .96: saving new agreement on rotated Key C must reconcile to ready without offer conflict"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn al1_and_an1_block_direct_activation_of_historical_estimate_split_dim_and_rebate_clauses(
    pool: PgPool,
) {
    let an1_key = "sk-an1-test-key-0001";
    let upstream = axum::Router::new().route(
        "/v1/models",
        axum::routing::get(move |headers: HeaderMap| async move {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {an1_key}") {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            (
                StatusCode::OK,
                [("content-type", "application/json")],
                r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
            )
                .into_response()
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });

    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // Connect a single custom OpenAI-compatible endpoint.
    let (st, conn) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({
            "api_base": api_base,
            "api_key": "sk-an1-test-key-0001"
        })),
    )
    .await;
    assert!(st.is_success(), "{conn}");
    let prov_id = conn["provider_id"].as_str().unwrap().to_owned();
    let vendor_id = conn["data"]["id"].as_str().unwrap().to_owned();

    // Establish an active baseline agreement (official list 90% = 九折) via AL1 expression.
    let (st, base_saved) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": vendor_id,
            "clause_text": "按官网报价的 90%"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{base_saved}");
    let baseline_term_id = base_saved["data"]["id"].as_str().unwrap().to_owned();

    // AL1 278: preview all 4 natural expressions -> ready_to_authorize=true, discount_bps=8000.
    for phrase in [
        "按官网报价的 80%",
        "官网价的八成",
        "比官网便宜两成",
        "在官方价格基础上下浮百分之二十",
    ] {
        let (st, pv) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
            Some(json!({ "vendor_id": vendor_id, "clause_text": phrase })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{phrase}: {pv}");
        assert_eq!(pv["data"]["ready_to_authorize"], json!(true), "{phrase}: {pv}");
        assert_eq!(pv["data"]["discount_bps"], json!(8000), "{phrase}: {pv}");
    }

    // AL1 277 & AN1 287: unknown-cost & historical+unknown -> ready=false, can_save_draft=false,
    // direct POST MUST fail 400 and NEVER truncate the active baseline!
    for phrase in ["现在还没报价", "我还不知道采购价", "上个月是八折，现在不知道"] {
        let (st, pv) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
            Some(json!({ "vendor_id": vendor_id, "clause_text": phrase })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{phrase}: {pv}");
        assert_eq!(pv["data"]["ready_to_authorize"], json!(false), "{phrase}: {pv}");
        assert_eq!(pv["data"]["unknown_cost_acknowledged"], json!(true), "{phrase}: {pv}");
        assert_eq!(pv["data"]["can_save_draft"], json!(false), "{phrase}: {pv}");

        let (st_post, post_body) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms"),
            Some(json!({
                "vendor_id": vendor_id,
                "clause_text": phrase,
                "basis_kind": "discount_off_official",
                "discount_bps": 8000
            })),
        )
        .await;
        assert_eq!(st_post, StatusCode::BAD_REQUEST, "Direct POST must reject '{phrase}': {post_body}");
    }

    // AN1 288/289/290: Estimates, separate input/output dimensions, and quarterly rebate MUST
    // reject direct activation (400), preserve baseline untouched, and allow explicit draft saving.
    for phrase in [
        "暂按八折估算，以账单为准",
        "输入八折，输出按官方价收取",
        "输入八折输出原价",
        "按官网价八折，季度末再返两个点",
    ] {
        let (st, pv) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms/preview"),
            Some(json!({ "vendor_id": vendor_id, "clause_text": phrase })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{phrase}: {pv}");
        assert_eq!(pv["data"]["ready_to_authorize"], json!(false), "{phrase}: {pv}");
        assert_eq!(pv["data"]["can_save_draft"], json!(true), "{phrase}: {pv}");
        assert_eq!(pv["data"]["discount_bps"], json!(null), "{phrase}: {pv}");

        let (st_post, post_body) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_id}/terms"),
            Some(json!({
                "vendor_id": vendor_id,
                "clause_text": phrase,
                "basis_kind": "discount_off_official",
                "discount_bps": 8000
            })),
        )
        .await;
        assert_eq!(st_post, StatusCode::BAD_REQUEST, "Direct activation must reject '{phrase}': {post_body}");
    }

    // Explicit draft save for separate input/output dimensions succeeds and leaves baseline untouched.
    let (st_draft, draft_body) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_id}/terms"),
        Some(json!({
            "vendor_id": vendor_id,
            "clause_text": "输入八折，输出按官方价收取",
            "save_as_draft": true
        })),
    )
    .await;
    assert_eq!(st_draft, StatusCode::CREATED, "{draft_body}");
    assert_eq!(draft_body["data"]["status"], json!("draft"));

    // Verify original baseline agreement is STILL active with effective_until = NULL!
    let (baseline_status, baseline_until): (String, Option<String>) = sqlx::query_as(
        "SELECT status, effective_until::text FROM provider_procurement_terms WHERE id = $1::uuid",
    )
    .bind(&baseline_term_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(baseline_status, "active");
    assert_eq!(baseline_until, None, "Baseline agreement MUST NOT have been truncated!");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn ai1_and_y1_workspace_session_origin_and_exact_incident_operation_filter(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    let other_scope = state
        .store
        .create_project(scope.organization_id, "Isolated Workspace")
        .await
        .unwrap();
    let app = router(state.clone());

    // Create a vendor & route so we can record a real incident observation on incomplete ops.
    let vendor = state
        .store
        .create_vendor(niu_storage::VendorInput {
            id: Uuid::new_v4(),
            name: "AI1 Fixture Provider".into(),
            adapter: "openai".into(),
            api_base: "https://ai1.example.test/v1".into(),
            enabled: true,
            credential_ciphertext: vec![7; 48],
        })
        .await
        .unwrap();

    // 1. Record a completed workspace-session attempt (no API key, durable session_actor audit).
    let (_, session_attempt) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-session-1")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE attempts SET execution = 'confirmed_completed', session_actor = 'installation', dispatched_at = clock_timestamp(), completed_at = clock_timestamp() WHERE id = $1",
    )
    .bind(session_attempt)
    .execute(&pool)
    .await
    .unwrap();

    // 2. Record an API-key attempt so both origins are verified side-by-side.
    let (st, key_resp) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{}/keys", scope.project_id),
        Some(json!({ "name": "Dev Key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{key_resp}");
    let api_key_id: Uuid = key_resp["id"].as_str().unwrap().parse().unwrap();
    let (_, key_attempt) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-key-1")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE attempts SET api_key_id = $2, execution = 'confirmed_completed', dispatched_at = clock_timestamp(), completed_at = clock_timestamp() WHERE id = $1",
    )
    .bind(key_attempt)
    .bind(api_key_id)
    .execute(&pool)
    .await
    .unwrap();

    // 3. Record 2 genuinely incomplete operations + 1 operation observed on the incident that
    //    transparently succeeded on retry attempt #2!
    let (_, inc_fail_1) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-inc-fail-1")
        .await
        .unwrap();
    sqlx::query("UPDATE attempts SET execution = 'confirmed_not_executed', session_actor = 'installation', dispatched_at = clock_timestamp() WHERE id = $1")
        .bind(inc_fail_1)
        .execute(&pool)
        .await
        .unwrap();

    let (_, inc_fail_2) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-inc-fail-2")
        .await
        .unwrap();
    sqlx::query("UPDATE attempts SET execution = 'confirmed_not_executed', session_actor = 'installation', dispatched_at = clock_timestamp() WHERE id = $1")
        .bind(inc_fail_2)
        .execute(&pool)
        .await
        .unwrap();

    // Transparently switched operation: attempt 1 fails on incident, attempt 2 succeeds.
    let (switched_op, switched_a1) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-switched-1")
        .await
        .unwrap();
    sqlx::query("UPDATE attempts SET execution = 'confirmed_not_executed', dispatched_at = clock_timestamp() WHERE id = $1")
        .bind(switched_a1)
        .execute(&pool)
        .await
        .unwrap();
    let switched_a2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO attempts (id, organization_id, project_id, operation_id, resource_id, offer_revision, execution, usage_confidence, session_actor, dispatched_at, completed_at) \
         SELECT $1, $2, $3, $4, resource_id, offer_revision, 'confirmed_completed', 'unknown', 'installation', clock_timestamp(), clock_timestamp() \
         FROM attempts WHERE id = $5",
    )
    .bind(switched_a2)
    .bind(scope.organization_id)
    .bind(scope.project_id)
    .bind(switched_op)
    .bind(switched_a1)
    .execute(&pool)
    .await
    .unwrap();

    // Create one connection incident and attach observations for inc_fail_1, inc_fail_2, and switched_a1.
    let incident_id: i64 = sqlx::query_scalar(
        "INSERT INTO connection_incidents (vendor_id, model_alias, cause, first_observed_at, last_observed_at, observations) \
         VALUES ($1, 'qwen-test', 'authentication_rejected', clock_timestamp(), clock_timestamp(), 3) RETURNING id",
    )
    .bind(vendor.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    for att in [inc_fail_1, inc_fail_2, switched_a1] {
        sqlx::query(
            "INSERT INTO connection_incident_observations (incident_id, attempt_id, vendor_revision, model_revision, observed_at) VALUES ($1, $2, 1, 1, clock_timestamp())",
        )
        .bind(incident_id)
        .bind(att)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Verify Y1 .82: invocation_source is server-derived ('workspace_session' vs 'api_key')
    // and never leaks session_id / session_operator_id.
    let (st, all_req) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/workspaces/{}/requests", scope.project_id),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{all_req}");
    let rows = all_req["data"].as_array().unwrap();
    let sess_row = rows
        .iter()
        .find(|r| r["attempt_id"] == json!(session_attempt))
        .expect("session row present");
    assert_eq!(sess_row["invocation_source"], json!("workspace_session"));
    assert!(sess_row.get("session_id").is_none());
    assert!(sess_row.get("session_operator_id").is_none());
    let key_row = rows
        .iter()
        .find(|r| r["attempt_id"] == json!(key_attempt))
        .expect("key row present");
    assert_eq!(key_row["invocation_source"], json!("api_key"));
    assert_eq!(key_row["key_name"], json!("Dev Key"));

    // Verify AI1 266: /billing exposes workspace-local opaque incident_reference with EXACT count = 2.
    let (st, billing) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/workspaces/{}/billing", scope.project_id),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{billing}");
    let events = billing["data"]["recent_incomplete_events"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{billing}");
    assert_eq!(events[0]["incomplete_operations"], json!(2));
    let opaque_ref = events[0]["incident_reference"].as_str().unwrap();
    assert!(
        opaque_ref.starts_with("incident-") && opaque_ref.len() == "incident-".len() + 32,
        "Expected opaque workspace-local reference, got {opaque_ref}"
    );

    // Verify AI1 267: ?incident=<opaque_ref> returns EXACTLY the 2 incomplete operations
    // (excludes direct-completed AND transparently switched-succeeded!).
    let (st, filtered) = call_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/workspaces/{}/requests?incident={opaque_ref}",
            scope.project_id
        ),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{filtered}");
    assert_eq!(filtered["summary"]["request_count"], json!(2));
    let filtered_ids: Vec<&str> = filtered["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["attempt_id"].as_str())
        .collect();
    assert_eq!(filtered_ids.len(), 2);
    assert!(filtered_ids.contains(&inc_fail_1.to_string().as_str()));
    assert!(filtered_ids.contains(&inc_fail_2.to_string().as_str()));
    // AI1 268 (.109): Each incomplete request reports exact unreleased hold ("0") strictly from DB
    // and only reports subsequent_success_at when a later confirmed completion exists.
    for row in filtered["data"].as_array().unwrap() {
        assert_eq!(row["outstanding_hold_nanos"], json!("0"), "{row}");
        assert!(row["subsequent_success_at"].is_string(), "{row}");
    }

    // Tenant isolation: another workspace passing the exact same opaque_ref gets 0 rows!
    let (st, other_filtered) = call_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/workspaces/{}/requests?incident={opaque_ref}",
            other_scope.project_id
        ),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{other_filtered}");
    assert_eq!(other_filtered["summary"]["request_count"], json!(0));
    assert!(other_filtered["data"].as_array().unwrap().is_empty());

    // Invalid / sequential platform incident reference ("incident-1") is rejected with 400!
    let (st, bad) = call_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/workspaces/{}/requests?incident=incident-1",
            scope.project_id
        ),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}");

    // Empty workspace /incidents MUST return 200 (never 503 on missing column / empty rows).
    let (st, empty_inc) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/workspaces/{}/incidents", other_scope.project_id),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{empty_inc}");
    assert_eq!(empty_inc["data"], json!([]));

    // Add a second active incident on the same model (1 more incomplete op) -> merged count = 3,
    // and passing all returned incident_references MUST yield EXACTLY 3 rows!
    let vendor2 = state
        .store
        .create_vendor(niu_storage::VendorInput {
            id: Uuid::new_v4(),
            name: "AI1 Fixture Provider B".into(),
            adapter: "openai".into(),
            api_base: "https://ai1-b.example.test/v1".into(),
            enabled: true,
            credential_ciphertext: vec![8; 48],
        })
        .await
        .unwrap();
    let (_, inc2_fail_1) = state
        .store
        .prepare_gateway_attempt(scope, "qwen-test", None, "ai1-inc2-fail-1")
        .await
        .unwrap();
    sqlx::query("UPDATE attempts SET execution = 'confirmed_not_executed', session_actor = 'installation', dispatched_at = clock_timestamp() WHERE id = $1")
        .bind(inc2_fail_1)
        .execute(&pool)
        .await
        .unwrap();
    let incident2_id: i64 = sqlx::query_scalar(
        "INSERT INTO connection_incidents (vendor_id, model_alias, cause, first_observed_at, last_observed_at, observations) \
         VALUES ($1, 'qwen-test', 'authentication_rejected', clock_timestamp(), clock_timestamp(), 1) RETURNING id",
    )
    .bind(vendor2.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO connection_incident_observations (incident_id, attempt_id, vendor_revision, model_revision, observed_at) VALUES ($1, $2, 1, 1, clock_timestamp())",
    )
    .bind(incident2_id)
    .bind(inc2_fail_1)
    .execute(&pool)
    .await
    .unwrap();

    let (st, ws_inc) = call_json(
        &app,
        Method::GET,
        &format!("/api/v1/workspaces/{}/incidents", scope.project_id),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{ws_inc}");
    let inc_items = ws_inc["data"].as_array().unwrap();
    assert_eq!(inc_items.len(), 1, "{ws_inc}");
    assert_eq!(inc_items[0]["incomplete_operations"], json!(3), "{ws_inc}");
    let merged_refs: Vec<&str> = inc_items[0]["incident_references"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(merged_refs.len(), 2, "{ws_inc}");
    let joined_refs = merged_refs.join(",");
    let (st, merged_filtered) = call_json(
        &app,
        Method::GET,
        &format!(
            "/api/v1/workspaces/{}/requests?incident={joined_refs}",
            scope.project_id
        ),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{merged_filtered}");
    assert_eq!(
        merged_filtered["summary"]["request_count"],
        json!(3),
        "Merged count (3) MUST equal clicked filtered set (3): {merged_filtered}"
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL; run with scripts/test-postgres.py"]
async fn ao1_aq1_ar1_revalidation_accurate_switch_attribution_and_revocation_guards(pool: PgPool) {
    let (mut state, _) = setup_resale_state(&pool);
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    // Two independent upstream services serving the same canonical model:
    // - Service A (Star River): 1 key (always healthy)
    // - Service B (North Star): 2 keys (Key 1 & Key 2, toggled via atomics)
    let key_a = "sk-aq1-star-A111";
    let key_b1 = "sk-aq1-north-B111";
    let key_b2 = "sk-aq1-north-B222";
    let b1_revoked = Arc::new(AtomicBool::new(false));
    let b2_revoked = Arc::new(AtomicBool::new(false));
    let a_revoked = Arc::new(AtomicBool::new(false));
    let a_hits = Arc::new(AtomicUsize::new(0));
    let b1_hits = Arc::new(AtomicUsize::new(0));
    let b2_hits = Arc::new(AtomicUsize::new(0));

    let a_rev_m = a_revoked.clone();
    let a_rev_c = a_revoked.clone();
    let a_h = a_hits.clone();
    let upstream_a = Router::new()
        .route(
            "/v1/models",
            get(move |headers: HeaderMap| {
                let rev = a_rev_m.clone();
                async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    if auth != format!("Bearer {key_a}") || rev.load(Ordering::SeqCst) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(_body): Json<Value>| {
                let rev = a_rev_c.clone();
                let hits = a_h.clone();
                async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    if auth != format!("Bearer {key_a}") || rev.load(Ordering::SeqCst) {
                        return (
                            StatusCode::UNAUTHORIZED,
                            [("content-type", "application/json")],
                            r#"{"error":{"message":"key A rejected"}}"#,
                        )
                            .into_response();
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        json!({
                            "id": "chatcmpl-star-a",
                            "object": "chat.completion",
                            "created": 1700000000,
                            "model": "Qwen2.5-0.5B-Instruct",
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": "STAR_A"}, "finish_reason": "stop"}],
                            "usage": {"prompt_tokens": 42, "completion_tokens": 6, "total_tokens": 48}
                        })
                        .to_string(),
                    )
                        .into_response()
                }
            }),
        );
    let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base_a = format!("http://{}/v1", listener_a.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener_a, upstream_a).await;
    });

    let b1_rev_m = b1_revoked.clone();
    let b2_rev_m = b2_revoked.clone();
    let b1_rev_c = b1_revoked.clone();
    let b2_rev_c = b2_revoked.clone();
    let b1_h = b1_hits.clone();
    let b2_h = b2_hits.clone();
    let upstream_b = Router::new()
        .route(
            "/v1/models",
            get(move |headers: HeaderMap| {
                let r1 = b1_rev_m.clone();
                let r2 = b2_rev_m.clone();
                async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    let ok = (auth == format!("Bearer {key_b1}") && !r1.load(Ordering::SeqCst))
                        || (auth == format!("Bearer {key_b2}") && !r2.load(Ordering::SeqCst));
                    if !ok {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        r#"{"object":"list","data":[{"id":"Qwen2.5-0.5B-Instruct","object":"model"}]}"#,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(_body): Json<Value>| {
                let r1 = b1_rev_c.clone();
                let r2 = b2_rev_c.clone();
                let h1 = b1_h.clone();
                let h2 = b2_h.clone();
                async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    let tag = if auth == format!("Bearer {key_b1}") {
                        if r1.load(Ordering::SeqCst) {
                            return (
                                StatusCode::UNAUTHORIZED,
                                [("content-type", "application/json")],
                                r#"{"error":{"message":"key B1 rejected"}}"#,
                            )
                                .into_response();
                        }
                        h1.fetch_add(1, Ordering::SeqCst);
                        "NORTH_B1"
                    } else if auth == format!("Bearer {key_b2}") {
                        if r2.load(Ordering::SeqCst) {
                            return (
                                StatusCode::UNAUTHORIZED,
                                [("content-type", "application/json")],
                                r#"{"error":{"message":"key B2 rejected"}}"#,
                            )
                                .into_response();
                        }
                        h2.fetch_add(1, Ordering::SeqCst);
                        "NORTH_B2"
                    } else {
                        return StatusCode::UNAUTHORIZED.into_response();
                    };
                    (
                        StatusCode::OK,
                        [("content-type", "application/json")],
                        json!({
                            "id": format!("chatcmpl-{tag}"),
                            "object": "chat.completion",
                            "created": 1700000000,
                            "model": "Qwen2.5-0.5B-Instruct",
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": tag}, "finish_reason": "stop"}],
                            "usage": {"prompt_tokens": 42, "completion_tokens": 6, "total_tokens": 48}
                        })
                        .to_string(),
                    )
                        .into_response()
                }
            }),
        );
    let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_base_b = format!("http://{}/v1", listener_b.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener_b, upstream_b).await;
    });

    // Connect Provider A (1 key) and Provider B (2 keys)
    let (st, ca) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base_a, "api_key": key_a })),
    )
    .await;
    assert!(st.is_success(), "{ca}");
    let prov_a_id: Uuid = ca["provider_id"].as_str().unwrap().parse().unwrap();
    let vid_a: Uuid = ca["data"]["id"].as_str().unwrap().parse().unwrap();

    let (st, cb1) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base_b, "api_key": key_b1 })),
    )
    .await;
    assert!(st.is_success(), "{cb1}");
    let prov_b_id: Uuid = cb1["provider_id"].as_str().unwrap().parse().unwrap();
    let vid_b1: Uuid = cb1["data"]["id"].as_str().unwrap().parse().unwrap();

    let (st, cb2) = call_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/custom/connect",
        Some(json!({ "api_base": api_base_b, "api_key": key_b2, "provider_id": prov_b_id })),
    )
    .await;
    assert!(st.is_success(), "{cb2}");
    let vid_b2: Uuid = cb2["data"]["id"].as_str().unwrap().parse().unwrap();

    crate::vendors::discovery::reconcile_due_once(&state, "test-worker").await;

    // AR1 .116–.119 live HTTP checks on Provider A before activating paid pricing!
    let (st, rev_pv) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms/preview"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "八折已经取消" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rev_pv}");
    assert_eq!(rev_pv["data"]["ready_to_authorize"], json!(false), "{rev_pv}");
    assert_eq!(rev_pv["data"]["can_save_draft"], json!(false), "{rev_pv}");
    assert_eq!(rev_pv["data"]["discount_bps"], json!(null), "{rev_pv}");
    let (st_rev_post, _) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "八折已经取消" })),
    )
    .await;
    assert_eq!(st_rev_post, StatusCode::BAD_REQUEST, "AR1 .116 must reject revocation direct POST");

    let (st, mfg_pv) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms/preview"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "按原厂价的 80% 采购" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{mfg_pv}");
    assert_eq!(mfg_pv["data"]["ready_to_authorize"], json!(true), "{mfg_pv}");
    assert_eq!(mfg_pv["data"]["discount_bps"], json!(8000), "{mfg_pv}");

    let (st, img_pv) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms/preview"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "按官方价打八折，图片按原价" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{img_pv}");
    assert_eq!(img_pv["data"]["ready_to_authorize"], json!(false), "{img_pv}");
    assert_eq!(img_pv["data"]["can_save_draft"], json!(true), "{img_pv}");
    let (st_img_post, _) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "按官方价打八折，图片按原价" })),
    )
    .await;
    assert_eq!(st_img_post, StatusCode::BAD_REQUEST, "AR1 .118 must reject direct POST dropping image exception");

    let (st, tm_pv) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms/preview"),
        Some(json!({ "vendor_id": vid_a, "clause_text": "本月八折" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{tm_pv}");
    assert_eq!(tm_pv["data"]["ready_to_authorize"], json!(true), "{tm_pv}");
    assert!(
        tm_pv["data"]["effective_until"].is_string(),
        "AR1 .119: 本月八折 MUST resolve exclusive next-month end bound without a successor: {tm_pv}"
    );

    // Now set up paid workspace & active agreements across Provider A ($0.40/$0.80) and Provider B (zero-fee)
    // plus standard selling price ($1.00/$2.00 -> 42 in + 6 out = $0.000054).
    let org_id = state.store.create_organization("AQ1 Org").await.unwrap();
    let scope = state.store.create_project(org_id, "Default").await.unwrap();
    let (st, _) = call_json(
        &app,
        Method::PUT,
        &format!("/api/v1/organizations/{org_id}/billing/accounts/USD/policy"),
        Some(json!({ "unlimited_credit": true, "expected_revision": "0" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, ws_key) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{}/keys", scope.project_id),
        Some(json!({ "name": "aq1-key", "allowed_models": ["*"], "ttl_seconds": 3600 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let ws_token = ws_key["token"].as_str().unwrap().to_owned();

    let (st, ta) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{prov_a_id}/terms"),
        Some(json!({
            "vendor_id": vid_a,
            "clause_text": "每百万输入 Token 0.40 美元，每百万输出 Token 0.80 美元。",
            "selling_authorization": {
                "scope_type": "platform_standard",
                "scope_kind": "models",
                "models": ["Qwen2.5-0.5B-Instruct"],
                "rule_kind": "fixed_rate",
                "prompt_rate_per_million": "1.00",
                "completion_rate_per_million": "2.00"
            }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{ta}");
    for vid in [vid_b1, vid_b2] {
        let (st, tb) = call_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/{prov_b_id}/terms"),
            Some(json!({ "vendor_id": vid, "clause_text": "这台自建服务不收取费用" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{tb}");
    }
    crate::vendors::discovery::reconcile_model_readiness_once(
        &state,
        "test-worker",
        None,
        16,
        niu_storage::OperatorAuditActor::Installation,
    )
    .await;
    *state.route_registry.write().await = None;

    // Revoke Key B1 first while Provider A and Key B2 are healthy, so every request is
    // guaranteed to succeed (100% deterministic — never hits two newly-revoked keys on a
    // single 1-successor operation) until B1 is isolated.
    b1_revoked.store(true, Ordering::SeqCst);
    b1_hits.store(0, Ordering::SeqCst);
    for idx in 0..12 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {ws_token}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "Qwen2.5-0.5B-Instruct",
                            "messages": [{ "role": "user", "content": format!("isolate-b1 {idx}") }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "isolate-b1 call {idx} must succeed");
        let b1_iso: bool = sqlx::query_scalar("SELECT niu_vendor_cooldown_active($1)")
            .bind(vid_b1)
            .fetch_one(&pool)
            .await
            .unwrap();
        if b1_iso {
            break;
        }
    }

    // Now revoke Key B2 while B1 is isolated and Provider A stays healthy.
    // Send 10 live requests: all 10 MUST return 200 via Provider A, and ONLY the operations
    // that actually touched B1 or B2 may appear in their respective incidents (NEVER all 10!).
    b2_revoked.store(true, Ordering::SeqCst);
    a_hits.store(0, Ordering::SeqCst);
    b2_hits.store(0, Ordering::SeqCst);

    for idx in 0..10 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/v1/chat/completions")
                    .header("authorization", format!("Bearer {ws_token}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "Qwen2.5-0.5B-Instruct",
                            "messages": [{ "role": "user", "content": format!("burst {idx}") }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "burst call {idx} must succeed");
    }
    assert_eq!(a_hits.load(Ordering::SeqCst), 10);

    let (st, inc_resp) = call_json(&app, Method::GET, "/api/v1/admin/incidents?status=active", None).await;
    assert_eq!(st, StatusCode::OK, "{inc_resp}");
    let inc_rows = inc_resp["data"].as_array().unwrap();
    assert!(!inc_rows.is_empty(), "Expected active incident(s) for revoked Provider B keys");
    let mut sum_switched = 0i64;
    for row in inc_rows {
        let total = row["operation_impact"]["total_requests"].as_i64().unwrap();
        let switched = row["operation_impact"]["switched_succeeded"].as_i64().unwrap();
        assert!(
            total <= 2,
            "AQ1 .113: incident must NEVER pull in unrelated direct Provider A requests (got total={total}): {row}"
        );
        assert_eq!(total, switched);
        assert!(row["vendor_id"].is_string(), "AQ1 .114: incident must expose bound vendor_id: {row}");
        assert!(row["revalidation"]["next_check_at"].is_string(), "AO1 .107: isolated key must schedule revalidation: {row}");
        sum_switched += switched;
    }
    assert!(
        sum_switched <= 2,
        "AQ1 .113: total switched across B1/B2 must reflect only actual switches, not 10: {sum_switched}"
    );

    // AO1 .107: Now also revoke A (so total outage), then restore B1 ONLY on upstream without
    // replacing any key! Trigger due revalidation -> B1 recovers automatically, B2 stays isolated,
    // active B1 incident resolves via 'readiness_probe', and a fresh live call succeeds on B1!
    a_revoked.store(true, Ordering::SeqCst);
    b1_revoked.store(false, Ordering::SeqCst);
    sqlx::query("UPDATE vendor_cooldowns SET revalidation_next_check_at = clock_timestamp() - INTERVAL '1 second' WHERE vendor_id IN ($1, $2)")
        .bind(vid_b1)
        .bind(vid_b2)
        .execute(&pool)
        .await
        .unwrap();

    let claimed = crate::vendors::discovery::reconcile_isolated_credentials_once(&state, "ao1-worker").await;
    assert!(claimed >= 1, "AO1 .107: worker must claim due isolated credential(s)");

    let b1_isolated: bool = sqlx::query_scalar("SELECT niu_vendor_cooldown_active($1)")
        .bind(vid_b1)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!b1_isolated, "AO1 .107: restored Key B1 must automatically exit isolation on fresh probe proof");

    // Verify B2 (if it had been isolated during burst) stays isolated with bumped attempts!
    let b2_is_isolated: bool = sqlx::query_scalar("SELECT niu_vendor_cooldown_active($1)")
        .bind(vid_b2)
        .fetch_one(&pool)
        .await
        .unwrap();
    let b2_has_cooldown_row: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vendor_cooldowns WHERE vendor_id = $1 AND requires_recovery_evidence)")
        .bind(vid_b2)
        .fetch_one(&pool)
        .await
        .unwrap();
    if b2_has_cooldown_row {
        assert!(b2_is_isolated, "AO1 .107: still-revoked Key B2 must stay isolated");
    }

    // Isolate A manually or confirm a fresh request succeeds via automatically-recovered B1!
    sqlx::query(
        "INSERT INTO vendor_cooldowns(vendor_id, cooldown_until, isolated_credential_revision, isolation_cause, requires_recovery_evidence, isolated_at, revalidation_next_check_at) \
         SELECT id, clock_timestamp() + INTERVAL '60 seconds', credential_effective_revision, 'authentication_rejected', TRUE, clock_timestamp(), clock_timestamp() + INTERVAL '30 seconds' \
         FROM vendors WHERE id = $1 \
         ON CONFLICT (vendor_id) DO UPDATE SET cooldown_until = EXCLUDED.cooldown_until, isolated_credential_revision = EXCLUDED.isolated_credential_revision, requires_recovery_evidence = TRUE",
    )
    .bind(vid_a)
    .execute(&pool)
    .await
    .unwrap();
    *state.route_registry.write().await = None;

    b1_hits.store(0, Ordering::SeqCst);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/chat/completions")
                .header("authorization", format!("Bearer {ws_token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": "Qwen2.5-0.5B-Instruct",
                        "messages": [{ "role": "user", "content": "fresh call after AO1 recovery" }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(status, StatusCode::OK, "AO1 .107: fresh call MUST succeed on auto-recovered B1: {}", String::from_utf8_lossy(&body));
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["choices"][0]["message"]["content"], "NORTH_B1");
    assert_eq!(b1_hits.load(Ordering::SeqCst), 1);

    // -----------------------------------------------------------------------
    // 7. AV1 .127/.128 & AZ1 .135:
    //    - Already-recovered key rejects incident-scoped replace with `outcome = "already_recovered"`
    //      without mutating the credential.
    //    - Resolved incident's `first_recovered_request_at` strictly equals the post-recovery
    //      dispatched customer call (`>= resolved_at`) and NEVER borrows an older pre-outage call!
    let (res_inc_st, res_inc_body) = call_json(
        &app,
        Method::GET,
        "/api/v1/admin/incidents?status=resolved",
        None,
    )
    .await;
    assert_eq!(res_inc_st, StatusCode::OK);
    let b1_resolved = res_inc_body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["vendor_id"].as_str() == Some(&vid_b1.to_string()))
        .expect("AV1 .127: resolved incident for B1 must be listed");
    assert_eq!(
        b1_resolved["revalidation"]["state"].as_str(),
        Some("recovered"),
        "AV1 .127: resolved incident must preserve durable revalidation outcome"
    );
    assert!(
        b1_resolved["revalidation"]["last_checked_at"].is_string(),
        "AV1 .127: resolved incident must expose durable last_revalidation_at"
    );
    let rec_at_str = b1_resolved["recovered_at"].as_str().unwrap();
    let first_call_str = b1_resolved["first_recovered_request_at"]
        .as_str()
        .expect("AZ1 .135: post-recovery completed call must populate first_recovered_request_at");
    assert!(
        first_call_str >= rec_at_str,
        "AZ1 .135: first_recovered_request_at ({first_call_str}) must be >= recovered_at ({rec_at_str}), never an older pre-outage call!"
    );
    let b1_rev = b1_resolved["vendor_revision"].as_i64().unwrap();
    let b1_ref = b1_resolved["reference"].as_str().unwrap();

    // Incident-scoped replace against already-recovered B1 MUST return 200 already_recovered
    // without rotating or probing upstream.
    let (rep_st, rep_body) = call_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vid_b1}/replace"),
        Some(json!({
            "api_key": "sk-unused-candidate-after-recovery",
            "expected_revision": b1_rev,
            "require_incident_active": true,
            "incident_reference": b1_ref,
        })),
    )
    .await;
    assert_eq!(rep_st, StatusCode::OK, "AV1 .128: {rep_body}");
    assert_eq!(rep_body["outcome"].as_str(), Some("already_recovered"));
    assert!(rep_body["recovered_at"].is_string());
    assert_eq!(
        rep_body["data"]["revision"].as_i64(),
        Some(b1_rev),
        "AV1 .128: already_recovered MUST NOT bump revision or swap credential"
    );

    // `/api/v1/admin/models` MUST expose authoritative `next_check_at` from `vendor_cooldowns`
    // for isolated vendor A and `last_revalidation_outcome = "recovered"` for B1.
    let (models_st, models_body) = call_json(&app, Method::GET, "/api/v1/admin/models", None).await;
    assert_eq!(models_st, StatusCode::OK);
    let qwen_model = models_body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["canonical_model_id"].as_str() == Some("Qwen2.5-0.5B-Instruct"))
        .expect("Qwen model must exist in admin models");
    let sources = qwen_model["sources"].as_array().unwrap();
    let src_b1 = sources
        .iter()
        .find(|s| s["vendor_id"].as_str() == Some(&vid_b1.to_string()))
        .expect("B1 source must exist");
    assert_eq!(
        src_b1["last_revalidation_outcome"].as_str(),
        Some("recovered"),
        "AV1 .127: admin models source must surface durable recovery outcome"
    );
    let src_a = sources
        .iter()
        .find(|s| s["vendor_id"].as_str() == Some(&vid_a.to_string()))
        .expect("A source must exist");
    assert!(
        src_a["next_check_at"].is_string(),
        "AV1 .127: isolated source A must expose authoritative revalidation_next_check_at: {src_a}"
    );
}
