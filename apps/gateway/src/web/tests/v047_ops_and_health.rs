use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Method,
};
use std::sync::atomic::{AtomicU16, Ordering};

const ADMIN_TOKEN: &str = "niu-test-admin-token-that-is-long-1234";

fn test_cipher() -> Arc<crate::vendors::crypto::CredentialCipher> {
    Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "v047-ops-health-test-secret-at-least-32-chars",
        )
        .unwrap(),
    )
}

async fn admin_json(app: &Router, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {ADMIN_TOKEN}"))
        .header("content-type", "application/json");
    let payload = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let resp = app
        .clone()
        .oneshot(builder.body(payload).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn api_json(
    app: &Router,
    method: Method,
    path: &str,
    bearer: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = bearer {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let payload = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let resp = app
        .clone()
        .oneshot(builder.body(payload).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

/// Verifies Pillar 1 (zero-downtime key rotation via PUT /api/v1/admin/providers/connections/{id})
/// AND Pillar 2 (per-model upstream 403/404 health isolation, admin probe/list/clear endpoints,
/// honest `callable` on `/catalog/v1/models`, `/v1/models`, `/v1/models/{*id}`, `/api/v1/models`,
/// routing pool failover skipping unhealthy models, and live 2xx self-healing).
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn v047_key_rotation_and_per_model_health_lifecycle(pool: PgPool) {
    // Shared atomic controlling mock HTTP status for `us-blocked-model` (403 -> 200 -> 404).
    let us_model_status = Arc::new(AtomicU16::new(403));
    let us_status_for_mock = us_model_status.clone();

    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let status_atom = us_status_for_mock.clone();
            async move {
                use axum::response::IntoResponse;
                let model = body
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if model == "anthropic/claude-blocked" {
                    let code = status_atom.load(Ordering::SeqCst);
                    if code == 403 {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({
                                "error": {
                                    "message": "The request is prohibited due to a violation of provider Terms Of Service.",
                                    "code": 403
                                }
                            })),
                        )
                            .into_response();
                    }
                    if code == 404 {
                        return (
                            StatusCode::NOT_FOUND,
                            Json(json!({
                                "error": {
                                    "message": "No endpoints found for anthropic/claude-blocked.",
                                    "code": 404
                                }
                            })),
                        )
                            .into_response();
                    }
                }
                (
                    StatusCode::OK,
                    Json(json!({
                        "id": format!("chatcmpl-{model}"),
                        "object": "chat.completion",
                        "created": 1700000000,
                        "model": model,
                        "choices": [{
                            "index": 0,
                            "message": {"role": "assistant", "content": format!("ok-from-{model}")},
                            "finish_reason": "stop"
                        }],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 4, "total_tokens": 14}
                    })),
                )
                    .into_response()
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
    state.vendor_cipher = Some(test_cipher());
    let app = router(state.clone());

    // Create a commercial Provider + API key connection.
    let (status, provider_resp) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        json!({"name": "OpenRouter Fixture"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{provider_resp}");
    let provider_id: Uuid = provider_resp["data"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    let (status, vendor_resp) = admin_json(
        &app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        json!({
            "name": "OR Primary Key",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "sk-or-v1-initial-key-value",
            "supplier_id": provider_id
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor_resp}");
    let vendor_id: Uuid = vendor_resp["data"]["id"].as_str().unwrap().parse().unwrap();
    let vendor_rev = vendor_resp["data"]["revision"].as_i64().unwrap();

    // Register two commercial models on the SAME API key: one blocked (403), one healthy (200).
    for (alias, upstream_model) in [
        ("openrouter/claude-blocked", "anthropic/claude-blocked"),
        ("openrouter/qwen-healthy", "qwen/qwen3-healthy"),
    ] {
        let (st, m) = admin_json(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
            json!({
                "alias": alias,
                "upstream_model": upstream_model,
                "public_catalog": true,
                "enabled": true,
                "capabilities": {"supports_tool_calls": true}
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{m}");

        // Publish active commercial offer and authorize it.
        let offer_rev = state
            .store
            .publish_provider_offer(
                provider_id,
                &niu_storage::ProviderOfferInput {
                    model_alias: alias.into(),
                    currency: "USD".into(),
                    prompt_rate: "100000000".into(),
                    completion_rate: "200000000".into(),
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
        .fetch_one(&pool)
        .await
        .unwrap();
        let (st, auth_resp) = admin_json(
            &app,
            Method::PUT,
            &format!("/api/v1/admin/providers/{provider_id}/offers/{offer_id}/authorization"),
            json!({"rate_revision": offer_rev}),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{auth_resp}");

        // Publish matching USD standard retail price.
        let (st, price_resp) = admin_json(
            &app,
            Method::POST,
            "/api/v1/admin/pricing/standard-prices",
            json!({
                "model_alias": alias,
                "currency": "USD",
                "expected_version": "0",
                "schedule": {
                    "kind": "text",
                    "prompt_rate": "200000000",
                    "completion_rate": "400000000",
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null,
                    "context_tiers": [],
                    "minimum_charge_nanos": "0",
                    "request_fee_nanos": "0"
                },
                "idempotency_key": Uuid::new_v4().to_string(),
                "reason": "v0.4.7 integration test"
            }),
        )
        .await;
        assert!(
            st.is_success(),
            "standard-prices publish failed ({st}): {price_resp}"
        );
    }

    // Create a workspace API key with credit balance.
    let scope = state.store.default_workspace().await.unwrap();
    state
        .store
        .create_budget(scope, "USD", 10_000_000_000)
        .await
        .unwrap();
    let issued = state
        .store
        .issue_key(scope, "v047 test key", &["*".into()], 3600)
        .await
        .unwrap();

    // Create a platform routing pool (`smart-chat`) preferring `openrouter/claude-blocked` (priority 20)
    // with fallback `openrouter/qwen-healthy` (priority 10).
    let (st, pool_resp) = admin_json(
        &app,
        Method::PUT,
        "/api/v1/admin/routing",
        json!({
            "alias": "smart-chat",
            "display_name": "Smart Chat Pool",
            "organization_id": null,
            "public_catalog": true,
            "enabled": true,
            "billing_mode": "candidate_tariff",
            "expected_revision": 0,
            "candidates": [
                {"alias": "openrouter/claude-blocked", "priority": 20, "weight": 100, "enabled": true},
                {"alias": "openrouter/qwen-healthy", "priority": 10, "weight": 100, "enabled": true}
            ]
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{pool_resp}");

    // Also create a workspace routing pool (`pool/ws-smart`) with the same candidate order.
    let (st, ws_pool_resp) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/workspaces/{}/routing/ws-smart", scope.project_id),
        json!({
            "slug": "ws-smart",
            "name": "Workspace Smart Pool",
            "description": "v0.4.7 health failover test",
            "enabled": true,
            "revision": 0,
            "candidates": [
                {"alias": "openrouter/claude-blocked", "priority": 20, "weight": 100, "enabled": true},
                {"alias": "openrouter/qwen-healthy", "priority": 10, "weight": 100, "enabled": true}
            ],
            "rules": [],
            "default_action": "candidates"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{ws_pool_resp}");

    // 1. Verify BOTH models start callable on /catalog/v1/models.
    let (st, catalog_before) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let before_ids: Vec<&str> = catalog_before["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(before_ids.contains(&"openrouter/claude-blocked"));
    assert!(before_ids.contains(&"openrouter/qwen-healthy"));

    // 2. Direct PUT api_key overwrite on an active connection MUST be rejected (409 safe_key_rotation_required)
    //    so invalid keys or preserve_active_offers=true can never bypass candidate verification or launder health!
    let (st, rotate_resp) = admin_json(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/connections/{vendor_id}"),
        json!({
            "name": "OR Primary Key",
            "api_base": format!("http://{address}/v1"),
            "enabled": true,
            "api_key": "sk-or-v1-invalid-unverified-bypass",
            "preserve_active_offers": true,
            "expected_revision": vendor_rev
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{rotate_resp}");
    assert_eq!(
        rotate_resp["error"]["code"],
        json!("safe_key_rotation_required")
    );
    let (st, catalog_after_rejected_put) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let after_rotate_ids: Vec<&str> = catalog_after_rejected_put["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(after_rotate_ids.contains(&"openrouter/claude-blocked"));
    assert!(after_rotate_ids.contains(&"openrouter/qwen-healthy"));

    // 3. Pillar 2: Empty POST /health must be rejected (400 probe_budget_required) with 0 spend;
    //    explicitly budgeted & idempotent POST /health runs bounded probes and settles expenses.
    let (st, rejected_probe) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{rejected_probe}");
    assert_eq!(
        rejected_probe["error"]["code"],
        json!("probe_budget_required")
    );
    let expenses_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM platform_probe_expenses")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        expenses_before, 0,
        "unauthorized POST /health must not record probe expenses"
    );

    let probe_idem = Uuid::new_v4();
    let (st, probe_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        json!({
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": probe_idem
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{probe_resp}");
    assert_eq!(probe_resp["data"]["replayed"], json!(false));
    assert_eq!(probe_resp["data"]["probed"], json!(2));
    assert_eq!(probe_resp["data"]["healthy"], json!(1));
    assert_eq!(probe_resp["data"]["unhealthy"], json!(1));
    let expenses_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM platform_probe_expenses")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        expenses_after >= 1,
        "authorized POST /health must record probe expense"
    );

    // Replaying the same idempotency_key with identical parameters returns cached receipt without extra spend.
    let (st, replayed_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        json!({
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": probe_idem
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{replayed_resp}");
    assert_eq!(replayed_resp["data"]["replayed"], json!(true));
    let expenses_after_replay: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM platform_probe_expenses")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(expenses_after_replay, expenses_after);

    // Reusing the same idempotency_key for a different model target must be rejected with 409.
    let (st, mismatch_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        json!({
            "aliases": ["openrouter/qwen-healthy"],
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": probe_idem
        }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{mismatch_resp}");

    // Verify GET .../health returns both statuses.
    let (st, list_health) = admin_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{list_health}");
    let entries = list_health["data"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0]["model_alias"],
        json!("openrouter/claude-blocked")
    );
    assert_eq!(entries[0]["status"], json!("refused"));
    assert_eq!(entries[0]["http_status"], json!(403));
    assert_eq!(entries[0]["active_unhealthy"], json!(true));
    assert_eq!(entries[1]["model_alias"], json!("openrouter/qwen-healthy"));
    assert_eq!(entries[1]["status"], json!("healthy"));
    assert_eq!(entries[1]["active_unhealthy"], json!(false));

    // Cooldown expiry alone MUST NOT restore callable status; model remains awaiting_verification.
    sqlx::query(
        "UPDATE vendor_model_health \
         SET unhealthy_until = now() - interval '2 minutes', \
             last_failure_at = now() - interval '3 minutes' \
         WHERE vendor_id = $1 AND model_alias = 'openrouter/claude-blocked'",
    )
    .bind(vendor_id)
    .execute(&pool)
    .await
    .unwrap();
    let (st, list_expired) = admin_json(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{list_expired}");
    let expired_blocked = list_expired["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["model_alias"] == "openrouter/claude-blocked")
        .unwrap();
    assert_eq!(expired_blocked["active_unhealthy"], json!(true));
    assert_eq!(expired_blocked["awaiting_verification"], json!(true));

    // 4. Honest `callable`: blocked model stays hidden from /catalog/v1/models, /v1/models, and /v1/models/{id},
    //    even after cooldown expiry, while healthy sibling model on the SAME API key stays callable!
    let (st, catalog_probed) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let probed_ids: Vec<&str> = catalog_probed["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(
        !probed_ids.contains(&"openrouter/claude-blocked"),
        "blocked model must vanish from /catalog/v1/models even after backoff expires: {probed_ids:?}"
    );
    assert!(
        probed_ids.contains(&"openrouter/qwen-healthy"),
        "healthy sibling on same key must stay callable: {probed_ids:?}"
    );

    let (st, v1_models) = api_json(
        &app,
        Method::GET,
        "/v1/models",
        Some(&issued.token),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let v1_ids: Vec<&str> = v1_models["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(!v1_ids.contains(&"openrouter/claude-blocked"));
    assert!(v1_ids.contains(&"openrouter/qwen-healthy"));

    let (st, _) = api_json(
        &app,
        Method::GET,
        "/v1/models/openrouter/claude-blocked",
        Some(&issued.token),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Admin /api/v1/models?include_uncallable=true surfaces the exact readiness issue.
    let (st, admin_models) = admin_json(
        &app,
        Method::GET,
        "/api/v1/models?include_uncallable=true",
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let blocked_entry = admin_models["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "openrouter/claude-blocked")
        .expect("blocked model visible with include_uncallable=true");
    assert_eq!(blocked_entry["callable"], json!(false));
    assert_eq!(
        blocked_entry["readiness_issues"],
        json!(["upstream_refused"])
    );

    // 5. Both platform routing pool (`smart-chat`) AND workspace pool (`pool/ws-smart`)
    //    automatically skip the unhealthy primary and route to `qwen-healthy`!
    for pool_model in ["smart-chat", "pool/ws-smart"] {
        let (st, pool_chat) = api_json(
            &app,
            Method::POST,
            "/v1/chat/completions",
            Some(&issued.token),
            json!({
                "model": pool_model,
                "messages": [{"role": "user", "content": "hi"}]
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{pool_model}: {pool_chat}");
        assert_eq!(
            pool_chat["choices"][0]["message"]["content"],
            json!("ok-from-qwen/qwen3-healthy"),
            "{pool_model} must route to healthy fallback"
        );
    }

    // 6. Evidence-only recovery: direct customer calls fail closed while isolated;
    //    once upstream recovers (200), a budgeted POST /health probe restores callable status.
    us_model_status.store(200, Ordering::SeqCst);
    let (st, recover_resp) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        json!({
            "aliases": ["openrouter/claude-blocked"],
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": Uuid::new_v4()
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{recover_resp}");
    assert_eq!(recover_resp["data"]["healthy"], json!(1));
    let (st, healed_chat) = api_json(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&issued.token),
        json!({
            "model": "openrouter/claude-blocked",
            "messages": [{"role": "user", "content": "hi"}]
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{healed_chat}");
    let (st, catalog_healed) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let healed_ids: Vec<&str> = catalog_healed["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(
        healed_ids.contains(&"openrouter/claude-blocked"),
        "verified recovery probe must restore model into /catalog/v1/models"
    );

    // 7. Live passive 404 detection + DELETE /health MUST be rejected (409 verification_evidence_required)!
    us_model_status.store(404, Ordering::SeqCst);
    let (st, _) = api_json(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(&issued.token),
        json!({
            "model": "openrouter/claude-blocked",
            "messages": [{"role": "user", "content": "hi"}]
        }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, admin_after_404) = admin_json(
        &app,
        Method::GET,
        "/api/v1/models?include_uncallable=true",
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let not_found_entry = admin_after_404["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "openrouter/claude-blocked")
        .unwrap();
    assert_eq!(not_found_entry["callable"], json!(false));
    assert_eq!(
        not_found_entry["readiness_issues"],
        json!(["upstream_model_not_found"])
    );

    // Manual DELETE .../health without new valid execution evidence MUST be rejected (409).
    let (st, clear_resp) = admin_json(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        Value::Null,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{clear_resp}");
    assert_eq!(
        clear_resp["error"]["code"],
        json!("verification_evidence_required")
    );
    let (st, catalog_still_isolated) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let still_isolated_ids: Vec<&str> = catalog_still_isolated["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(
        !still_isolated_ids.contains(&"openrouter/claude-blocked"),
        "rejected manual DELETE /health must leave isolated model excluded"
    );

    // A platform probe has no customer attempt. An open incident must not
    // roll back the model health update when recording the probe evidence.
    sqlx::query(
        "INSERT INTO connection_incidents
            (vendor_id, model_alias, cause, first_observed_at, last_observed_at)
         VALUES ($1, 'openrouter/claude-blocked', 'authentication_rejected', now(), now())
         ON CONFLICT DO NOTHING",
    )
    .bind(vendor_id)
    .execute(&pool)
    .await
    .unwrap();

    // Recover legitimately via budgeted probe once upstream serves 200 again.
    us_model_status.store(200, Ordering::SeqCst);
    let (st, final_recover) = admin_json(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{vendor_id}/health"),
        json!({
            "aliases": ["openrouter/claude-blocked"],
            "probe_budget_authorized": true,
            "probe_budget_cap_nanos": 2_000_000,
            "idempotency_key": Uuid::new_v4()
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{final_recover}");
    assert_eq!(final_recover["data"]["healthy"], json!(1));
    let resolved: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM connection_incidents
          WHERE vendor_id = $1 AND model_alias = 'openrouter/claude-blocked'
            AND cause = 'authentication_rejected' AND resolved_at IS NOT NULL
            AND recovery_attempt_id IS NULL AND recovery_probe_job_id::text = $2)",
    )
    .bind(vendor_id)
    .bind(final_recover["data"]["job_id"].as_str().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(resolved);
    let (st, catalog_restored) =
        api_json(&app, Method::GET, "/catalog/v1/models", None, Value::Null).await;
    assert_eq!(st, StatusCode::OK);
    let restored_ids: Vec<&str> = catalog_restored["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(restored_ids.contains(&"openrouter/claude-blocked"));

    upstream_task.abort();
}
