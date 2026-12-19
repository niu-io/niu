use super::*;
use axum::http::Method;
use niu_storage::{OperatorAuditActor, OperatorRole, OperatorScope};
use std::time::{SystemTime, UNIX_EPOCH};
const ADMIN: &str = "niu-test-admin-token-that-is-long-1234";

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn commercial_offer_authorization_requires_platform_admin_and_current_revision(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "authorization-test-master-secret-at-least-32-characters",
        )
        .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let member = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "customer member",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, vendor) = call(&app, Method::POST, "/api/v1/admin/providers/connections", ADMIN,
        Some(json!({"name":"Authorization test", "adapter":"openai", "api_base":"https://example.com/v1", "api_key":"synthetic-key"}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let vendor = vendor["data"]["id"].as_str().unwrap();
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{vendor}/models"),
            ADMIN,
            Some(
                json!({"alias":"authorization-api-model","upstream_model":"model","enabled":true})
            )
        )
        .await
        .0,
        StatusCode::OK
    );
    let provider = store
        .create_provider_business("Authorization Provider")
        .await
        .unwrap();
    let vendor_id: Uuid = vendor.parse().unwrap();
    let vendor_revision: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    store
        .associate_vendor_supplier(vendor_id, provider, vendor_revision)
        .await
        .unwrap();
    let revision = store
        .publish_provider_offer(
            provider,
            &niu_storage::ProviderOfferInput {
                model_alias: "authorization-api-model".into(),
                currency: "USD".into(),
                prompt_rate: "1".into(),
                completion_rate: "1".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar("SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='authorization-api-model'")
        .bind(provider).fetch_one(&pool).await.unwrap();
    let path = format!("/api/v1/admin/providers/{provider}/offers/{offer}/authorization");
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &path,
            &member.token,
            Some(json!({"rate_revision":revision}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &path,
            ADMIN,
            Some(json!({"rate_revision":Uuid::new_v4()}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let first = call(
        &app,
        Method::PUT,
        &path,
        ADMIN,
        Some(json!({"rate_revision":revision})),
    )
    .await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(first.1["data"]["active"], true);
    let retry = call(
        &app,
        Method::PUT,
        &path,
        ADMIN,
        Some(json!({"rate_revision":revision})),
    )
    .await;
    assert_eq!(retry.0, StatusCode::OK);
    assert_eq!(
        retry.1["data"]["authorization_id"],
        first.1["data"]["authorization_id"]
    );
    let authorization = first.1["data"]["authorization_id"].as_str().unwrap();
    let revoke_path = format!("{path}/{authorization}");
    assert_eq!(
        call(&app, Method::DELETE, &revoke_path, &member.token, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::DELETE, &revoke_path, ADMIN, None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::DELETE, &revoke_path, ADMIN, None)
            .await
            .0,
        StatusCode::OK
    );
    let active: bool = sqlx::query_scalar("SELECT active FROM provider_offers WHERE id=$1")
        .bind(offer)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!active);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_period_settlement_preview_and_mode_validation(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let supplier = state
        .store
        .create_provider_business("Period API Provider")
        .await
        .unwrap();
    let app = router(state);
    let settlements = format!("/api/v1/admin/providers/{supplier}/settlements");
    let mixed = call(
        &app,
        Method::POST,
        &settlements,
        ADMIN,
        Some(json!({
            "idempotency_key": Uuid::new_v4(),
            "payment_reference": "mixed",
            "attempt_ids": [Uuid::new_v4()],
            "currency": "USD",
            "cutoff_ms": 1
        })),
    )
    .await;
    assert_eq!(mixed.0, StatusCode::BAD_REQUEST);
    let missing = call(
        &app,
        Method::POST,
        &settlements,
        ADMIN,
        Some(json!({"idempotency_key": Uuid::new_v4(), "payment_reference": "missing"})),
    )
    .await;
    assert_eq!(missing.0, StatusCode::BAD_REQUEST);
    let empty = call(
        &app,
        Method::POST,
        &settlements,
        ADMIN,
        Some(json!({
            "idempotency_key": Uuid::new_v4(),
            "payment_reference": "empty period",
            "currency": "USD",
            "cutoff_ms": 1
        })),
    )
    .await;
    assert_eq!(empty.0, StatusCode::CONFLICT);
    let preview = format!("/api/v1/admin/providers/{supplier}/settlements/preview");
    let lowercase = call(
        &app,
        Method::GET,
        &format!("{preview}?currency=usd&cutoff_ms=1"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(lowercase.0, StatusCode::BAD_REQUEST);
    let unknown = call(
        &app,
        Method::GET,
        &format!(
            "/api/v1/admin/providers/{}/settlements/preview?currency=USD&cutoff_ms=1",
            Uuid::new_v4()
        ),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    let empty_preview = call(
        &app,
        Method::GET,
        &format!("{preview}?currency=USD&cutoff_ms=1"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(empty_preview.0, StatusCode::OK);
    assert_eq!(empty_preview.1["data"]["entry_count"], 0);
    assert_eq!(empty_preview.1["data"]["amount_nanos"], "0");
    assert_eq!(empty_preview.1["data"]["remaining_unpaid_nanos"], "0");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_period_settlement_http_success_and_idempotency(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let supplier = store
        .create_provider_business("HTTP period provider")
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'http period upstream','openai','https://example.com/v1',$2)")
        .bind(vendor)
        .bind(vec![1u8; 48])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('http-period-model',$1,'qwen/http-period',$2)")
        .bind(vendor)
        .bind(json!({}))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)")
        .bind(vendor)
        .bind(supplier)
        .execute(&pool)
        .await
        .unwrap();
    let revision = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "http-period-model".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='http-period-model'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            supplier,
            offer,
            revision,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let operation = store
        .create_operation(scope, "http-period-model")
        .await
        .unwrap();
    let attempt = store
        .prepare_attempt(scope, operation, "http-period-model", "route-v1")
        .await
        .unwrap();
    store
        .bind_provider_offer(
            scope,
            attempt,
            "http-period-model",
            "qwen/http-period",
            Some("https://example.com/v1"),
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
    )
    .bind(attempt)
    .execute(&pool)
    .await
    .unwrap();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    sqlx::query("INSERT INTO provider_earnings(attempt_id,provider_id,revision_id,currency,amount_nanos,prompt_tokens,completion_tokens,created_at) VALUES($1,$2,$3,'USD',$4,1,1,to_timestamp($5::bigint / 1000.0))")
        .bind(attempt)
        .bind(supplier)
        .bind(revision)
        .bind(2_500_000_000i64)
        .bind(now_ms - 86_400_000)
        .execute(&pool)
        .await
        .unwrap();
    let app = router(state);
    let preview = call(
        &app,
        Method::GET,
        &format!(
            "/api/v1/admin/providers/{supplier}/settlements/preview?currency=USD&cutoff_ms={now_ms}"
        ),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(preview.0, StatusCode::OK);
    assert_eq!(preview.1["data"]["entry_count"], 1);
    assert_eq!(preview.1["data"]["amount_nanos"], "2500000000");
    let key = Uuid::new_v4();
    let body = json!({
        "idempotency_key": key,
        "payment_reference": "http-period-payment",
        "currency": "USD",
        "cutoff_ms": now_ms
    });
    let first = call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{supplier}/settlements"),
        ADMIN,
        Some(body.clone()),
    )
    .await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(first.1["data"]["entry_count"], 1);
    assert_eq!(first.1["data"]["amount_nanos"], "2500000000");
    assert_eq!(first.1["data"]["remaining_unpaid_nanos"], "0");
    let replay = call(
        &app,
        Method::POST,
        &format!("/api/v1/admin/providers/{supplier}/settlements"),
        ADMIN,
        Some(body),
    )
    .await;
    assert_eq!(replay.0, StatusCode::OK);
    assert_eq!(replay.1["data"]["id"], first.1["data"]["id"]);
    assert_eq!(replay.1["data"]["amount_nanos"], "2500000000");
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    body.map(|v| v.to_string()).unwrap_or_default(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_business_is_administrator_only_and_legacy_memberships_grant_no_access(
    pool: PgPool,
) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "customer owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supplier = store.create_provider_business("Supplier").await.unwrap();
    let foreign = store.create_provider_business("Foreign").await.unwrap();
    let app = router(state);
    let path = format!("/api/v1/admin/providers/{supplier}/dashboard");
    assert_eq!(
        call(&app, Method::GET, &path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::GET, &path, ADMIN, None).await.0,
        StatusCode::OK
    );
    assert!(
        call(&app, Method::GET, "/api/v1/session", &owner.token, None)
            .await
            .1["data"]["provider_memberships"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/v1/admin/providers",
            &owner.token,
            Some(json!({"name":"self-granted"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let member_path = format!(
        "/api/v1/admin/providers/{supplier}/members/{}",
        owner.operator_id
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &member_path,
            &owner.token,
            Some(json!({"role":"manager","active":true}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &member_path,
            ADMIN,
            Some(json!({"role":"viewer","active":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, session) = call(&app, Method::GET, "/api/v1/session", &owner.token, None).await;
    let members_path = format!("/api/v1/admin/providers/{supplier}/members");
    assert_eq!(
        call(&app, Method::GET, &members_path, &owner.token, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, members) = call(&app, Method::GET, &members_path, ADMIN, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        members["data"][0]["operator_id"],
        owner.operator_id.to_string()
    );
    assert_eq!(members["data"][0]["role"], "viewer");
    assert_eq!(members["data"][0]["active"], true);
    assert!(members["data"][0]["name"].is_string());
    assert_eq!(session["data"]["provider_memberships"], json!([]));
    assert_eq!(
        call(&app, Method::GET, &path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/v1/admin/providers/{foreign}/dashboard"),
            &owner.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("{path}?days=10000"),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &format!(
                "/api/v1/admin/providers/{supplier}/offers/{}",
                Uuid::new_v4()
            ),
            &owner.token,
            Some(json!({"active":false}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(call(&app,Method::POST,&format!("/api/v1/admin/providers/{supplier}/settlements"),&owner.token,Some(json!({"idempotency_key":Uuid::new_v4(),"payment_reference":"fake","attempt_ids":[Uuid::new_v4()]}))).await.0,StatusCode::FORBIDDEN);
    store
        .set_provider_member(supplier, owner.operator_id, "viewer", false)
        .await
        .unwrap();
    assert_eq!(
        call(&app, Method::GET, &path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn customer_billing_is_project_scoped_and_financial_writes_are_installation_only(
    pool: PgPool,
) {
    let state = test_state(None, pool);
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "customer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let base = format!("/api/v1/workspaces/{}/billing", scope.project_id);
    assert_eq!(
        call(&app, Method::GET, &base, &owner.token, None).await.0,
        StatusCode::OK
    );
    let foreign = format!("/api/v1/workspaces/{}/billing", Uuid::new_v4());
    assert_eq!(
        call(&app, Method::GET, &foreign, &owner.token, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(call(&app,Method::POST,&format!("{base}/tariffs"),&owner.token,Some(json!({"model_alias":"text","currency":"USD","prompt_rate":"1","completion_rate":"1","expected_revision":null}))).await.0,StatusCode::FORBIDDEN);
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("{base}/invoices"),
            &owner.token,
            Some(json!({"from_ms":0,"to_ms":1,"currency":"USD","idempotency_key":Uuid::new_v4()}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("{base}/invoices/{}/payment", Uuid::new_v4()),
            &owner.token,
            Some(json!({"payment_reference":"fake"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::GET, &base, "invalid", None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn authorized_offer_inference_preserves_independent_financial_ledgers(pool: PgPool) {
    inference_independent_ledgers(pool).await;
}

async fn inference_independent_ledgers(pool: PgPool) {
    let upstream = Router::new()
        .route("/v1/chat/completions", post(provider))
        .with_state(Captured::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let mut state = test_state(None, pool.clone());
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "billing-test-master-secret-at-least-32-characters",
        )
        .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let app = router(state.clone());
    let (status,vendor)=call(&app,Method::POST,"/api/v1/admin/providers/connections",ADMIN,Some(json!({"name":"Billing fixture","adapter":"openai","api_base":format!("http://{address}/v1"),"api_key":"fixture-key"}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let vendor = vendor["data"]["id"].as_str().unwrap();
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("/api/v1/admin/providers/connections/{vendor}/models"),
            ADMIN,
            Some(json!({"alias":"billable","upstream_model":"fixture","enabled":true,"pricing":{"currency":"USD","api_prompt_rate":1000000000,"api_completion_rate":2000000000,"cash_prompt_rate":1000000000,"cash_completion_rate":2000000000,"max_input_tokens":64,"max_output_tokens":10}}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let supplier = store
        .create_provider_business("Billable supplier")
        .await
        .unwrap();
    let vendor_id: Uuid = vendor.parse().unwrap();
    let vendor_revision: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    store
        .associate_vendor_supplier(vendor_id, supplier, vendor_revision)
        .await
        .unwrap();
    store.create_budget(scope, "USD", 84_000).await.unwrap();
    let mut rates = niu_storage::ProviderOfferInput {
        model_alias: "billable".into(),
        currency: "USD".into(),
        prompt_rate: "1000000000".into(),
        completion_rate: "2000000000".into(),
        expected_revision: None,
    };
    let revision = store
        .publish_provider_offer(supplier, &rates)
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='billable'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, result) = call(
        &app,
        Method::PUT,
        &format!("/api/v1/admin/providers/{supplier}/offers/{offer}/authorization"),
        ADMIN,
        Some(json!({"rate_revision":revision})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let authorization = result["data"]["authorization_id"]
        .as_str()
        .unwrap()
        .to_owned();
    rates.prompt_rate = "3000000000".into();
    rates.completion_rate = "6000000000".into();
    store.publish_customer_tariff(scope, &rates).await.unwrap();
    let key = store
        .issue_key(scope, "consumer", &["billable".into()], 3600)
        .await
        .unwrap();
    let response = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model":"billable","messages":[{"role":"user","content":"hello"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "error code: {:?}",
        response.headers().get("x-niu-error-code")
    );
    let attempt = response.headers()["x-niu-attempt-id"]
        .to_str()
        .unwrap()
        .to_owned();
    state.gateway_writes.shutdown().await;
    let (status, generation) = call(
        &app,
        Method::GET,
        &format!("/v1/generations/{attempt}"),
        &key.token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{generation}");
    super::api_migrations::validate_response("/v1/generations/{id}", "get", "200", &generation);
    assert_eq!(
        generation["data"]["customer_charge"]["amount_nanos"],
        "12000"
    );
    assert_eq!(generation["data"]["customer_charge"]["currency"], "USD");
    assert_eq!(generation["data"]["customer_charge"]["status"], "charged");
    for field in [
        "supplier_cost",
        "provider_earnings",
        "upstream_cost",
        "margin",
    ] {
        assert!(generation["data"].get(field).is_none());
    }

    assert_eq!(
        store.customer_billing(scope).await.unwrap()["balances"][0]["charged_nanos"],
        "12000"
    );
    assert_eq!(
        store.provider_dashboard(supplier, 30).await.unwrap()["balances"][0]["earned_nanos"],
        "4000"
    );
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM customer_charges c JOIN provider_earnings e ON e.attempt_id=c.attempt_id").fetch_one(&pool).await.unwrap(),1);
    let billing_path = format!("/api/v1/workspaces/{}/billing", scope.project_id);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let invoice_input = json!({"from_ms":now_ms-60_000,"to_ms":now_ms,"currency":"USD","idempotency_key":Uuid::new_v4()});
    let (status, invoice) = call(
        &app,
        Method::POST,
        &format!("{billing_path}/invoices"),
        ADMIN,
        Some(invoice_input.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, replay) = call(
        &app,
        Method::POST,
        &format!("{billing_path}/invoices"),
        ADMIN,
        Some(invoice_input),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay, invoice);
    let invoice_id = invoice["data"]["id"].as_str().unwrap();
    let (status, lines) = call(
        &app,
        Method::GET,
        &format!("{billing_path}/invoices/{invoice_id}"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lines["data"].as_array().unwrap().len(), 1);
    assert_eq!(lines["data"][0]["amount_nanos"], "12000");
    assert_eq!(lines["data"][0]["model_alias"], "billable");
    assert!(!lines.to_string().contains("earned_nanos"));
    assert_eq!(
        call(
            &app,
            Method::DELETE,
            &format!(
                "/api/v1/admin/providers/{supplier}/offers/{offer}/authorization/{authorization}"
            ),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let second_response = app
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model":"billable","messages":[{"role":"user","content":"again"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second_response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        store.customer_billing(scope).await.unwrap()["balances"][0]["charged_nanos"],
        "12000"
    );
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn consumer_access_never_exposes_platform_costs_or_supplier_request_records(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "consumer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let op = store.create_operation(scope, "text").await.unwrap();
    store
        .prepare_attempt(scope, op, "text", "test")
        .await
        .unwrap();
    let supplier = store.create_provider_business("Supplier").await.unwrap();
    store
        .set_provider_member(supplier, owner.operator_id, "viewer", true)
        .await
        .unwrap();
    let app = router(state);
    let base = format!("/api/v1/workspaces/{}", scope.project_id);
    for (suffix, expected) in [
        ("costs", StatusCode::FORBIDDEN),
        ("budget", StatusCode::FORBIDDEN),
        ("executions/cohort", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            call(
                &app,
                Method::GET,
                &format!("{base}/{suffix}"),
                &owner.token,
                None
            )
            .await
            .0,
            expected
        );
    }
    assert_eq!(
        call(
            &app,
            Method::POST,
            &format!("{base}/budget"),
            &owner.token,
            Some(json!({"currency":"USD","limit_nanos":"1000"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, activity) = call(
        &app,
        Method::GET,
        &format!("{base}/requests"),
        &owner.token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(activity["data"].as_array().unwrap().len(), 1);
    for name in [
        "cash_nanos",
        "api_equivalent_nanos",
        "settled_costs",
        "unknown_cost_count",
    ] {
        assert!(!activity.to_string().contains(name));
    }
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/v1/admin/providers/{supplier}/dashboard"),
            &owner.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, provider) = call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{supplier}/dashboard"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(provider["data"].get("earnings").is_none());
    assert!(provider["data"]["consumption"].is_array());
    for field in [
        "organization_id",
        "project_id",
        "task_id",
        "attempt_id",
        "operation_id",
        "key_name",
    ] {
        assert!(!provider.to_string().contains(field));
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn supplier_rate_http_updates_require_current_revision(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let customer = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "workspace rate viewer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Rate fixture")
        .await
        .unwrap();
    store
        .set_provider_member(supplier, customer.operator_id, "manager", true)
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'rate fixture','openai','https://example.com/v1',$2)")
        .bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('rate-fixture',$1,'rate-fixture',$2)")
        .bind(vendor).bind(json!({})).execute(&pool).await.unwrap();
    let app = router(state.clone());
    let path = format!("/api/v1/admin/providers/{supplier}/offers");
    let mut rates = json!({"model_alias":"rate-fixture","currency":"USD","prompt_rate":"400000000","completion_rate":"1600000000","expected_revision":null});
    assert_eq!(
        call(
            &app,
            Method::POST,
            &path,
            &customer.token,
            Some(rates.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, created) = call(&app, Method::POST, &path, ADMIN, Some(rates.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !crate::vendors::effective_models(&state)
            .await
            .unwrap()
            .contains_key("rate-fixture")
    );
    let original = created["data"]["revision"].clone();
    assert_eq!(
        call(&app, Method::POST, &path, ADMIN, Some(rates.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    rates["expected_revision"] = original;
    rates["prompt_rate"] = json!("500000000");
    let (status, changed) = call(&app, Method::POST, &path, ADMIN, Some(rates.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(created["data"]["revision"], changed["data"]["revision"]);
    assert_eq!(
        call(&app, Method::POST, &path, ADMIN, Some(rates)).await.0,
        StatusCode::CONFLICT
    );
    let (_, report) = call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{supplier}/administration"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(
        report["data"]["offers"][0]["revision"],
        changed["data"]["revision"]
    );
    assert_eq!(report["data"]["offers"][0]["prompt_rate"], "500000000");
    assert_eq!(report["data"]["offers"][0]["active"], false);
    assert_eq!(report["data"]["offers"][0]["qualified"], false);
    for (field, value) in [
        ("prompt_rate", "-1"),
        ("completion_rate", "0.5"),
        ("prompt_rate", "1000000000000001"),
        ("currency", "usd"),
    ] {
        let mut invalid = json!({"model_alias":"rate-fixture","currency":"USD","prompt_rate":"500000000","completion_rate":"1600000000","expected_revision":changed["data"]["revision"]});
        invalid[field] = json!(value);
        assert_eq!(
            call(&app, Method::POST, &path, ADMIN, Some(invalid))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (_, unchanged) = call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{supplier}/administration"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(unchanged["data"]["offers"], report["data"]["offers"]);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn client_model_prices_are_retail_scoped_exact_and_unknown_without_a_tariff(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    Arc::make_mut(&mut state.config)
        .models
        .get_mut("fast")
        .unwrap()
        .pricing = Some(crate::config::RoutePricing {
        currency: "USD".into(),
        api_prompt_rate: 100_000_000,
        api_completion_rate: 200_000_000,
        cash_prompt_rate: 100_000_000,
        cash_completion_rate: 200_000_000,
        max_input_tokens: 1024,
        max_output_tokens: Some(512),
    });
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let key = store
        .issue_key(scope, "customer", &["fast".into()], 3600)
        .await
        .unwrap();
    let app = router(state);
    let (status, unpriced) = call(&app, Method::GET, "/v1/models", &key.token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        unpriced["data"].as_array().unwrap().is_empty(),
        "unpriced commercial model must not be advertised as callable on /v1/models: {unpriced}"
    );
    let rates = niu_storage::ProviderOfferInput {
        model_alias: "fast".into(),
        currency: "USD".into(),
        prompt_rate: "1234567891".into(),
        completion_rate: "1000000000000000".into(),
        expected_revision: None,
    };
    let revision = store.publish_customer_tariff(scope, &rates).await.unwrap();
    let (status, priced) = call(&app, Method::GET, "/v1/models", &key.token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(priced["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        priced["data"][0]["customer_pricing"],
        json!({
            "currency": "USD",
            "unit": "nanounits_per_million_tokens",
            "prompt_rate": "1234567891",
            "completion_rate": "1000000000000000",
            "prompt_per_million": "1.234567891",
            "completion_per_million": "1000000",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null,
            "request_fee_nanos": "0",
            "request_fee": "0",
            "minimum_charge_nanos": "0",
            "minimum_charge": "0",
            "context_tiers": [],
            "pricing_source": "workspace"
        })
    );
    let dashboard_path = format!(
        "/api/v1/models?organization_id={}&project_id={}",
        scope.organization_id, scope.project_id
    );
    let (status, dashboard) = call(&app, Method::GET, &dashboard_path, ADMIN, None).await;
    assert_eq!(status, StatusCode::OK);
    let fast = dashboard["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["id"] == "fast")
        .unwrap();
    assert_eq!(fast["billing_source"], "niu_credits");
    assert_eq!(
        fast["customer_pricing"],
        json!({"revision":revision,"discount_baseline_revision":null,"currency":"USD","unit":"nanounits_per_million_tokens","prompt_rate":"1234567891","completion_rate":"1000000000000000","cached_prompt_rate":null,"cache_write_prompt_rate":null,"reasoning_completion_rate":null,"request_fee_nanos":"0","minimum_charge_nanos":"0","context_tiers":[],"pricing_source":"workspace"})
    );
    let (_, unscoped) = call(&app, Method::GET, "/api/v1/models", ADMIN, None).await;
    assert!(
        unscoped["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|model| model["customer_pricing"].is_null())
    );
    let missing = format!(
        "/api/v1/models?organization_id={}&project_id={}",
        scope.organization_id,
        Uuid::new_v4()
    );
    assert_eq!(
        call(&app, Method::GET, &missing, ADMIN, None).await.0,
        StatusCode::NOT_FOUND
    );
    let tariff_path = format!("/api/v1/workspaces/{}/billing/tariffs", scope.project_id);
    let update = json!({"model_alias":"fast","currency":"USD","prompt_rate":"0","completion_rate":"0","expected_revision":revision});
    let (status, _updated) = call(
        &app,
        Method::POST,
        &tariff_path,
        ADMIN,
        Some(update.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        call(&app, Method::POST, &tariff_path, ADMIN, Some(update))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, current) = call(&app, Method::GET, "/v1/models", &key.token, None).await;
    assert!(
        current["data"][0]["customer_pricing"]
            .get("revision")
            .is_none()
    );
    assert_eq!(current["data"][0]["customer_pricing"]["prompt_rate"], "0");
    let historical: (i64, i64) = sqlx::query_as(
        "SELECT prompt_rate,completion_rate FROM customer_tariff_revisions WHERE id=$1",
    )
    .bind(revision)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(historical, (1_234_567_891, 1_000_000_000_000_000));
    let foreign = store
        .create_project(scope.organization_id, "Foreign customer")
        .await
        .unwrap();
    let foreign_scope = foreign;
    let foreign_key = store
        .issue_key(foreign_scope, "other customer", &["fast".into()], 3600)
        .await
        .unwrap();
    let (_, other) = call(&app, Method::GET, "/v1/models", &foreign_key.token, None).await;
    assert!(
        other["data"].as_array().unwrap().is_empty(),
        "foreign workspace without a published selling price must not see uncallable commercial model: {other}"
    );
    let other_dashboard = format!(
        "/api/v1/models?organization_id={}&project_id={}",
        foreign_scope.organization_id, foreign_scope.project_id
    );
    let workspace_reader = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Workspace reader",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            Method::GET,
            &dashboard_path,
            &workspace_reader.token,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            &other_dashboard,
            &workspace_reader.token,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::GET, &dashboard_path, &key.token, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (_, other_dashboard) = call(&app, Method::GET, &other_dashboard, ADMIN, None).await;
    assert!(
        other_dashboard["data"]
            .as_array()
            .unwrap()
            .iter()
            .all(|model| model["customer_pricing"].is_null())
    );

    for field in [
        "cash_prompt_rate",
        "cash_completion_rate",
        "api_prompt_rate",
        "api_completion_rate",
        "credential",
        "provider_earnings",
    ] {
        assert!(!priced.to_string().contains(field));
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn personal_credentials_are_excluded_from_shared_model_access(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'personal fixture','openai','https://example.com/v1',$2)")
        .bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities,public_catalog) VALUES('personal-fixture',$1,'personal-fixture',$2,true)")
        .bind(vendor).bind(json!({})).execute(&pool).await.unwrap();
    assert!(
        crate::vendors::effective_models(&state)
            .await
            .unwrap()
            .contains_key("personal-fixture")
    );
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .assign_personal_vendor_owner(vendor, scope.organization_id, revision)
        .await
        .unwrap();
    assert!(
        !crate::vendors::effective_models(&state)
            .await
            .unwrap()
            .contains_key("personal-fixture")
    );
    assert!(
        crate::vendors::resolve_model(&state, "personal-fixture")
            .await
            .is_err()
    );
    let app = router(state);
    let response = app
        .oneshot(
            Request::builder()
                .uri("/catalog/v1/models")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "error code: {:?}",
        response.headers().get("x-niu-error-code")
    );
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let catalog: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!catalog.to_string().contains("personal-fixture"));
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn media_offer_configuration_is_installation_only_bounded_and_receipt_safe(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Customer owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Media fixture")
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'Video credential','openai','https://fixture.example',$2)").bind(vendor).bind(vec![17u8;48]).execute(&pool).await.unwrap();
    store
        .associate_vendor_supplier(vendor, supplier, 1)
        .await
        .unwrap();
    let schema = json!({"version":1,"revision":"fixture-schema","model_alias":"video/fixture","upstream_model":"private-video","channel":"ark-direct-v1","maximum_body_bytes":1024,"maximum_content_items":1,"inputs":{"text":{"maximum_items":1,"maximum_bytes":256,"https":false,"data_mime_types":[],"roles":[],"role_required":false}},"controls":{},"required_controls":[],"exclusive_controls":[],"callbacks_qualified":false});
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('video/fixture',$1,'private-video',$2)").bind(vendor).bind(json!({"video_schema":schema})).execute(&pool).await.unwrap();
    let app = router(state);
    let choices = format!("/api/v1/admin/providers/{supplier}/media-offer-models");
    let publish = format!("/api/v1/admin/providers/{supplier}/media-offers");
    for token in [&owner.token, "invalid"] {
        let status = call(&app, Method::GET, &choices, token, None).await.0;
        assert_eq!(
            status,
            if token == "invalid" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
    }
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("{choices}?limit=101"),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, page) = call(
        &app,
        Method::GET,
        &format!("{choices}?limit=1"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let choice = &page["data"][0];
    assert_eq!(choice["api_key_name"], "Video credential");
    assert_eq!(choice["offer_id"], json!(null));
    assert_eq!(choice["offer_active"], false);
    assert_eq!(choice["offer_qualified"], false);
    assert_eq!(choice["offer_current"], false);
    assert_eq!(choice["route_ready"], true);
    assert_eq!(choice["resolutions"], json!([]));
    assert_eq!(choice["reference_video"], false);
    assert_eq!(choice["meter"], json!(null));
    for forbidden in [
        "credential_ciphertext",
        "api_base",
        "upstream_model",
        "prompt_rate",
        "completion_rate",
    ] {
        assert!(choice.get(forbidden).is_none());
    }
    let second_vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'Independent credential','openai','https://independent.fixture.example',$2)").bind(second_vendor).bind(vec![19u8;48]).execute(&pool).await.unwrap();
    store
        .associate_vendor_supplier(second_vendor, supplier, 1)
        .await
        .unwrap();
    let original_capabilities: serde_json::Value =
        sqlx::query_scalar("SELECT capabilities FROM vendor_models WHERE alias='video/fixture'")
            .fetch_one(&pool)
            .await
            .unwrap();
    for (alias, key) in [("video/shared", vendor), ("video/separate", second_vendor)] {
        let mut capabilities = original_capabilities.clone();
        capabilities["video_schema"]["model_alias"] = json!(alias);
        capabilities["video_schema"]["upstream_model"] = json!(alias);
        sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES($1,$2,$1,$3)").bind(alias).bind(key).bind(capabilities).execute(&pool).await.unwrap();
    }
    // Invalid schemas may fill a raw page; its cursor must still advance to valid choices.
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('000-invalid',$1,'invalid',$2)").bind(vendor).bind(json!({"video_schema":{}})).execute(&pool).await.unwrap();
    let mut after = None;
    let mut discovered = std::collections::BTreeMap::new();
    for _ in 0..4 {
        let uri = after.as_ref().map_or_else(
            || format!("{choices}?limit=1"),
            |cursor: &String| format!("{choices}?limit=1&after={cursor}"),
        );
        let (status, page) = call(&app, Method::GET, &uri, ADMIN, None).await;
        assert_eq!(status, StatusCode::OK);
        for item in page["data"].as_array().unwrap() {
            discovered.insert(
                item["model_alias"].as_str().unwrap().to_owned(),
                item["vendor_id"].as_str().unwrap().to_owned(),
            );
            for field in [
                "credential_ciphertext",
                "api_base",
                "upstream_model",
                "prompt_rate",
                "completion_rate",
            ] {
                assert!(item.get(field).is_none());
            }
        }
        if page["has_more"] == false {
            after = None;
            break;
        }
        let next = page["next_after"].as_str().unwrap().to_owned();
        assert!(after.as_ref().is_none_or(|old| old < &next));
        after = Some(next);
    }
    assert!(after.is_none());
    assert_eq!(discovered.len(), 3);
    assert_eq!(discovered["video/fixture"], vendor.to_string());
    assert_eq!(discovered["video/shared"], vendor.to_string());
    assert_eq!(discovered["video/separate"], second_vendor.to_string());
    sqlx::query("UPDATE vendors SET revision=9007199254740993 WHERE id=$1")
        .bind(vendor)
        .execute(&pool)
        .await
        .unwrap();
    let receipt = Uuid::new_v4();
    let body = json!({"revision":receipt,"model_alias":"video/fixture","vendor_id":vendor,"vendor_revision":"9007199254740993","model_revision":"1","schema_revision":"fixture-schema","expected_revision":null});
    assert_eq!(
        call(
            &app,
            Method::POST,
            &publish,
            &owner.token,
            Some(body.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut offer_id = None;
    for _ in 0..2 {
        let (status, saved) = call(&app, Method::POST, &publish, ADMIN, Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved["data"]["revision"], receipt.to_string());
        let current = saved["data"]["offer_id"].as_str().unwrap().to_owned();
        match &offer_id {
            Some(existing) => assert_eq!(existing, &current),
            None => offer_id = Some(current),
        }
    }
    let mut changed = body.clone();
    changed["schema_revision"] = json!("different");
    assert_eq!(
        call(&app, Method::POST, &publish, ADMIN, Some(changed))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let mut extra = body;
    extra["customer_price"] = json!(123);
    let extra_response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(&publish)
                .header("authorization", format!("Bearer {ADMIN}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(extra.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(extra_response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let oversized = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(&publish)
                .header("authorization", format!("Bearer {ADMIN}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(" ".repeat(4097)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn supplier_directory_crud_retains_audit_and_protects_configured_suppliers(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Customer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let created = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({"name":"Directory fixture"})),
    )
    .await;
    assert_eq!(created.0, StatusCode::OK);
    let id = created.1["data"]["id"].as_str().unwrap();
    let path = format!("/api/v1/admin/providers/{id}");
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &path,
            &owner.token,
            Some(json!({"name":"Forbidden"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::DELETE, &path, &owner.token, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &path,
            ADMIN,
            Some(json!({"name":"Renamed Supplier"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::DELETE, &path, ADMIN, None).await.0,
        StatusCode::OK
    );
    let list = call(&app, Method::GET, "/api/v1/admin/providers", ADMIN, None).await;
    assert!(
        !list.1["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == id)
    );
    let events: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_audit_events WHERE provider_id=$1")
            .bind(Uuid::parse_str(id).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(events, 3);
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &path,
            ADMIN,
            Some(json!({"name":"Reopen"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let configured = store
        .create_provider_business("Configured Supplier")
        .await
        .unwrap();
    sqlx::query("INSERT INTO provider_memberships(provider_id,operator_id,role,active) VALUES($1,$2,'manager',true)").bind(configured).bind(owner.operator_id).execute(&pool).await.unwrap();
    assert_eq!(
        call(
            &app,
            Method::DELETE,
            &format!("/api/v1/admin/providers/{configured}"),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/configuration",
            &owner.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn platform_epay_configuration_is_encrypted_validated_and_applied(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.vendor_cipher = Some(std::sync::Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "private-test-payment-encryption-key-123456789",
        )
        .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Customer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());
    let path = "/api/v1/admin/payments/epay";
    let secret = "private-fixture-merchant-key";
    let configuration = json!({"expected_revision":"0","enabled":true,"merchant_id":"12345","key":secret,"endpoint":"https://payments.example.com","notify_url":"https://niu.example.com/payments/epay/notify","return_url":"https://niu.example.com/settings/billing","methods":["alipay","wxpay"]});
    assert_eq!(
        call(&app, Method::GET, path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            path,
            &owner.token,
            Some(configuration.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut invalid = configuration.clone();
    invalid["notify_url"] = json!("http://niu.example.com/notify");
    assert_eq!(
        call(&app, Method::PUT, path, ADMIN, Some(invalid)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        store
            .payment_gateway_configuration()
            .await
            .unwrap()
            .is_none()
    );
    sqlx::query("UPDATE admin_operators SET platform_admin=true WHERE id=$1")
        .bind(owner.operator_id)
        .execute(&pool)
        .await
        .unwrap();
    let saved = call(
        &app,
        Method::PUT,
        path,
        &owner.token,
        Some(configuration.clone()),
    )
    .await;
    assert_eq!(saved.0, StatusCode::OK, "{saved:?}");
    assert_eq!(saved.1["data"]["revision"], "1");
    assert_eq!(saved.1["data"]["has_key"], true);
    assert!(!saved.1.to_string().contains(secret));
    assert_eq!(
        call(&app, Method::PUT, path, ADMIN, Some(configuration.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, ciphertext) = store
        .payment_gateway_configuration()
        .await
        .unwrap()
        .unwrap();
    assert!(
        !ciphertext
            .windows(secret.len())
            .any(|bytes| bytes == secret.as_bytes())
    );
    let mut updated = configuration;
    updated["expected_revision"] = json!("1");
    updated["key"] = json!("");
    assert_eq!(
        call(&app, Method::PUT, path, ADMIN, Some(updated)).await.0,
        StatusCode::OK
    );
    let reopened = router(state.clone());
    let read = call(&reopened, Method::GET, path, ADMIN, None).await;
    assert_eq!(read.1["data"]["revision"], "2");
    assert_eq!(read.1["data"]["has_key"], true);
    assert!(!read.1.to_string().contains(secret));
    let methods = call(
        &reopened,
        Method::GET,
        &format!(
            "/api/v1/organizations/{}/billing/payment-methods?currency=CNY&payment_gateway=epay",
            scope.organization_id
        ),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(methods.0, StatusCode::OK);
    assert_eq!(methods.1["data"]["payment_gateway"], "epay");
    let events: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM payment_gateway_configuration_events")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(events, 2);
    let actor_events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM payment_gateway_configuration_events WHERE actor_operator_id=$1",
    )
    .bind(owner.operator_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(actor_events, 1);
    let company = store
        .create_prepaid_organization("Pending EPay fixture", "CNY")
        .await
        .unwrap();
    store
        .create_customer_topup(
            company,
            &niu_storage::TopupInput {
                currency: "CNY",
                amount_nanos: 1_000_000_000,
                aggregator: "epay",
                merchant: "12345",
                payment_method: "alipay",
                idempotency_key: Uuid::new_v4(),
            },
        )
        .await
        .unwrap();
    let disabled = json!({"expected_revision":"2","enabled":false,"merchant_id":"12345","key":"","endpoint":"https://payments.example.com","notify_url":"https://niu.example.com/payments/epay/notify","return_url":"https://niu.example.com/settings/billing","methods":["alipay","wxpay"]});
    assert_eq!(
        call(&app, Method::PUT, path, ADMIN, Some(disabled)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        store
            .payment_gateway_configuration()
            .await
            .unwrap()
            .unwrap()
            .0,
        2
    );
    sqlx::query("UPDATE admin_operators SET platform_admin=false WHERE id=$1")
        .bind(owner.operator_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, Method::GET, path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_creation_saves_optional_profile_atomically(pool: PgPool) {
    let app = router(test_state(None, pool.clone()));
    let minimal = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({"name":"Name only"})),
    )
    .await;
    assert_eq!(minimal.0, StatusCode::OK);
    let minimal_path = format!(
        "/api/v1/admin/providers/{}",
        minimal.1["data"]["id"].as_str().unwrap()
    );
    let minimal_profile = call(&app, Method::GET, &minimal_path, ADMIN, None).await.1;
    for field in ["description", "website_url", "logo_url"] {
        assert_eq!(minimal_profile["data"][field], "");
    }
    let created = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({
            "name":" Complete Provider ",
            "description":" Model services\nFor applications ",
            "website_url":" https://example.com ",
            "logo_url":" https://example.com/logo.png "
        })),
    )
    .await;
    assert_eq!(created.0, StatusCode::OK);
    let id = Uuid::parse_str(created.1["data"]["id"].as_str().unwrap()).unwrap();
    let profile = call(
        &app,
        Method::GET,
        &format!("/api/v1/admin/providers/{id}"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(profile.0, StatusCode::OK);
    assert_eq!(profile.1["data"]["name"], "Complete Provider");
    assert_eq!(
        profile.1["data"]["description"],
        "Model services\nFor applications"
    );
    assert_eq!(profile.1["data"]["website_url"], "https://example.com");
    assert_eq!(
        profile.1["data"]["logo_url"],
        "https://example.com/logo.png"
    );
    assert_eq!(profile.1["data"]["revision"], 1);
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_audit_events WHERE provider_id=$1 AND action='provider_created'")
        .bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(events, 1);
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_businesses")
        .fetch_one(&pool)
        .await
        .unwrap();
    for invalid in [
        json!({"name":"Invalid profile", "description":"x".repeat(2001)}),
        json!({"name":"Invalid profile", "description":"bad\u{0000}description"}),
        json!({"name":"Invalid profile", "website_url":"javascript:alert(1)"}),
        json!({"name":"Invalid profile", "website_url":"https://user:secret@example.com"}),
        json!({"name":"Invalid profile", "logo_url":"data:image/png;base64,invalid"}),
        json!({"name":"Invalid profile", "logo_url":"ftp://example.com/logo.png"}),
    ] {
        assert_eq!(
            call(
                &app,
                Method::POST,
                "/api/v1/admin/providers",
                ADMIN,
                Some(invalid)
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_businesses")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        after, before,
        "invalid optional metadata must not create a partial Provider"
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/v1/admin/providers",
            ADMIN,
            Some(json!({"name":"Unsupported", "type":"openrouter"}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn supplier_profile_is_durable_validated_and_revision_guarded(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Customer",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Profile fixture")
        .await
        .unwrap();
    store
        .set_provider_member(supplier, owner.operator_id, "manager", true)
        .await
        .unwrap();
    let path = format!("/api/v1/admin/providers/{supplier}");
    let app = router(state);
    assert_eq!(
        call(&app, Method::GET, &path, &owner.token, None).await.0,
        StatusCode::FORBIDDEN
    );
    let input = json!({"name":" Updated supplier ","description":"Supply business\nModel services", "website_url":"https://example.com", "logo_url":"https://example.com/logo.png", "expected_revision":1});
    assert_eq!(
        call(
            &app,
            Method::PATCH,
            &path,
            &owner.token,
            Some(input.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let saved = call(&app, Method::PATCH, &path, ADMIN, Some(input.clone())).await;
    assert_eq!(saved.0, StatusCode::OK);
    assert_eq!(saved.1["data"]["name"], "Updated supplier");
    assert_eq!(saved.1["data"]["revision"], 2);
    assert_eq!(call(&app, Method::GET, &path, ADMIN, None).await.1, saved.1);
    assert_eq!(
        call(&app, Method::PATCH, &path, ADMIN, Some(input)).await.0,
        StatusCode::CONFLICT
    );
    for invalid in [
        "javascript:alert(1)",
        "https://user:secret@example.com",
        "data:image/png;base64,invalid",
    ] {
        assert_eq!(
            call(
                &app,
                Method::PATCH,
                &path,
                ADMIN,
                Some(json!({"name":"Invalid", "logo_url":invalid}))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let renamed = call(
        &app,
        Method::PATCH,
        &path,
        ADMIN,
        Some(json!({"name":"Legacy rename"})),
    )
    .await;
    assert_eq!(renamed.0, StatusCode::OK);
    assert_eq!(
        renamed.1["data"]["description"],
        saved.1["data"]["description"]
    );
    let cleared = call(&app, Method::PATCH, &path, ADMIN, Some(json!({"name":"Legacy rename", "website_url":"", "logo_url":"", "description":"", "expected_revision":3}))).await;
    assert_eq!(cleared.0, StatusCode::OK);
    assert_eq!(
        store
            .supplier_profile(supplier)
            .await
            .unwrap()
            .unwrap()
            .logo_url,
        ""
    );
    let events: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_audit_events WHERE provider_id=$1")
            .bind(supplier)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(events, 5); // creation, membership, and three successful profile updates
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_service_registry_and_native_identity_preserve_unknown_prices(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let app = router(state);
    let (status, presets) = call(
        &app,
        Method::GET,
        "/api/v1/admin/providers/presets",
        ADMIN,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<_> = presets["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![
            "openrouter",
            "fastrouter",
            "babelark",
            "qiniu",
            "deepseek",
            "google",
            "typesafe",
            "openai",
            "anthropic",
            "qwen",
            "qwen-intl",
            "glm",
            "volcengine",
            "minimax",
            "minimax-cn"
        ]
    );
    let (status, created) = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({"name":"Qiniu source test"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = created["data"]["id"].as_str().unwrap();
    let integration = format!("/api/v1/admin/providers/{id}/integration");
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &integration,
            ADMIN,
            Some(json!({"integration_type":"qiniu","expected_revision":0}))
        )
        .await
        .0,
        StatusCode::OK
    );
    // Identity discovery is deterministic and does not depend on a live external price source.
    let (status, result) = call(&app, Method::GET, &integration, ADMIN, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["data"]["effective_type"], "qiniu");
    assert_eq!(presets["data"][3]["price_support"], "official_page_json");
    assert_eq!(presets["data"][4]["price_support"], "official_markdown");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_quote_versions_remain_scoped_immutable_and_do_not_become_charges(pool: PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let app = router(state);
    let (_, created) = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({"name":"Quote evidence"})),
    )
    .await;
    let provider: Uuid = created["data"]["id"].as_str().unwrap().parse().unwrap();
    let path = format!("/api/v1/admin/providers/{provider}");
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &format!("{path}/integration"),
            ADMIN,
            Some(json!({"integration_type":"qiniu","expected_revision":0}))
        )
        .await
        .0,
        StatusCode::OK
    );
    // Seed source evidence; live public retrieval is verified separately and cannot make this SQL regression network-dependent.
    let captured = json!({"data":store.save_provider_price_evidence(provider,"qiniu",1,json!({"status":"unavailable","prices":[],"reason":"fixture_source_unavailable"})).await.unwrap()});
    let first = captured["data"]["revision"].as_str().unwrap();
    let read = call(
        &app,
        Method::GET,
        &format!("{path}/pricing/{first}"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(read.1["data"], captured["data"]);
    let (status,unknown)=call(&app,Method::POST,&format!("{path}/estimate"),ADMIN,Some(json!({"revision":first,"model":"unknown","quantities":[{"meter":"input_tokens","units":"1000"}]}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unknown["data"]["status"], "unavailable");
    assert_eq!(unknown["data"]["totals"], json!([]));
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &format!("{path}/integration"),
            ADMIN,
            Some(json!({"integration_type":"openrouter","expected_revision":1}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(matches!(
        store
            .save_provider_price_evidence(provider, "qiniu", 1, json!({"status":"unavailable"}))
            .await,
        Err(niu_storage::StoreError::Conflict)
    ));
    let fixture = json!({"status":"available","source":"https://openrouter.ai/api/v1/models","basis":"advertised","observed_at_ms":1,"prices":[{"model":"maker/model","rates":[{"meter":"input_tokens","amount":"0.0000003","currency":"USD","per_units":1,"unit":"token"},{"meter":"output_tokens","amount":"0.0000012","currency":"USD","per_units":1,"unit":"token"}],"unsupported_dimensions":[]}],"native_ratios":[],"reason":null});
    let second = store
        .save_provider_price_evidence(provider, "openrouter", 2, fixture)
        .await
        .unwrap();
    let (status,estimate)=call(&app,Method::POST,&format!("{path}/estimate"),ADMIN,Some(json!({"revision":second["revision"],"model":"maker/model","quantities":[{"meter":"input_tokens","units":"1000"},{"meter":"output_tokens","units":"800"}]}))).await;
    assert_eq!(status, StatusCode::OK, "{estimate}");
    assert_eq!(estimate["data"]["totals"][0]["amount"], "0.00126");
    assert_eq!(estimate["data"]["is_actual_provider_charge"], false);
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("{path}/pricing/{first}"),
            ADMIN,
            None
        )
        .await
        .1,
        captured
    );
    let history = call(
        &app,
        Method::GET,
        &format!("{path}/pricing/history?limit=1"),
        ADMIN,
        None,
    )
    .await;
    assert_eq!(history.1["data"][0]["revision"], second["revision"]);
    assert_eq!(history.1["next_after"], second["revision"]);
    assert!(
        sqlx::query("UPDATE provider_price_evidence SET adapter='qiniu' WHERE provider_id=$1")
            .bind(provider)
            .execute(&pool)
            .await
            .is_err()
    );
    let (_, other) = call(
        &app,
        Method::POST,
        "/api/v1/admin/providers",
        ADMIN,
        Some(json!({"name":"Other quote account"})),
    )
    .await;
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!(
                "/api/v1/admin/providers/{}/pricing/{first}",
                other["data"]["id"].as_str().unwrap()
            ),
            ADMIN,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM operations")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}
