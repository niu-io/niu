use super::*;
use axum::body::{Body, to_bytes};
use niu_storage::{OperatorAuditActor, OperatorRole, OperatorScope};

async fn request(
    app: &Router,
    path: &str,
    token: Option<&str>,
    origin: Option<&str>,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if let Some(origin) = origin {
        builder = builder.header("origin", origin);
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    (
        status,
        headers,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn agent_connection_requires_scoped_explicit_browser_approval(pool: PgPool) {
    let store_pool = pool.clone();
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Connect owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let viewer = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Connect viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, headers, created) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name":"DeepSeek Harness", "capabilities":["activity:read"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(headers["cache-control"], "no-store");
    assert!(created.get("token").is_none());
    let code = created["user_code"].as_str().unwrap();
    let path = format!("/api/v1/auth/agents/{code}");
    let decision = json!({"approve":true,"organization_id":scope.organization_id,"workspace_id":scope.project_id,"allowed_models":["*"],"ttl_seconds":3600,"invocation_allowed":false});
    assert_eq!(
        request(
            &app,
            &path,
            None,
            Some("https://niu.example.test"),
            decision.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &app,
            &path,
            Some(&viewer.token),
            Some("https://niu.example.test"),
            decision.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            &path,
            Some(&owner.token),
            Some("https://evil.example"),
            decision.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&app, &path, Some(&owner.token), None, decision.clone())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let exchange = json!({"device_secret":created["device_secret"]});
    assert_eq!(
        request(
            &app,
            "/api/v1/auth/agents/token",
            None,
            None,
            exchange.clone()
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let mut unrequested = decision.clone();
    unrequested["capabilities"] = json!(["pools:write"]);
    assert_eq!(
        request(
            &app,
            &path,
            Some(&owner.token),
            Some("https://niu.example.test"),
            unrequested
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(
            &app,
            &path,
            Some(&owner.token),
            Some("https://niu.example.test"),
            decision
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    sqlx::query("UPDATE agent_authorizations SET next_poll_at=clock_timestamp()-interval '1 second' WHERE user_code=$1").bind(code).execute(&store_pool).await.unwrap();
    let (status, headers, result) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        exchange.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    let principal = store
        .authenticate(result["token"].as_str().unwrap())
        .await
        .unwrap();
    assert!(
        store
            .agent_key_capabilities(scope, principal.key_id())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(principal.scope().project_id, scope.project_id);
    assert_eq!(
        request(&app, "/api/v1/auth/agents/token", None, None, exchange)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn named_agent_grant_does_not_expand_when_workspace_models_are_added(pool: PgPool) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Named grant owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());
    let (status, _, created) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name":"Codex"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = created["user_code"].as_str().unwrap();
    let (status, _, _) = request(&app, &format!("/api/v1/auth/agents/{code}"), Some(&owner.token),
        Some("https://niu.example.test"), json!({"approve":true,"organization_id":scope.organization_id,
            "workspace_id":scope.project_id,"allowed_models":["fast"],"ttl_seconds":3600,"invocation_allowed":true,
            "invocation_protocols":["chat","responses","messages","content","decisions","embeddings","video"]})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, exchanged) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret":created["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = exchanged["token"].as_str().unwrap();
    let existing = state.config.models["fast"].clone();
    Arc::make_mut(&mut state.config)
        .models
        .insert("later-model".into(), existing);
    let app = router(state);
    let principal = store.authenticate(token).await.unwrap();
    assert!(principal.invocation_allowed());
    assert!(principal.allows_model("fast"));
    assert!(!principal.allows_model("later-model"));
    let catalog = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/v1/models?organization_id={}&project_id={}",
                    scope.organization_id, scope.project_id
                ))
                .header("authorization", format!("Bearer {}", owner.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(catalog.status(), StatusCode::OK);
    let catalog: Value =
        serde_json::from_slice(&to_bytes(catalog.into_body(), 65536).await.unwrap()).unwrap();
    assert!(
        catalog["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|model| model["id"] == "later-model")
    );
    for path in ["/v1/key", "/v1/models"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let data: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
        if path == "/v1/models" {
            assert!(
                data["data"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|model| model["id"] != "later-model")
            );
        } else {
            assert!(data.to_string().contains("fast"));
            assert!(!data.to_string().contains("later-model"));
        }
    }
    let (status, _, denied) = request(
        &app,
        "/v1/chat/completions",
        Some(token),
        None,
        json!({"model":"later-model","messages":[{"role":"user","content":"Must not execute"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{denied}");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn approval_requires_explicit_paid_switch_and_freezes_task_and_interfaces(pool: PgPool) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Explicit approval owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, _, created) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({
            "client_name": "Codex",
            "capabilities": ["pools:read"],
            "task": "  Review the current routing policy  "
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = created["user_code"].as_str().unwrap();
    let path = format!("/api/v1/auth/agents/{code}");
    let view = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&path)
                .header("authorization", format!("Bearer {}", owner.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(view.status(), StatusCode::OK);
    let view: Value =
        serde_json::from_slice(&to_bytes(view.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(
        view["data"]["task"],
        json!("Review the current routing policy")
    );
    assert_eq!(view["data"]["capabilities"], json!(["pools:read"]));
    // A paid grant must never be inferred from omission.
    let base = json!({
        "approve": true,
        "organization_id": scope.organization_id,
        "workspace_id": scope.project_id,
        "allowed_models": ["fast"],
        "ttl_seconds": 3600,
        "invocation_protocols": ["chat"]
    });
    let (status, _, body) = request(
        &app,
        &path,
        Some(&owner.token),
        Some("https://niu.example.test"),
        base.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("paid model calls"), "{body}");
    // Paid approval also requires an explicit interface list.
    let mut omitted = base.clone();
    omitted["invocation_allowed"] = json!(true);
    omitted
        .as_object_mut()
        .unwrap()
        .remove("invocation_protocols");
    let (status, _, body) = request(
        &app,
        &path,
        Some(&owner.token),
        Some("https://niu.example.test"),
        omitted,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("model interfaces"), "{body}");
    // An empty interface set cannot silently become all interfaces.
    let mut invalid = base.clone();
    invalid["invocation_allowed"] = json!(true);
    invalid["invocation_protocols"] = json!([]);
    assert_eq!(
        request(
            &app,
            &path,
            Some(&owner.token),
            Some("https://niu.example.test"),
            invalid
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut granted = base;
    granted["invocation_allowed"] = json!(true);
    assert_eq!(
        request(
            &app,
            &path,
            Some(&owner.token),
            Some("https://niu.example.test"),
            granted
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (status, _, exchanged) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret": created["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = exchanged["token"].as_str().unwrap();
    let key_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_response.status(), StatusCode::OK);
    let key: Value =
        serde_json::from_slice(&to_bytes(key_response.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(key["data"]["invocation_allowed"], json!(true));
    assert_eq!(key["data"]["invocation_protocols"], json!(["chat"]));
    assert_eq!(key["data"]["allowed_models"], json!(["fast"]));
    // The approved chat interface passes the invocation guard (then fails on
    // the unapproved model), while other interfaces are refused truthfully.
    let (status, _, denied) = request(
        &app,
        "/v1/chat/completions",
        Some(token),
        None,
        json!({"model":"not-granted","messages":[{"role":"user","content":"Must not execute"}]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{denied}");
    let (status, _, denied) = request(
        &app,
        "/v1/embeddings",
        Some(token),
        None,
        json!({"model":"fast","input":"must not embed"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied}");
    assert_eq!(denied["error"]["type"], "invocation_not_authorized");
    assert!(denied.to_string().contains("interface"), "{denied}");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn management_connection_denies_all_inference_protocols_before_execution(pool: PgPool) {
    let db = pool.clone();
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Management owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());
    let (status, _, created) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name":"Codex","capabilities":["pools:read","pools:write","evaluations:read","events:read"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = created["user_code"].as_str().unwrap();
    let (status, _, _) = request(&app, &format!("/api/v1/auth/agents/{code}"), Some(&owner.token),
        Some("https://niu.example.test"), json!({"approve":true,"organization_id":scope.organization_id,
            "workspace_id":scope.project_id,"allowed_models":["*"],"ttl_seconds":3600,"invocation_allowed":false,
            "capabilities":["pools:read","pools:write","evaluations:read","events:read"],
            "invocation_protocols":["chat","responses","messages","content","decisions","embeddings","video"]})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, exchanged) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret":created["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let initial_token = exchanged["token"].as_str().unwrap();
    let principal = store.authenticate(initial_token).await.unwrap();
    assert!(!principal.invocation_allowed());
    assert!(
        store
            .agent_key_has_capability(scope, principal.key_id(), "pools:read")
            .await
            .unwrap()
    );
    let baseline_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {initial_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(baseline_response.status(), StatusCode::OK);
    let baseline: Value = serde_json::from_slice(
        &to_bytes(baseline_response.into_body(), 16384)
            .await
            .unwrap(),
    )
    .unwrap();
    let baseline_key = &baseline["data"];
    let baseline_expiry = baseline_key["expires_at_ms"].as_i64().unwrap();
    assert_eq!(baseline_key["invocation_allowed"], json!(false));
    assert_eq!(baseline_key["allowed_models"], json!(["*"]));
    assert_eq!(
        baseline_key["management_capabilities"],
        json!([
            "evaluations:read",
            "events:read",
            "pools:read",
            "pools:write"
        ])
    );
    let (status, _, rotated) = request(
        &app,
        &format!(
            "/api/v1/workspaces/{}/keys/{}/rotate",
            scope.project_id,
            principal.key_id()
        ),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "key rotation failed: {rotated}"
    );
    let token = rotated["token"].as_str().unwrap();
    let replacement = store.authenticate(token).await.unwrap();
    // Independent storage read for the fields the API cannot infer from a
    // replacement secret: absolute expiry and spending root stay unchanged.
    let lineage: (bool, bool) = sqlx::query_as(
        "SELECT o.expires_at=r.expires_at,o.spending_root_id=r.spending_root_id FROM api_keys o JOIN api_keys r ON r.id=$2 WHERE o.id=$1",
    )
    .bind(principal.key_id())
    .bind(replacement.key_id())
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(lineage.0, "rotation changed the original absolute expiry");
    assert!(lineage.1, "rotation changed the spending root");
    let old_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {initial_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_response.status(), StatusCode::UNAUTHORIZED);
    assert!(store.platform_currency().await.unwrap().is_none());
    // Actual inference still needs funding and dispatch authority: an
    // invocation-disabled management credential must not reach upstream before
    // the installation has a payment or funding prerequisite.
    let (status, _, body) = request(
        &app,
        "/v1/chat/completions",
        Some(token),
        None,
        json!({
            "model": "fast",
            "messages": [{"role": "user", "content": "Do not execute before funding"}]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["type"], "payment_setup_required");
    assert_eq!(state.requests.load(std::sync::atomic::Ordering::Relaxed), 0);
    for path in [
        "/v1/key",
        "/v1/models",
        "/v1/routing",
        "/v1/evaluations",
        "/v1/events",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "unfunded discovery {path}"
        );
        if path == "/v1/key" {
            let inspected: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 16384).await.unwrap())
                    .unwrap();
            assert_eq!(inspected["data"]["invocation_allowed"], json!(false));
            assert_eq!(
                inspected["data"]["expires_at_ms"].as_i64().unwrap(),
                baseline_expiry,
                "rotation must not renew the absolute expiry"
            );
            assert_eq!(
                inspected["data"]["allowed_models"],
                baseline_key["allowed_models"]
            );
            assert_eq!(
                inspected["data"]["management_capabilities"],
                json!([
                    "evaluations:read",
                    "events:read",
                    "pools:read",
                    "pools:write"
                ])
            );
        }
    }
    // Revoked and unknown credentials stay rejected on the same exempt routes;
    // a funding bypass is not an authentication bypass.
    for credential in [initial_token, "unknown-credential-fixture"] {
        for path in [
            "/v1/key",
            "/v1/models",
            "/v1/routing",
            "/v1/evaluations",
            "/v1/events",
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header("authorization", format!("Bearer {credential}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "invalid credential {path}"
            );
        }
    }
    let put_routing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/v1/routing/assistant")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "slug": "assistant",
                        "name": "Assistant",
                        "description": "Managed after key rotation",
                        "enabled": true,
                        "revision": 0,
                        "candidates": [{"alias": "fast", "priority": 100, "weight": 1, "enabled": true}],
                        "rules": [],
                        "default_action": "candidates"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_routing.status(), StatusCode::OK);
    let unapproved = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/v1/evaluations/unapproved")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "slug": "unapproved", "name": "Unapproved write",
                        "task": "Assess an answer", "rubric": "The answer is relevant",
                        "protocol": "chat", "revision": 0,
                        "samples": [{"reference": "sample-one", "request_sha256": "a".repeat(64)}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unapproved.status(), StatusCode::FORBIDDEN);
    let ordinary = store
        .issue_key(scope, "Inference only", &["*".into()], 3600)
        .await
        .unwrap();
    // An ordinary inference key may still inspect itself and discover models;
    // it must not acquire the delegated management resources above.
    for path in ["/v1/key", "/v1/models"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("authorization", format!("Bearer {}", ordinary.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "ordinary inference key {path}"
        );
    }
    for path in ["/v1/routing", "/v1/evaluations", "/v1/events"] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("authorization", format!("Bearer {}", ordinary.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "ordinary key {path}"
        );
    }
    // Revoking the current approver removes delegated management authority from
    // the replacement while leaving the credential itself valid for discovery.
    store
        .revoke_operator(owner.operator_id, OperatorAuditActor::Installation)
        .await
        .unwrap();
    let revoked_approver = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked_approver.status(), StatusCode::OK);
    let revoked_view: Value =
        serde_json::from_slice(&to_bytes(revoked_approver.into_body(), 16384).await.unwrap())
            .unwrap();
    assert_eq!(
        revoked_view["data"]["management_capabilities"],
        json!([]),
        "revoking the approver must stop delegated management authority"
    );
    assert_eq!(
        revoked_view["data"]["expires_at_ms"].as_i64().unwrap(),
        baseline_expiry
    );
    let denied_after_revocation = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/v1/routing/after-revocation")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "slug": "after-revocation",
                        "name": "After revocation",
                        "description": "Must not be written",
                        "enabled": true,
                        "revision": 0,
                        "candidates": [{"alias": "fast", "priority": 100, "weight": 1, "enabled": true}],
                        "rules": [],
                        "default_action": "candidates"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied_after_revocation.status(), StatusCode::FORBIDDEN);
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let app = router(state);
    for path in [
        "/v1/chat/completions",
        "/v1/responses",
        "/v1/messages",
        "/v1/embeddings",
        "/v1beta/models/test:generateContent",
        "/v1/decisions",
        "/v1/video/jobs",
    ] {
        let (status, _, body) =
            request(&app, path, Some(token), None, json!({"model":"test"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
        assert!(body.to_string().contains("invocation"), "{path}: {body}");
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn universal_clients_and_narrowed_capabilities_are_enforced(pool: PgPool) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Universal client owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, _, _) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name": "   "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, created) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({
            "client_name": " Cursor ",
            "capabilities": ["pools:read", "pools:write", "evaluations:read"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let code = created["user_code"].as_str().unwrap();
    let (status, _, _) = request(
        &app,
        &format!("/api/v1/auth/agents/{code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": 3600,
            "invocation_allowed": false,
            "invocation_protocols": ["decisions"],
            "capabilities": ["pools:read", "evaluations:read"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, exchanged) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret": created["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = exchanged["token"].as_str().unwrap();
    let key_view = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_view.status(), StatusCode::OK);
    let data: Value =
        serde_json::from_slice(&to_bytes(key_view.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(
        data["data"]["management_capabilities"],
        json!(["pools:read", "evaluations:read"])
    );
    let denied_write = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/v1/routing/narrowed-out")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "slug": "narrowed-out",
                        "name": "Narrowed out",
                        "description": "Must be rejected",
                        "enabled": true,
                        "revision": 0,
                        "candidates": [{"alias": "fast", "priority": 100, "weight": 1, "enabled": true}],
                        "rules": [],
                        "default_action": "candidates"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied_write.status(), StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn agent_authorization_supports_long_and_non_expiring_lifetimes_with_all_models(
    pool: PgPool,
) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Long lifetime owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);

    // 1. Omitting ttl_seconds must still fail validation; exceeding 365 days must fail validation.
    let (status, _, created_bad) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name": "Antigravity"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let bad_code = created_bad["user_code"].as_str().unwrap();

    let (status, _, _) = request(
        &app,
        &format!("/api/v1/auth/agents/{bad_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "invocation_allowed": true,
            "invocation_protocols": ["chat"]
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "omitted ttl_seconds must fail"
    );

    let (status, _, _) = request(
        &app,
        &format!("/api/v1/auth/agents/{bad_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": 31_536_001,
            "invocation_allowed": true,
            "invocation_protocols": ["chat"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "ttl > 365 days must fail");

    // 2. 30-day default lifetime with wildcard ["*"] and invocation_allowed=true succeeds.
    let (status, _, _) = request(
        &app,
        &format!("/api/v1/auth/agents/{bad_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": 2_592_000,
            "invocation_allowed": true,
            "invocation_protocols": ["chat", "responses", "messages", "content", "decisions", "embeddings", "video"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, exchanged_30d) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret": created_bad["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token_30d = exchanged_30d["token"].as_str().unwrap();
    let key_30d = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {token_30d}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_30d.status(), StatusCode::OK);
    let data_30d: Value =
        serde_json::from_slice(&to_bytes(key_30d.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(data_30d["data"]["allowed_models"], json!(["*"]));
    assert_eq!(data_30d["data"]["invocation_allowed"], json!(true));
    assert!(data_30d["data"]["expires_at_ms"].as_i64().is_some());

    // 3. Explicit ttl_seconds: null issues a non-expiring credential valid until revoked.
    let (status, _, created_never) = request(
        &app,
        "/api/v1/auth/agents",
        None,
        None,
        json!({"client_name": "Claude Code"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let never_code = created_never["user_code"].as_str().unwrap();
    let (status, _, _) = request(
        &app,
        &format!("/api/v1/auth/agents/{never_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": null,
            "invocation_allowed": true,
            "invocation_protocols": ["chat"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, exchanged_never) = request(
        &app,
        "/api/v1/auth/agents/token",
        None,
        None,
        json!({"device_secret": created_never["device_secret"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token_never = exchanged_never["token"].as_str().unwrap();
    let key_never = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/key")
                .header("authorization", format!("Bearer {token_never}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_never.status(), StatusCode::OK);
    let data_never: Value =
        serde_json::from_slice(&to_bytes(key_never.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(data_never["data"]["expires_at_ms"], json!(null));
    assert_eq!(data_never["data"]["invocation_allowed"], json!(true));
    assert_eq!(data_never["data"]["allowed_models"], json!(["*"]));
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn mcp_oauth_discovery_dcr_pkce_approve_deny_and_mcp_challenge(pool: PgPool) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let org = state
        .store
        .create_organization("MCP OAuth Org")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "MCP OAuth WS")
        .await
        .unwrap();
    let owner = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: org,
                project_id: None,
            },
            "MCP Owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());

    // 1. RFC 9728 Protected Resource Metadata (root + /mcp suffix) and RFC 8414 Authorization Server Metadata
    for (path, expected_key) in [
        (
            "/.well-known/oauth-protected-resource",
            "authorization_servers",
        ),
        (
            "/.well-known/oauth-protected-resource/mcp",
            "authorization_servers",
        ),
        (
            "/.well-known/oauth-authorization-server",
            "registration_endpoint",
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("host", "niu.io")
                    .header("origin", "https://claude.ai")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
        assert_eq!(
            resp.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*"),
            "CORS must be enabled on {path}"
        );
        let body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 65536).await.unwrap()).unwrap();
        assert!(body.get(expected_key).is_some(), "{path}: {body}");
    }

    // 2. Plain /mcp, /mcp?auth=oauth without auth, and /mcp with invalid Bearer token ALL emit 401 + RFC 9728 WWW-Authenticate
    for (uri, auth_header, expected_err) in [
        ("/mcp", None, None),
        ("/mcp?auth=oauth", None, None),
        (
            "/mcp",
            Some("Bearer niu_invalid_token_value"),
            Some("invalid_token"),
        ),
    ] {
        let mut builder = Request::builder()
            .method("POST")
            .uri(uri)
            .header("host", "niu.io")
            .header("content-type", "application/json");
        if let Some(auth) = auth_header {
            builder = builder.header("authorization", auth);
        }
        let resp = app
            .clone()
            .oneshot(
                builder
                    .body(Body::from(
                        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{uri}");
        let www_auth = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .expect("WWW-Authenticate header required");
        assert!(
            www_auth.contains(
                "resource_metadata=\"https://niu.io/.well-known/oauth-protected-resource\""
            ),
            "{www_auth}"
        );
        if let Some(err) = expected_err {
            assert!(www_auth.contains(err), "{www_auth}");
        }
    }

    // 3. RFC 7591 Dynamic Client Registration rejects unsafe redirect URIs and registers valid loopback/IDE URIs
    let bad_reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "client_name": "Bad Client",
                        "redirect_uris": ["javascript:alert(1)"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_reg.status(), StatusCode::BAD_REQUEST);

    let redirect_uri = "http://127.0.0.1:43210/oauth/callback";
    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "client_name": "Cursor MCP",
                        "redirect_uris": [redirect_uri, "cursor://anysphere.cursor-mcp/callback"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reg_resp.status(), StatusCode::CREATED);
    let reg_json: Value =
        serde_json::from_slice(&to_bytes(reg_resp.into_body(), 16384).await.unwrap()).unwrap();
    let client_id = reg_json["client_id"].as_str().unwrap().to_owned();
    assert_eq!(reg_json["token_endpoint_auth_method"], "none");

    // 4. GET /oauth/authorize rejects unregistered redirect_uri with 400 (never redirects!)
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = niu_storage::compute_pkce_s256_challenge(verifier);
    let bad_auth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri=https://evil.example/cb&code_challenge={challenge}&code_challenge_method=S256"
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_auth.status(), StatusCode::BAD_REQUEST);

    // 5. Valid GET /oauth/authorize redirects 302 to /connect?code=<USER_CODE>
    let auth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&code_challenge={challenge}&code_challenge_method=S256&state=xyz123&scope=mcp%3Atools+models%3Ainvoke+pools%3Aread&resource=https%3A%2F%2Fniu.io%2Fmcp"
                ))
                .header("host", "niu.io")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(auth_resp.status(), StatusCode::FOUND);
    let location = auth_resp
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    let user_code = location
        .strip_prefix("/connect?code=")
        .expect("redirect to /connect?code=")
        .to_owned();
    assert_eq!(user_code.len(), 12);

    // 6. Operator approves via POST /api/v1/auth/agents/{code} -> 200 OK with { redirect_to }
    let (status, _, decision_body) = request(
        &app,
        &format!("/api/v1/auth/agents/{user_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": 3600,
            "invocation_allowed": true,
            "invocation_protocols": ["chat", "responses", "messages"],
            "capabilities": ["pools:read"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{decision_body}");
    let redirect_to = decision_body["redirect_to"]
        .as_str()
        .expect("redirect_to returned on OAuth approval");
    let parsed_cb = url::Url::parse(redirect_to).unwrap();
    assert_eq!(parsed_cb.host_str(), Some("127.0.0.1"));
    assert_eq!(parsed_cb.port(), Some(43210));
    let cb_params: std::collections::HashMap<String, String> = parsed_cb
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(cb_params.get("state").map(String::as_str), Some("xyz123"));
    let auth_code = cb_params
        .get("code")
        .expect("OAuth code in callback")
        .clone();

    // 7. POST /oauth/token rejects wrong PKCE code_verifier
    let wrong_pkce = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "grant_type=authorization_code&code={auth_code}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&client_id={client_id}&code_verifier=wrong_verifier_value_that_is_over_43_characters_long_0000"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_pkce.status(), StatusCode::BAD_REQUEST);

    // 8. POST /oauth/token with exact PKCE verifier succeeds and issues scoped Bearer token
    let token_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "grant_type=authorization_code&code={auth_code}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&client_id={client_id}&code_verifier={verifier}"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(token_resp.status(), StatusCode::OK);
    let token_json: Value =
        serde_json::from_slice(&to_bytes(token_resp.into_body(), 16384).await.unwrap()).unwrap();
    let access_token = token_json["access_token"].as_str().unwrap();
    assert_eq!(token_json["token_type"], "Bearer");
    assert_eq!(token_json["expires_in"], 3600);
    assert!(token_json["scope"].as_str().unwrap().contains("pools:read"));

    // 9. Single-use enforcement: replaying the same code fails 400 invalid_grant
    let replay_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "grant_type=authorization_code&code={auth_code}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&client_id={client_id}&code_verifier={verifier}"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(replay_resp.status(), StatusCode::BAD_REQUEST);

    // 10. Use the OAuth-issued Bearer token directly against POST /mcp (`inspect_key`)
    let mcp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("authorization", format!("Bearer {access_token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "tools/call",
                        "params": {"name": "inspect_key", "arguments": {}}
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mcp_resp.status(), StatusCode::OK);
    let mcp_json: Value =
        serde_json::from_slice(&to_bytes(mcp_resp.into_body(), 65536).await.unwrap()).unwrap();
    assert!(mcp_json["result"].get("isError").is_none(), "{mcp_json}");
    assert_eq!(
        mcp_json["result"]["structuredContent"]["data"]["invocation_allowed"],
        true
    );

    // 11. Deny path returns 200 OK { redirect_to: "...?error=access_denied&state=deny99" }
    let deny_auth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&code_challenge={challenge}&code_challenge_method=S256&state=deny99"
                ))
                .header("host", "niu.io")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let deny_code = deny_auth
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("/connect?code=")
        .unwrap()
        .to_owned();
    let (status, _, deny_body) = request(
        &app,
        &format!("/api/v1/auth/agents/{deny_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({"approve": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deny_body}");
    let deny_redirect = deny_body["redirect_to"].as_str().unwrap();
    assert!(
        deny_redirect.contains("error=access_denied"),
        "{deny_redirect}"
    );
    assert!(deny_redirect.contains("state=deny99"), "{deny_redirect}");

    // 12. RFC 8252 §7.3 loopback ephemeral port: registered http://127.0.0.1:43210/oauth/callback
    //     accepts authorize with http://127.0.0.1:54321/oauth/callback, redirects to port 54321,
    //     and requires exact port 54321 at /oauth/token!
    let eph_auth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri=http%3A%2F%2F127.0.0.1%3A54321%2Foauth%2Fcallback&code_challenge={challenge}&code_challenge_method=S256&state=eph1"
                ))
                .header("host", "niu.io")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(eph_auth.status(), StatusCode::FOUND);
    let eph_user_code = eph_auth
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("/connect?code=")
        .unwrap()
        .to_owned();
    let (status, _, eph_decision) = request(
        &app,
        &format!("/api/v1/auth/agents/{eph_user_code}"),
        Some(&owner.token),
        Some("https://niu.example.test"),
        json!({
            "approve": true,
            "organization_id": scope.organization_id,
            "workspace_id": scope.project_id,
            "allowed_models": ["*"],
            "ttl_seconds": 3600,
            "invocation_allowed": true,
            "invocation_protocols": ["chat"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{eph_decision}");
    let eph_cb = url::Url::parse(eph_decision["redirect_to"].as_str().unwrap()).unwrap();
    assert_eq!(eph_cb.port(), Some(54321));
    let eph_code = eph_cb
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .unwrap();

    // Token exchange with original registered port 43210 fails (RFC 6749 §4.1.3 exact match to authorize URI)
    let wrong_port_token = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "grant_type=authorization_code&code={eph_code}&redirect_uri=http%3A%2F%2F127.0.0.1%3A43210%2Foauth%2Fcallback&client_id={client_id}&code_verifier={verifier}"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_port_token.status(), StatusCode::BAD_REQUEST);

    // Token exchange with exact ephemeral port 54321 succeeds 200 OK
    let ok_eph_token = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/oauth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "grant_type=authorization_code&code={eph_code}&redirect_uri=http%3A%2F%2F127.0.0.1%3A54321%2Foauth%2Fcallback&client_id={client_id}&code_verifier={verifier}"
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_eph_token.status(), StatusCode::OK);
}
