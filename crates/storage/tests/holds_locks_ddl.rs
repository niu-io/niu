use niu_storage::{
    CustomerCategoryRates, CustomerTariffPublication, EvaluationDefinition, EvaluationSample,
    GatewayAdmission, GatewayReservation, GatewayTokenUsageCapabilities, MIGRATOR,
    ManagedRouteSnapshot, OperatorAuditActor, PriceInput, ProviderOfferInput, RequestFailure,
    RequestFailureKind, RoutePoolCandidate, RoutePoolDefaultAction, Store, StoreError,
    TokenBoundEstimator, TokenRates, VendorInput, VendorModelInput, WorkspaceModelPool,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// Static regression guard for `niu-e8z1.29`: no runtime storage `.rs` file
/// under `crates/storage/src/` may execute DDL (`ALTER TABLE`, `CREATE TABLE`,
/// `DROP TABLE`). All schema changes belong in SQL migrations.
#[test]
fn no_runtime_alter_or_create_table_ddl_in_storage_src() {
    let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    fn visit(dir: &std::path::Path, violations: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("read storage src dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.is_dir() {
                visit(&path, violations);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                let contents = std::fs::read_to_string(&path).expect("read rs file");
                for (index, line) in contents.lines().enumerate() {
                    let upper = line.to_ascii_uppercase();
                    if upper.contains("ALTER TABLE")
                        || upper.contains("CREATE TABLE")
                        || upper.contains("DROP TABLE")
                    {
                        violations.push(format!(
                            "{}:{}: {}",
                            path.display(),
                            index + 1,
                            line.trim()
                        ));
                    }
                }
            }
        }
    }
    visit(&src_dir, &mut violations);
    assert!(
        violations.is_empty(),
        "Runtime DDL found in crates/storage/src:\n{}",
        violations.join("\n")
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn non_openrouter_upstream_failures_release_balance_and_key_limits(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let company = store
        .create_prepaid_organization("Qiniu Failure Co", "USD")
        .await
        .unwrap();
    let scope = store.create_project(company, "main").await.unwrap();
    store
        .record_settled_customer_funding(company, "USD", 100_000_000, "test", "fund-qiniu-1")
        .await
        .unwrap();
    store
        .create_budget(scope, "USD", 100_000_000)
        .await
        .unwrap();

    // Non-OpenRouter provider (Qiniu via OpenAI-compatible adapter).
    let vendor_id = Uuid::new_v4();
    let vendor = store
        .create_vendor(VendorInput {
            id: vendor_id,
            name: "Qiniu Key".into(),
            adapter: "openai".into(),
            api_base: "https://api.qnaigc.com/v1".into(),
            enabled: true,
            credential_ciphertext: vec![1; 48],
        })
        .await
        .unwrap();
    let model = store
        .upsert_vendor_model(
            vendor.id,
            VendorModelInput {
                alias: "qiniu/deepseek-v3".into(),
                upstream_model: "deepseek-v3".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    store
        .publish_customer_tariff_revision(
            scope,
            &ProviderOfferInput {
                model_alias: "qiniu/deepseek-v3".into(),
                currency: "USD".into(),
                prompt_rate: "2000000000".into(),
                completion_rate: "4000000000".into(),
                expected_revision: None,
            },
            CustomerTariffPublication {
                categories: CustomerCategoryRates::default(),
                minimum_charge_nanos: None,
                request_fee_nanos: None,
                context_tiers: None,
                discount_baseline_revision: None,
            },
        )
        .await
        .unwrap();
    let price_id = store
        .publish_price(
            scope,
            PriceInput {
                resource_id: "qiniu/deepseek-v3",
                offer_revision: "rev-1",
                currency: "USD",
                api_equivalent: TokenRates {
                    prompt: 1_000_000_000,
                    completion: 2_000_000_000,
                },
                cash: TokenRates {
                    prompt: 1_000_000_000,
                    completion: 2_000_000_000,
                },
            },
        )
        .await
        .unwrap();

    let key = store
        .issue_key(scope, "qiniu-key", &["*".into()], 3600)
        .await
        .unwrap();
    let limit_nanos = 10_000_000_i64;
    store
        .set_customer_key_spending_limit(
            scope,
            key.id,
            "USD",
            Some(limit_nanos),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let principal = store.authenticate(&key.token).await.unwrap();

    let reservation = GatewayReservation {
        price_revision_id: price_id,
        resource_id: "qiniu/deepseek-v3".into(),
        offer_revision: "rev-1".into(),
        prompt_bound: 500,
        completion_bound: 500,
        token_usage: GatewayTokenUsageCapabilities {
            cached_input: true,
            cache_write_input: true,
            reasoning_output: true,
        },
    };

    // Repeated deterministic rejections across 429, 400, 503, 401, 403, 404, 405, 413, 422, connect
    for (idx, failure) in [
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(429),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(400),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(503),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(401),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(403),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(404),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(405),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(413),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamHttpError,
            upstream_http_status: Some(422),
            transport_phase: None,
        },
        RequestFailure {
            kind: RequestFailureKind::UpstreamConnectionError,
            upstream_http_status: None,
            transport_phase: Some(niu_storage::RequestTransportPhase::Connection),
        },
    ]
    .into_iter()
    .enumerate()
    {
        let attempt_id = Uuid::new_v4();
        // Mix managed_route and non-managed route to prove ALL routes release cleanly.
        let managed_route = (idx % 2 == 0).then(|| ManagedRouteSnapshot {
            pool_alias: None,
            pool_revision: None,
            vendor_id: vendor.id,
            model_alias: model.alias.clone(),
            vendor_revision: vendor.revision,
            model_revision: model.revision,
        });
        store
            .admit_priced_gateway(
                &principal,
                GatewayAdmission {
                    evaluation: None,
                    route_generation: None,
                    managed_route,
                    token_bound: Some(1000),
                    token_bound_estimator: TokenBoundEstimator::EstimatedPromptPlusOutput,
                    inspected_guardrails: None,
                    operation_id: Uuid::new_v4(),
                    attempt_id,
                    scope,
                    key_id: key.id,
                    model: "qiniu/deepseek-v3".into(),
                    upstream_model: "deepseek-v3".into(),
                    dispatch_provider: "openai".into(),
                    api_base: Some("https://api.qnaigc.com/v1".into()),
                    task_id: None,
                    revision: "rev-1".into(),
                },
                &reservation,
            )
            .await
            .unwrap();
        store
            .save_request_failure(scope, attempt_id, failure)
            .await
            .unwrap();

        let attempt = store.attempt(scope, attempt_id).await.unwrap().unwrap();
        assert_eq!(
            attempt.execution, "confirmed_not_executed",
            "failure {failure:?} must confirm nonexecution"
        );
    }

    let summary = store.customer_balance_summary(company).await.unwrap();
    assert_eq!(summary[0]["reserved_nanos"], "0");
    assert_eq!(summary[0]["outstanding_nanos"], "0");
    assert_eq!(summary[0]["available_nanos"], "100000000");

    let key_detail = store.key_detail(scope, key.id).await.unwrap().unwrap();
    let usd = key_detail["spending_limits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["currency"] == "USD")
        .unwrap();
    assert_eq!(usd["committed_nanos"], "0");
    assert_eq!(usd["remaining_nanos"], limit_nanos.to_string());
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn stale_uncertain_text_reservation_expires_after_ttl_and_recovers(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let company = store
        .create_prepaid_organization("TTL Expiry Co", "USD")
        .await
        .unwrap();
    let scope = store.create_project(company, "main").await.unwrap();
    store
        .record_settled_customer_funding(company, "USD", 50_000_000, "test", "fund-ttl-1")
        .await
        .unwrap();
    store.create_budget(scope, "USD", 50_000_000).await.unwrap();
    store
        .publish_customer_tariff(
            scope,
            &ProviderOfferInput {
                model_alias: "ttl-model".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "1000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let price_id = store
        .publish_price(
            scope,
            PriceInput {
                resource_id: "ttl-model",
                offer_revision: "rev-1",
                currency: "USD",
                api_equivalent: TokenRates {
                    prompt: 1_000_000_000,
                    completion: 1_000_000_000,
                },
                cash: TokenRates {
                    prompt: 1_000_000_000,
                    completion: 1_000_000_000,
                },
            },
        )
        .await
        .unwrap();
    let key = store
        .issue_key(scope, "ttl-key", &["*".into()], 3600)
        .await
        .unwrap();
    store
        .set_customer_key_spending_limit(
            scope,
            key.id,
            "USD",
            Some(5_000_000),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let principal = store.authenticate(&key.token).await.unwrap();

    let attempt_id = Uuid::new_v4();
    store
        .admit_priced_gateway(
            &principal,
            GatewayAdmission {
                evaluation: None,
                route_generation: None,
                managed_route: None,
                token_bound: Some(1000),
                token_bound_estimator: TokenBoundEstimator::EstimatedPromptPlusOutput,
                inspected_guardrails: None,
                operation_id: Uuid::new_v4(),
                attempt_id,
                scope,
                key_id: key.id,
                model: "ttl-model".into(),
                upstream_model: "ttl-model".into(),
                dispatch_provider: "qiniu".into(),
                api_base: None,
                task_id: None,
                revision: "rev-1".into(),
            },
            &GatewayReservation {
                price_revision_id: price_id,
                resource_id: "ttl-model".into(),
                offer_revision: "rev-1".into(),
                prompt_bound: 500,
                completion_bound: 500,
                token_usage: GatewayTokenUsageCapabilities {
                    cached_input: true,
                    cache_write_input: true,
                    reasoning_output: true,
                },
            },
        )
        .await
        .unwrap();
    // Record an uncertain request-phase timeout (does NOT immediately release).
    store
        .save_request_failure(
            scope,
            attempt_id,
            RequestFailure {
                kind: RequestFailureKind::UpstreamTimeout,
                upstream_http_status: None,
                transport_phase: Some(niu_storage::RequestTransportPhase::Request),
            },
        )
        .await
        .unwrap();

    // While fresh (<10m), the reservation remains held and cannot be released early.
    let fresh_summary = store.customer_balance_summary(company).await.unwrap();
    assert_eq!(fresh_summary[0]["reserved_nanos"], "1000000");
    assert!(matches!(
        store
            .release_nonexecuted_customer_balance(scope, attempt_id)
            .await,
        Err(StoreError::Unresolved)
    ));

    // Backdate the reservation and failure timestamp past the 10-minute TTL.
    sqlx::query("ALTER TABLE customer_balance_reservations DISABLE TRIGGER protect_customer_balance_reservation")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE request_failures DISABLE TRIGGER preserve_request_failure")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE customer_balance_reservations SET created_at = now() - INTERVAL '11 minutes' WHERE attempt_id=$1")
        .bind(attempt_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE request_failures SET recorded_at = now() - INTERVAL '11 minutes' WHERE attempt_id=$1")
        .bind(attempt_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE customer_balance_reservations ENABLE TRIGGER protect_customer_balance_reservation")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE request_failures ENABLE TRIGGER preserve_request_failure")
        .execute(&pool)
        .await
        .unwrap();

    // Balance summary and key spending limit immediately see 0 committed/reserved!
    let expired_summary = store.customer_balance_summary(company).await.unwrap();
    assert_eq!(expired_summary[0]["reserved_nanos"], "0");
    assert_eq!(expired_summary[0]["outstanding_nanos"], "0");
    assert_eq!(expired_summary[0]["available_nanos"], "50000000");

    let key_detail = store.key_detail(scope, key.id).await.unwrap().unwrap();
    let usd = &key_detail["spending_limits"][0];
    assert_eq!(usd["committed_nanos"], "0");
    assert_eq!(usd["remaining_nanos"], "5000000");

    // Background recovery permanently marks released_at on the stale reservation.
    let (_, failed) = store.recover_customer_balance_releases(None).await.unwrap();
    assert_eq!(failed, 0);
    let released: bool = sqlx::query_scalar(
        "SELECT released_at IS NOT NULL FROM customer_balance_reservations WHERE attempt_id=$1",
    )
    .bind(attempt_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(released);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn concurrency_releases_on_stream_cancellation_and_stale_ttl(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let key = store
        .issue_key(scope, "conc-key", &["*".into()], 3600)
        .await
        .unwrap();
    let limit = 2_i64;
    store
        .set_key_concurrency_policy(
            scope,
            key.id,
            Some(limit),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let principal = store.authenticate(&key.token).await.unwrap();

    // N+1 (=3) stream cancellations must never lock out subsequent requests.
    for _ in 0..=(limit as usize) {
        let op = store.create_operation(scope, "fast").await.unwrap();
        let att = store
            .prepare_attempt(scope, op, "fast", "fixture")
            .await
            .unwrap();
        store.mark_dispatched(&principal, att).await.unwrap();
        store
            .save_request_failure(
                scope,
                att,
                RequestFailure {
                    kind: RequestFailureKind::ResponseStreamCancelled,
                    upstream_http_status: None,
                    transport_phase: None,
                },
            )
            .await
            .unwrap();
    }

    let policy = store
        .key_concurrency_policy(scope, key.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(policy["active_requests"], 0);
    assert_eq!(
        store
            .key_capacity_requests(scope, key.id, "concurrency", None, 50)
            .await
            .unwrap()
            .unwrap()["total"],
        0
    );

    // Fill all N slots with orphaned uncompleted attempts (simulating gateway crash).
    let mut orphaned = Vec::new();
    for _ in 0..limit {
        let op = store.create_operation(scope, "fast").await.unwrap();
        let att = store
            .prepare_attempt(scope, op, "fast", "fixture")
            .await
            .unwrap();
        store.mark_dispatched(&principal, att).await.unwrap();
        orphaned.push(att);
    }
    // While fresh, an additional dispatch is rejected with KeyConcurrencyExceeded.
    let op_blocked = store.create_operation(scope, "fast").await.unwrap();
    let att_blocked = store
        .prepare_attempt(scope, op_blocked, "fast", "fixture")
        .await
        .unwrap();
    assert!(matches!(
        store.mark_dispatched(&principal, att_blocked).await,
        Err(StoreError::KeyConcurrencyExceeded)
    ));

    // Age one orphaned attempt past the 10-minute staleness TTL.
    sqlx::query(
        "UPDATE attempts SET dispatched_at = clock_timestamp() - INTERVAL '11 minutes' WHERE id=$1",
    )
    .bind(orphaned[0])
    .execute(&pool)
    .await
    .unwrap();

    let policy_after = store
        .key_concurrency_policy(scope, key.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(policy_after["active_requests"], 1);
    let detail = store.key_detail(scope, key.id).await.unwrap().unwrap();
    assert_eq!(detail["concurrency_limit"]["active_requests"], 1);
    // Subsequent dispatch now succeeds cleanly!
    store
        .mark_dispatched(&principal, att_blocked)
        .await
        .unwrap();
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn tpm_orphaned_or_failed_unbounded_attempts_never_brick_key(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let key = store
        .issue_key(scope, "tpm-unbounded-key", &["*".into()], 3600)
        .await
        .unwrap();
    let principal = store.authenticate(&key.token).await.unwrap();

    // Dispatch two unbounded attempts (token_bound IS NULL) before enabling TPM limit.
    let op_failed = store.create_operation(scope, "fast").await.unwrap();
    let att_failed = store
        .prepare_attempt(scope, op_failed, "fast", "fixture")
        .await
        .unwrap();
    store.mark_dispatched(&principal, att_failed).await.unwrap();

    let op_stale = store.create_operation(scope, "fast").await.unwrap();
    let att_stale = store
        .prepare_attempt(scope, op_stale, "fast", "fixture")
        .await
        .unwrap();
    store.mark_dispatched(&principal, att_stale).await.unwrap();

    // Enable TPM limit.
    store
        .set_key_token_rate_policy(
            scope,
            key.id,
            Some(10_000),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Recording an uncertain failure (e.g. response_stream_cancelled or request timeout)
    // immediately removes att_failed from unbounded_requests.
    store
        .save_request_failure(
            scope,
            att_failed,
            RequestFailure {
                kind: RequestFailureKind::UpstreamTimeout,
                upstream_http_status: None,
                transport_phase: Some(niu_storage::RequestTransportPhase::Request),
            },
        )
        .await
        .unwrap();
    // Backdate att_stale past the 60-second TPM rate window.
    sqlx::query(
        "UPDATE attempts SET dispatched_at = clock_timestamp() - INTERVAL '65 seconds' WHERE id=$1",
    )
    .bind(att_stale)
    .execute(&pool)
    .await
    .unwrap();

    let tpm = store
        .key_token_rate_policy(scope, key.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tpm["unbounded_requests"], 0);
    assert_eq!(tpm["committed_tokens"], "0");

    // A bounded request now dispatches cleanly instead of tripping KeyTokenBoundRequired (422).
    let op_ok = store.create_operation(scope, "fast").await.unwrap();
    let att_ok = store
        .prepare_attempt(scope, op_ok, "fast", "fixture")
        .await
        .unwrap();
    store
        .bind_key_token_bound(scope, att_ok, Some(500))
        .await
        .unwrap();
    store.mark_dispatched(&principal, att_ok).await.unwrap();
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn scope_writes_for_evaluations_and_pools_succeed_without_runtime_ddl(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();

    let saved_eval = store
        .set_evaluation_definition_for_scope(
            scope,
            &EvaluationDefinition {
                slug: "ddl-free-eval".into(),
                name: "DDL-free eval".into(),
                task: "Saved without runtime ALTER TABLE".into(),
                rubric: "Exact match".into(),
                protocol: "responses".into(),
                revision: 0,
                samples: vec![EvaluationSample {
                    reference: "s1".into(),
                    request_sha256: "a".repeat(64),
                }],
            },
        )
        .await
        .unwrap();
    assert_eq!(saved_eval.revision, 1);

    let saved_pool = store
        .set_workspace_model_pool_for_scope(
            scope,
            &WorkspaceModelPool {
                slug: "ddl-free-pool".into(),
                name: "DDL-free pool".into(),
                description: "Saved without runtime ALTER TABLE".into(),
                enabled: true,
                revision: 0,
                candidates: vec![RoutePoolCandidate {
                    alias: "fast".into(),
                    priority: 1,
                    weight: 100,
                    enabled: true,
                }],
                rules: vec![],
                default_action: RoutePoolDefaultAction::Candidates,
                strategy: Default::default(),
            },
        )
        .await
        .unwrap();
    assert_eq!(saved_pool.revision, 1);

    let eval_actor: Option<Uuid> = sqlx::query_scalar(
        "SELECT actor_key_id FROM workspace_evaluation_history WHERE slug='ddl-free-eval' AND revision=1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let pool_actor: Option<Uuid> = sqlx::query_scalar(
        "SELECT actor_key_id FROM workspace_model_pool_history WHERE slug='ddl-free-pool' AND revision=1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(eval_actor, None);
    assert_eq!(pool_actor, None);
}
