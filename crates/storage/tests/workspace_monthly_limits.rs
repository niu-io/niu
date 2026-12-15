use niu_storage::{
    MIGRATOR, OperatorAuditActor, OperatorRole, OperatorScope, Store, StoreError, TenantScope,
    WorkspaceLimitActor, WorkspaceLimitUpdate,
};
use sqlx::PgPool;
use uuid::Uuid;

async fn create_attempt(pool: &PgPool, store: &Store, scope: TenantScope) -> Uuid {
    let operation = store.create_operation(scope, "openai/test").await.unwrap();
    let aid = store
        .prepare_attempt(scope, operation, "openai/test", "fixture-offer")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO customer_attempt_balance_accounts(attempt_id, organization_id, project_id, account_id, currency)
         SELECT $1, organization_id, $2, id, currency
         FROM customer_balance_accounts
         WHERE organization_id = $3 AND currency = 'USD'",
    )
    .bind(aid)
    .bind(scope.project_id)
    .bind(scope.organization_id)
    .execute(pool)
    .await
    .unwrap();
    aid
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn platform_admin_monthly_limits_reset_and_preserve_cumulative(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    // Create a platform admin in a separate home organization (NOT a member of the customer org).
    let home = store.default_workspace().await.unwrap();
    let root_op = store
        .create_operator(
            OperatorScope {
                organization_id: home.organization_id,
                project_id: None,
            },
            "Root Platform Admin",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE admin_operators SET platform_admin = TRUE, root_admin = TRUE WHERE id = $1",
    )
    .bind(root_op.operator_id)
    .execute(&pool)
    .await
    .unwrap();

    // Non-platform-admin operator from home org must NEVER pass PlatformAdmin actor validation.
    let regular_op = store
        .create_operator(
            OperatorScope {
                organization_id: home.organization_id,
                project_id: None,
            },
            "Regular Home Member",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Create an independent customer organization ("Maple Study") + workspace + USD funding.
    let customer = store.create_organization("Maple Study").await.unwrap();
    let ws = store
        .create_project(customer, "Default workspace")
        .await
        .unwrap();
    store
        .record_settled_customer_funding(customer, "USD", 50_000_000_000, "fixture", "maple-usd")
        .await
        .unwrap();

    // 1. Platform admin CANNOT impersonate org membership via `WorkspaceLimitActor::Member`.
    assert!(matches!(
        store
            .set_customer_workspace_spending_limit_v2(
                ws,
                "USD",
                WorkspaceLimitUpdate {
                    limit_nanos: None,
                    monthly_limit_nanos: Some(1_100_000_000),
                    monthly_timezone: Some("Asia/Shanghai".into()),
                    expected_revision: 0,
                },
                WorkspaceLimitActor::Member(root_op.operator_id),
            )
            .await,
        Err(StoreError::Unauthorized)
    ));

    // 2. Non-platform-admin operator CANNOT use `WorkspaceLimitActor::PlatformAdmin`.
    assert!(matches!(
        store
            .set_customer_workspace_spending_limit_v2(
                ws,
                "USD",
                WorkspaceLimitUpdate {
                    limit_nanos: None,
                    monthly_limit_nanos: Some(1_100_000_000),
                    monthly_timezone: Some("Asia/Shanghai".into()),
                    expected_revision: 0,
                },
                WorkspaceLimitActor::PlatformAdmin(regular_op.operator_id),
            )
            .await,
        Err(StoreError::Unauthorized)
    ));

    // 3. Real platform admin sets $1.10 monthly cap without gaining membership in Maple Study.
    let rev1 = store
        .set_customer_workspace_spending_limit_v2(
            ws,
            "USD",
            WorkspaceLimitUpdate {
                limit_nanos: None,
                monthly_limit_nanos: Some(1_100_000_000),
                monthly_timezone: Some("Asia/Shanghai".into()),
                expected_revision: 0,
            },
            WorkspaceLimitActor::PlatformAdmin(root_op.operator_id),
        )
        .await
        .unwrap();
    assert_eq!(rev1, 1);

    // Verify NO org membership was granted to the platform admin.
    let member_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM admin_operators WHERE id = $1 AND organization_id = $2",
    )
    .bind(root_op.operator_id)
    .bind(customer)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(member_count, 0);

    // Verify audit history recorded `actor_kind = 'platform_admin'` and real admin name.
    let history = store
        .customer_workspace_spending_limit_history(ws, "USD", None, 10)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["actor_kind"], "platform_admin");
    assert_eq!(history[0]["actor_name"], "Root Platform Admin");
    assert_eq!(history[0]["monthly_limit_nanos"], "1100000000");
    assert!(history[0]["limit_nanos"].is_null());

    // 4. Enforce monthly cap on reservations ($0.80 ok, +$0.40 rejected).
    let attempt1 = create_attempt(&pool, &store, ws).await;
    let attempt2 = create_attempt(&pool, &store, ws).await;
    store
        .reserve_customer_balance(ws, attempt1, 800_000_000)
        .await
        .unwrap();
    assert!(matches!(
        store
            .reserve_customer_balance(ws, attempt2, 400_000_000)
            .await,
        Err(StoreError::WorkspaceSpendingLimitExceeded)
    ));

    // Lowering monthly cap below current-month committed ($0.80) is rejected; raising works without resetting usage.
    assert!(matches!(
        store
            .set_customer_workspace_spending_limit_v2(
                ws,
                "USD",
                WorkspaceLimitUpdate {
                    limit_nanos: None,
                    monthly_limit_nanos: Some(700_000_000),
                    monthly_timezone: None,
                    expected_revision: 1,
                },
                WorkspaceLimitActor::PlatformAdmin(root_op.operator_id),
            )
            .await,
        Err(StoreError::BudgetExceeded)
    ));

    // 5. Add a cumulative limit alongside the monthly limit, then update ONLY the monthly limit
    //    and verify the existing cumulative cap is preserved!
    let rev2 = store
        .set_customer_workspace_spending_limit_v2(
            ws,
            "USD",
            WorkspaceLimitUpdate {
                limit_nanos: Some(2_000_000_000),
                monthly_limit_nanos: None,
                monthly_timezone: None,
                expected_revision: 1,
            },
            WorkspaceLimitActor::PlatformAdmin(root_op.operator_id),
        )
        .await
        .unwrap();
    assert_eq!(rev2, 2);

    let rev3 = store
        .set_customer_workspace_spending_limit_v2(
            ws,
            "USD",
            WorkspaceLimitUpdate {
                limit_nanos: None,
                monthly_limit_nanos: Some(1_500_000_000),
                monthly_timezone: Some("Asia/Shanghai".into()),
                expected_revision: 2,
            },
            WorkspaceLimitActor::PlatformAdmin(root_op.operator_id),
        )
        .await
        .unwrap();
    assert_eq!(rev3, 3);

    let current = store
        .customer_workspace_spending_limit(ws, "USD")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current["limit_nanos"], "2000000000");
    assert_eq!(current["monthly_limit_nanos"], "1500000000");
    assert_eq!(current["monthly_committed_nanos"], "800000000");
    assert_eq!(current["committed_nanos"], "800000000");

    // 6. Verify deterministic monthly reset when clock advances to next calendar month:
    //    `niu_customer_workspace_monthly_committed(..., p_now := next_month)` returns 0 while
    //    `niu_customer_workspace_committed` still reflects cumulative spend (800_000_000)!
    let account_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM customer_balance_accounts WHERE organization_id = $1 AND currency = 'USD'",
    )
    .bind(customer)
    .fetch_one(&pool)
    .await
    .unwrap();
    let next_month_committed: String = sqlx::query_scalar(
        "SELECT niu_customer_workspace_monthly_committed(
            $1, $2, $3, 'Asia/Shanghai', niu_workspace_month_next('Asia/Shanghai')
         )::text",
    )
    .bind(customer)
    .bind(ws.project_id)
    .bind(account_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(next_month_committed, "0");

    let cumulative_committed: String =
        sqlx::query_scalar("SELECT niu_customer_workspace_committed($1, $2, $3)::text")
            .bind(customer)
            .bind(ws.project_id)
            .bind(account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(cumulative_committed, "800000000");
}
