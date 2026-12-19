use niu_storage::{
    CustomerOwnerOnboarding, OperatorAuditActor, PasswordWorkers, Store, StoreError, TenantScope,
};
use sqlx::PgPool;
use uuid::Uuid;

async fn test_store() -> Option<(Store, PgPool)> {
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = PgPool::connect(&url).await.ok()?;
    let store = Store::connect(&url).await.ok()?;
    niu_storage::MIGRATOR
        .run(&pool)
        .await
        .expect("migrations should succeed");
    Some((store, pool))
}

#[tokio::test]
#[ignore = "requires PostgreSQL via DATABASE_URL"]
async fn atomic_onboarding_self_set_password_duplicate_rollback_and_suspension_exit() {
    let Some((store, pool)) = test_store().await else {
        return;
    };
    let workers = PasswordWorkers::new(1).expect("password workers");
    let placeholder_hash = workers
        .hash_development_seed(format!("unused-{}", Uuid::new_v4()))
        .await
        .expect("placeholder hash");
    let chosen_hash = workers
        .hash_development_seed("CustomerChosenPassword!2026".to_owned())
        .await
        .expect("chosen hash");

    // Ensure USD currency is configured if unset.
    let _ = sqlx::query(
        "INSERT INTO platform_currency(singleton, currency) VALUES (true, 'USD') ON CONFLICT DO NOTHING",
    )
    .execute(&pool)
    .await;
    let currency: String =
        sqlx::query_scalar("SELECT currency FROM platform_currency WHERE singleton")
            .fetch_one(&pool)
            .await
            .expect("platform currency");

    let unique_email = format!("owner-{}@example.com", Uuid::new_v4().simple());
    assert!(
        store
            .customer_email_available(&unique_email)
            .await
            .expect("availability check"),
        "fresh email should be available"
    );

    // 1. Atomic customer onboarding with single-use self-set-password link + trial credit.
    let mut idem_key = [0u8; 32];
    idem_key[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    idem_key[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    let created = store
        .onboard_platform_customer(
            &format!("Acme Exit {}", Uuid::new_v4().simple()),
            "organization",
            &currency,
            true,
            Some(CustomerOwnerOnboarding {
                name: "Alice Owner",
                email: &unique_email,
                password_hash: &placeholder_hash,
                issue_password_setup_link: true,
            }),
            Some(5_000_000_000),
            Some(&idem_key),
            OperatorAuditActor::Installation,
        )
        .await
        .expect("atomic onboard should succeed");

    assert!(created.workspace_id.is_some());
    assert!(created.owner_id.is_some());
    assert_eq!(created.trial_credit_nanos.as_deref(), Some("5000000000"));
    let setup_path = created
        .password_setup_path
        .as_deref()
        .expect("initial onboard must return one-time setup path");
    assert!(setup_path.starts_with("/reset-password#token=niu_reset_"));

    // Idempotent replay MUST NOT re-expose the setup secret!
    let replayed = store
        .onboard_platform_customer(
            &created.name,
            "organization",
            &currency,
            true,
            Some(CustomerOwnerOnboarding {
                name: "Alice Owner",
                email: &unique_email,
                password_hash: &placeholder_hash,
                issue_password_setup_link: true,
            }),
            Some(5_000_000_000),
            Some(&idem_key),
            OperatorAuditActor::Installation,
        )
        .await
        .expect("idempotent replay should succeed");
    assert_eq!(replayed.id, created.id);
    assert!(
        replayed.password_setup_path.is_none(),
        "idempotent replay must not re-expose one-time setup secret"
    );

    // Email is now unavailable, and a duplicate onboard MUST roll back ALL entities!
    assert!(
        !store
            .customer_email_available(&unique_email)
            .await
            .expect("availability after onboard"),
        "registered email must report unavailable"
    );
    let dup_name = format!("Ghost Org {}", Uuid::new_v4().simple());
    let dup_err = store
        .onboard_platform_customer(
            &dup_name,
            "organization",
            &currency,
            true,
            Some(CustomerOwnerOnboarding {
                name: "Duplicate",
                email: &unique_email,
                password_hash: &placeholder_hash,
                issue_password_setup_link: true,
            }),
            Some(1_000_000_000),
            None,
            OperatorAuditActor::Installation,
        )
        .await
        .expect_err("duplicate email must fail");
    assert!(matches!(dup_err, StoreError::RegistrationEmailExists));

    let ghost_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM organizations WHERE name = $1")
            .bind(&dup_name)
            .fetch_one(&pool)
            .await
            .expect("ghost query");
    assert_eq!(
        ghost_count, 0,
        "duplicate email rollback must leave zero orphaned organizations"
    );

    // 2. Customer redeems one-time setup token to set their own password (single-use!).
    let token = setup_path
        .strip_prefix("/reset-password#token=")
        .expect("token prefix");
    let new_rev = store
        .redeem_member_password_reset(token, &chosen_hash)
        .await
        .expect("one-time setup token must redeem cleanly");
    assert_eq!(new_rev, 2);
    let second_redeem = store
        .redeem_member_password_reset(token, &chosen_hash)
        .await;
    assert!(
        matches!(second_redeem, Err(StoreError::Unauthorized)),
        "setup token must be single-use"
    );

    // 3. Suspension immediately blocks API key auth & new dispatch inserts while preserving history!
    let ws_id = created.workspace_id.expect("default workspace");
    let issued_key = store
        .issue_key(
            niu_storage::TenantScope {
                organization_id: created.id,
                project_id: ws_id,
            },
            "test-key",
            &["*".to_owned()],
            3600,
        )
        .await
        .expect("issue key");
    assert!(store.authenticate(&issued_key.token).await.is_ok());
    assert!(
        store
            .authenticate_with_ip(&issued_key.token, None)
            .await
            .is_ok()
    );

    let suspended = store
        .set_organization_active(
            &created.slug,
            false,
            Some("Account exit requested"),
            OperatorAuditActor::Installation,
        )
        .await
        .expect("suspend org")
        .expect("org found");
    assert_eq!(suspended["active"], false);
    assert!(suspended["deactivated_at"].is_string());

    // Immediately blocked on both uncached & hot-cached auth paths!
    assert!(matches!(
        store.authenticate(&issued_key.token).await,
        Err(StoreError::Unauthorized)
    ));
    assert!(matches!(
        store.authenticate_with_ip(&issued_key.token, None).await,
        Err(StoreError::Unauthorized)
    ));

    // Direct attempt insert blocked at DB trigger level!
    let op_id = Uuid::new_v4();
    let _ = sqlx::query(
        "INSERT INTO operations(id, organization_id, project_id, kind, resource_id, status) VALUES ($1, $2, $3, 'inference', 'test', 'pending')",
    )
    .bind(op_id)
    .bind(created.id)
    .bind(ws_id)
    .execute(&pool)
    .await;
    let attempt_insert = sqlx::query(
        "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, provider, resource_id, execution, settlement, usage_confidence) \
         VALUES ($1, $2, $3, $4, $5, 'openai', 'test', 'not_sent', 'not_required', 'none')",
    )
    .bind(Uuid::new_v4())
    .bind(op_id)
    .bind(created.id)
    .bind(ws_id)
    .bind(issued_key.id)
    .execute(&pool)
    .await;
    assert!(
        attempt_insert.is_err(),
        "suspended org must be blocked from starting new dispatch attempts at DB boundary"
    );

    // Deleting an org with financial history (the trial credit entry!) is strictly blocked!
    let delete_res = sqlx::query("DELETE FROM organizations WHERE id = $1")
        .bind(created.id)
        .execute(&pool)
        .await;
    assert!(
        delete_res.is_err(),
        "organization with financial history must not be deletable"
    );

    // Reactivating restores API key authentication cleanly.
    let reactivated = store
        .set_organization_active(&created.slug, true, None, OperatorAuditActor::Installation)
        .await
        .expect("reactivate org")
        .expect("org found");
    assert_eq!(reactivated["active"], true);
    assert!(store.authenticate(&issued_key.token).await.is_ok());
}

#[tokio::test]
#[ignore = "requires PostgreSQL via DATABASE_URL"]
async fn workspace_suspension_isolates_siblings_and_serializes_concurrent_dispatch() {
    let Some((store, pool)) = test_store().await else {
        return;
    };
    let workers = PasswordWorkers::new(1).expect("password workers");
    let placeholder_hash = workers
        .hash_development_seed(format!("unused-{}", Uuid::new_v4()))
        .await
        .expect("placeholder hash");
    let currency: String =
        sqlx::query_scalar("SELECT currency FROM platform_currency WHERE singleton")
            .fetch_optional(&pool)
            .await
            .expect("read platform currency")
            .unwrap_or_else(|| "USD".to_owned());

    let unique = Uuid::new_v4().simple().to_string();
    let org_name = format!("MultiWs Co {unique}");
    let owner_email = format!("multiws-{unique}@example.test");

    let created = store
        .onboard_platform_customer(
            &org_name,
            "organization",
            &currency,
            true,
            Some(CustomerOwnerOnboarding {
                name: "Owner Multi",
                email: &owner_email,
                password_hash: &placeholder_hash,
                issue_password_setup_link: true,
            }),
            Some(50_000_000_000),
            None,
            OperatorAuditActor::Installation,
        )
        .await
        .expect("onboard org");
    let owner_id = created.owner_id.expect("owner id");
    let ws_rd = created.workspace_id.expect("default workspace as R&D");

    // Create sibling workspace: Operations
    let ws_ops = Uuid::new_v4();
    let ops_slug = format!("ops-{}", &unique[..8]);
    sqlx::query(
        "INSERT INTO projects(id, organization_id, name, route_slug) VALUES ($1, $2, 'Operations', $3)",
    )
    .bind(ws_ops)
    .bind(created.id)
    .bind(&ops_slug)
    .execute(&pool)
    .await
    .expect("create sibling ops workspace");

    let rd_scope = TenantScope {
        organization_id: created.id,
        project_id: ws_rd,
    };
    let ops_scope = TenantScope {
        organization_id: created.id,
        project_id: ws_ops,
    };

    // Issue long-lived keys in both workspaces and warm hot caches.
    let rd_key = store
        .issue_key_with_expiry(rd_scope, "rd-long-lived", &["*".to_owned()], Some(86_400))
        .await
        .expect("issue rd key");
    let ops_key = store
        .issue_key_with_expiry(ops_scope, "ops-long-lived", &["*".to_owned()], Some(86_400))
        .await
        .expect("issue ops key");

    assert!(
        store
            .authenticate_with_ip(&rd_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .authenticate_with_ip(&ops_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .dashboard_key_by_id_with_ip(rd_key.id, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .dashboard_key_by_id_with_ip(ops_key.id, None)
            .await
            .is_ok()
    );

    // Create delegated agent keys in both workspaces.
    let rd_agent_req = store
        .create_agent_authorization_with_task("RD Agent", &["activity:read".to_owned()], None)
        .await
        .expect("create rd agent auth");
    store
        .approve_agent_authorization_with_capabilities_and_scope(
            &rd_agent_req.user_code,
            rd_scope,
            owner_id,
            &["*".to_owned()],
            Some(3600),
            true,
            &["chat".to_owned()],
            Some(&["activity:read".to_owned()]),
        )
        .await
        .expect("approve rd agent");
    // Allow immediate poll in test
    sqlx::query("UPDATE agent_authorizations SET next_poll_at = clock_timestamp() - interval '1 second' WHERE user_code = $1")
        .bind(&rd_agent_req.user_code)
        .execute(&pool)
        .await
        .expect("ready rd poll");
    let rd_agent_key = store
        .exchange_agent_authorization(&rd_agent_req.device_secret)
        .await
        .expect("exchange rd agent")
        .expect("rd agent issued");

    let ops_agent_req = store
        .create_agent_authorization_with_task("Ops Agent", &["activity:read".to_owned()], None)
        .await
        .expect("create ops agent auth");
    store
        .approve_agent_authorization_with_capabilities_and_scope(
            &ops_agent_req.user_code,
            ops_scope,
            owner_id,
            &["*".to_owned()],
            Some(3600),
            true,
            &["chat".to_owned()],
            Some(&["activity:read".to_owned()]),
        )
        .await
        .expect("approve ops agent");
    sqlx::query("UPDATE agent_authorizations SET next_poll_at = clock_timestamp() - interval '1 second' WHERE user_code = $1")
        .bind(&ops_agent_req.user_code)
        .execute(&pool)
        .await
        .expect("ready ops poll");
    let ops_agent_key = store
        .exchange_agent_authorization(&ops_agent_req.device_secret)
        .await
        .expect("exchange ops agent")
        .expect("ops agent issued");

    assert!(
        store
            .authenticate_with_ip(&rd_agent_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .authenticate_with_ip(&ops_agent_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .agent_key_has_capability(rd_scope, rd_agent_key.id, "activity:read")
            .await
            .expect("rd cap")
    );
    assert!(
        store
            .agent_key_has_capability(ops_scope, ops_agent_key.id, "activity:read")
            .await
            .expect("ops cap")
    );

    // Resolve the customer's balance account so in-flight & racing dispatches carry real customer_balance_reservations.
    let balance_account_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM customer_balance_accounts WHERE organization_id = $1 AND currency = $2",
    )
    .bind(created.id)
    .bind(&currency)
    .fetch_one(&pool)
    .await
    .expect("customer balance account");

    // Create one in-flight dispatched attempt (with real held reservation!) and one unsent prepared attempt in R&D before suspension.
    let inflight_op = Uuid::new_v4();
    let inflight_attempt = Uuid::new_v4();
    let unsent_attempt = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO operations(id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, 'gpt-4o')",
    )
    .bind(inflight_op)
    .bind(created.id)
    .bind(ws_rd)
    .execute(&pool)
    .await
    .expect("insert rd op");
    sqlx::query(
        "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, resource_id, offer_revision, execution, settlement, usage_confidence) \
         VALUES ($1, $2, $3, $4, $5, 'gpt-4o', 'v1', 'not_sent', 'unresolved', 'unknown')",
    )
    .bind(inflight_attempt)
    .bind(inflight_op)
    .bind(created.id)
    .bind(ws_rd)
    .bind(rd_key.id)
    .execute(&pool)
    .await
    .expect("insert inflight rd attempt");
    let tariff_id = Uuid::new_v4();
    let tariff_rev_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO customer_tariffs(id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, 'gpt-4o')",
    )
    .bind(tariff_id)
    .bind(created.id)
    .bind(ws_rd)
    .execute(&pool)
    .await
    .expect("create tariff");
    sqlx::query(
        "INSERT INTO customer_tariff_revisions(id, tariff_id, currency, prompt_rate, completion_rate) VALUES ($1, $2, $3, 1000000000, 2000000000)",
    )
    .bind(tariff_rev_id)
    .bind(tariff_id)
    .bind(&currency)
    .execute(&pool)
    .await
    .expect("create tariff rev");
    sqlx::query("UPDATE customer_tariffs SET current_revision = $2 WHERE id = $1")
        .bind(tariff_id)
        .bind(tariff_rev_id)
        .execute(&pool)
        .await
        .expect("set current tariff rev");
    sqlx::query("INSERT INTO customer_attempt_tariffs(attempt_id, revision_id) VALUES ($1, $2)")
        .bind(inflight_attempt)
        .bind(tariff_rev_id)
        .execute(&pool)
        .await
        .expect("bind attempt tariff");
    sqlx::query(
        "INSERT INTO customer_attempt_balance_accounts(attempt_id, organization_id, project_id, account_id, currency) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(inflight_attempt)
    .bind(created.id)
    .bind(ws_rd)
    .bind(balance_account_id)
    .bind(&currency)
    .execute(&pool)
    .await
    .expect("bind inflight balance account");
    sqlx::query(
        "INSERT INTO customer_balance_reservations(attempt_id, organization_id, account_id, currency, amount_nanos) VALUES ($1, $2, $3, $4, 1000000)",
    )
    .bind(inflight_attempt)
    .bind(created.id)
    .bind(balance_account_id)
    .bind(&currency)
    .execute(&pool)
    .await
    .expect("hold inflight balance reservation");
    sqlx::query(
        "UPDATE attempts SET execution = 'may_have_executed', dispatched_at = clock_timestamp() WHERE id = $1",
    )
    .bind(inflight_attempt)
    .execute(&pool)
    .await
    .expect("dispatch inflight rd attempt before suspension");
    sqlx::query(
        "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, resource_id, offer_revision, execution, settlement, usage_confidence) \
         VALUES ($1, $2, $3, $4, $5, 'gpt-4o', 'v1', 'not_sent', 'unresolved', 'unknown')",
    )
    .bind(unsent_attempt)
    .bind(inflight_op)
    .bind(created.id)
    .bind(ws_rd)
    .bind(rd_key.id)
    .execute(&pool)
    .await
    .expect("insert unsent rd attempt");
    sqlx::query(
        "INSERT INTO customer_attempt_balance_accounts(attempt_id, organization_id, project_id, account_id, currency) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(unsent_attempt)
    .bind(created.id)
    .bind(ws_rd)
    .bind(balance_account_id)
    .bind(&currency)
    .execute(&pool)
    .await
    .expect("bind unsent balance account");

    // Suspend ONLY R&D workspace!
    let rd_suspended = store
        .set_project_active(
            rd_scope,
            false,
            Some("R&D retired"),
            OperatorAuditActor::Installation,
        )
        .await
        .expect("suspend R&D")
        .expect("R&D exists");
    assert_eq!(rd_suspended["active"], false);
    assert!(rd_suspended["deactivated_at"].is_string());
    assert_eq!(rd_suspended["in_flight_reservations"], 1);
    assert_eq!(rd_suspended["unsettled_attempts"], 2);

    // R&D: long-lived key, hot cache, session key, delegated agent key & capabilities MUST ALL FAIL!
    assert!(matches!(
        store.authenticate(&rd_key.token).await,
        Err(StoreError::Unauthorized)
    ));
    assert!(matches!(
        store.authenticate_with_ip(&rd_key.token, None).await,
        Err(StoreError::Unauthorized)
    ));
    assert!(matches!(
        store.dashboard_key_by_id_with_ip(rd_key.id, None).await,
        Err(StoreError::Unauthorized)
    ));
    assert!(matches!(
        store.authenticate_with_ip(&rd_agent_key.token, None).await,
        Err(StoreError::Unauthorized)
    ));
    assert!(
        !store
            .agent_key_has_capability(rd_scope, rd_agent_key.id, "activity:read")
            .await
            .expect("rd cap check")
    );

    // Sibling workspace Operations MUST STAY 100% LIVE across keys, hot cache, session, agent, and new dispatches!
    assert!(store.authenticate(&ops_key.token).await.is_ok());
    assert!(
        store
            .authenticate_with_ip(&ops_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .dashboard_key_by_id_with_ip(ops_key.id, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .authenticate_with_ip(&ops_agent_key.token, None)
            .await
            .is_ok()
    );
    assert!(
        store
            .agent_key_has_capability(ops_scope, ops_agent_key.id, "activity:read")
            .await
            .expect("ops cap stays active")
    );
    let ops_op = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO operations(id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, 'gpt-4o')",
    )
    .bind(ops_op)
    .bind(created.id)
    .bind(ws_ops)
    .execute(&pool)
    .await
    .expect("ops op succeeds");
    sqlx::query(
        "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, resource_id, offer_revision, execution, settlement, usage_confidence) \
         VALUES ($1, $2, $3, $4, $5, 'gpt-4o', 'v1', 'not_sent', 'unresolved', 'unknown')",
    )
    .bind(Uuid::new_v4())
    .bind(ops_op)
    .bind(created.id)
    .bind(ws_ops)
    .bind(ops_key.id)
    .execute(&pool)
    .await
    .expect("sibling ops attempt succeeds while R&D is suspended");

    // Pre-existing in-flight attempt in R&D MUST settle cleanly via the real production
    // `accrue_customer_charge` path (charging balance + releasing hold) even while R&D is suspended!
    sqlx::query(
        "UPDATE attempts SET execution = 'confirmed_completed', settlement = 'settled', usage_confidence = 'provider_reported', prompt_tokens = 10, completion_tokens = 5 WHERE id = $1",
    )
    .bind(inflight_attempt)
    .execute(&pool)
    .await
    .expect("in-flight attempt in suspended workspace must settle cleanly");
    store
        .accrue_customer_charge(inflight_attempt)
        .await
        .expect("real accrue_customer_charge must complete and release hold for in-flight attempt in suspended workspace");
    let hold_released: bool = sqlx::query_scalar(
        "SELECT released_at IS NOT NULL FROM customer_balance_reservations WHERE attempt_id = $1",
    )
    .bind(inflight_attempt)
    .fetch_one(&pool)
    .await
    .expect("verify hold released");
    assert!(
        hold_released,
        "in-flight hold must be released upon post-suspension settlement"
    );

    // Pre-existing UNSENT attempt in R&D MUST NOT allocate new balance holds or transition to dispatched!
    let hold_blocked = sqlx::query(
        "INSERT INTO customer_balance_reservations(attempt_id, organization_id, account_id, currency, amount_nanos) VALUES ($1, $2, $3, $4, 1000000)",
    )
    .bind(unsent_attempt)
    .bind(created.id)
    .bind(balance_account_id)
    .bind(&currency)
    .execute(&pool)
    .await;
    assert!(
        hold_blocked.is_err(),
        "unsent attempt in suspended workspace must not allocate new balance holds"
    );
    let dispatch_blocked = sqlx::query(
        "UPDATE attempts SET execution = 'may_have_executed', dispatched_at = clock_timestamp() WHERE id = $1",
    )
    .bind(unsent_attempt)
    .execute(&pool)
    .await;
    assert!(
        dispatch_blocked.is_err(),
        "unsent attempt in suspended workspace must not transition to dispatched"
    );

    // Deleting R&D workspace with request history MUST be blocked!
    let delete_ws = sqlx::query("DELETE FROM projects WHERE id = $1")
        .bind(ws_rd)
        .execute(&pool)
        .await;
    assert!(
        delete_ws.is_err(),
        "workspace with history must not be deletable"
    );

    // Authorized read-only directory still exposes both workspaces and accurate deactivated_at status.
    let ws_list = store
        .workspaces(Some(created.id), None)
        .await
        .expect("list workspaces");
    let rd_view = ws_list.iter().find(|w| w.id == ws_rd).expect("rd view");
    let ops_view = ws_list.iter().find(|w| w.id == ws_ops).expect("ops view");
    assert!(rd_view.deactivated_at.is_some());
    assert!(ops_view.deactivated_at.is_none());

    // Reactivate R&D and run a concurrent suspension vs hold+dispatch race to verify zero deadlocks,
    // zero orphaned holds, and zero post-suspension dispatches.
    let rd_reactivated = store
        .set_project_active(rd_scope, true, None, OperatorAuditActor::Installation)
        .await
        .expect("reactivate R&D")
        .expect("R&D exists");
    assert_eq!(rd_reactivated["active"], true);
    assert!(store.authenticate(&rd_key.token).await.is_ok());

    let mut race_handles = Vec::new();
    for _ in 0..8 {
        let p = pool.clone();
        let org_id = created.id;
        let proj_id = ws_rd;
        let key_id = rd_key.id;
        let acc_id = balance_account_id;
        let cur = currency.clone();
        race_handles.push(tokio::spawn(async move {
            let mut tx = p.begin().await.expect("begin race tx");
            let op_id = Uuid::new_v4();
            let att_id = Uuid::new_v4();
            let _ = sqlx::query(
                "INSERT INTO operations(id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, 'gpt-4o')",
            )
            .bind(op_id)
            .bind(org_id)
            .bind(proj_id)
            .execute(&mut *tx)
            .await;
            let step1 = sqlx::query(
                "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, resource_id, offer_revision, execution, settlement, usage_confidence) \
                 VALUES ($1, $2, $3, $4, $5, 'gpt-4o', 'v1', 'not_sent', 'unresolved', 'unknown')",
            )
            .bind(att_id)
            .bind(op_id)
            .bind(org_id)
            .bind(proj_id)
            .bind(key_id)
            .execute(&mut *tx)
            .await;
            if let Err(err) = step1 {
                let _ = tx.rollback().await;
                return Err(err);
            }
            let _ = sqlx::query(
                "INSERT INTO customer_attempt_balance_accounts(attempt_id, organization_id, project_id, account_id, currency) VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(att_id)
            .bind(org_id)
            .bind(proj_id)
            .bind(acc_id)
            .bind(&cur)
            .execute(&mut *tx)
            .await;
            let step2 = sqlx::query(
                "INSERT INTO customer_balance_reservations(attempt_id, organization_id, account_id, currency, amount_nanos) VALUES ($1, $2, $3, $4, 1000000)",
            )
            .bind(att_id)
            .bind(org_id)
            .bind(acc_id)
            .bind(&cur)
            .execute(&mut *tx)
            .await;
            if let Err(err) = step2 {
                let _ = tx.rollback().await;
                return Err(err);
            }
            let step3 = sqlx::query(
                "UPDATE attempts SET execution = 'may_have_executed', dispatched_at = clock_timestamp() WHERE id = $1",
            )
            .bind(att_id)
            .execute(&mut *tx)
            .await;
            match step3 {
                Ok(_) => {
                    tx.commit().await.expect("commit race tx");
                    Ok(att_id)
                }
                Err(err) => {
                    let _ = tx.rollback().await;
                    Err(err)
                }
            }
        }));
    }
    let suspend_store = store.clone();
    let suspend_handle = tokio::spawn(async move {
        suspend_store
            .set_project_active(
                rd_scope,
                false,
                Some("Concurrent cutoff"),
                OperatorAuditActor::Installation,
            )
            .await
            .expect("concurrent suspend must never deadlock")
            .expect("R&D exists")
    });

    let suspend_result = suspend_handle.await.expect("join suspend");
    assert_eq!(suspend_result["active"], false);
    let mut committed_ids = Vec::new();
    for handle in race_handles {
        match handle.await.expect("join race task") {
            Ok(att_id) => committed_ids.push(att_id),
            Err(err) => {
                // Every rejected race task MUST fail with P0005 (scope suspended), NEVER a deadlock (40P01)!
                let code = err
                    .as_database_error()
                    .and_then(|d| d.code())
                    .map(|c| c.into_owned());
                assert_eq!(
                    code.as_deref(),
                    Some("P0005"),
                    "unexpected DB error during concurrent workspace suspension race: {err}"
                );
            }
        }
    }

    // Zero orphaned reservations: every open balance reservation in R&D MUST correspond to a committed dispatched attempt!
    let orphaned_holds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint \
         FROM customer_balance_reservations r \
         JOIN customer_attempt_balance_accounts b ON b.attempt_id = r.attempt_id \
         JOIN attempts a ON a.id = r.attempt_id \
         WHERE b.organization_id = $1 AND b.project_id = $2 AND r.released_at IS NULL AND a.execution = 'not_sent'",
    )
    .bind(created.id)
    .bind(ws_rd)
    .fetch_one(&pool)
    .await
    .expect("check orphaned holds");
    assert_eq!(
        orphaned_holds, 0,
        "concurrent suspension must never leave orphaned holds"
    );

    // Every committed race attempt MUST have dispatched before or cleanly ordered with deactivation,
    // and ZERO further dispatches can succeed in R&D while Ops remains open!
    let open_holds: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint \
         FROM customer_balance_reservations r \
         JOIN customer_attempt_balance_accounts b ON b.attempt_id = r.attempt_id \
         WHERE b.organization_id = $1 AND b.project_id = $2 AND r.released_at IS NULL",
    )
    .bind(created.id)
    .bind(ws_rd)
    .fetch_one(&pool)
    .await
    .expect("count open holds");
    assert_eq!(open_holds as usize, committed_ids.len());

    let post_cutoff_insert = sqlx::query(
        "INSERT INTO attempts(id, operation_id, organization_id, project_id, api_key_id, resource_id, offer_revision, execution, settlement, usage_confidence) \
         VALUES ($1, $2, $3, $4, $5, 'gpt-4o', 'v1', 'not_sent', 'unresolved', 'unknown')",
    )
    .bind(Uuid::new_v4())
    .bind(inflight_op)
    .bind(created.id)
    .bind(ws_rd)
    .bind(rd_key.id)
    .execute(&pool)
    .await;
    assert!(post_cutoff_insert.is_err());
    assert!(
        store
            .authenticate_with_ip(&ops_key.token, None)
            .await
            .is_ok()
    );
}
