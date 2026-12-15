use niu_storage::{
    MIGRATOR, OperatorAuditActor, RegistrationSubmissionInput, RoutePoolCandidate,
    RouteRegistryCompiler, RouteRegistryInputs, Store, StoreError, VendorInput, VendorModelInput,
};
use serde_json::json;
use sqlx::{ConnectOptions, PgPool, migrate::Migrator};
use std::borrow::Cow;
use std::sync::Arc;
use uuid::Uuid;

struct StaticTestCompiler(&'static str);

impl RouteRegistryCompiler for StaticTestCompiler {
    fn static_identity(&self) -> &str {
        self.0
    }

    fn compile(&self, inputs: RouteRegistryInputs) -> Result<serde_json::Value, StoreError> {
        let mut routes = serde_json::Map::new();
        for route in inputs.routes {
            let alias = route.model.alias.clone();
            routes.insert(
                alias,
                json!({
                    "metadata": route,
                    "model": {
                        "public_catalog": route.model.public_catalog,
                        "upstream_model": route.model.upstream_model,
                    }
                }),
            );
        }
        let mut pools = serde_json::Map::new();
        for pool in inputs.pools {
            let alias = pool.alias.clone();
            pools.insert(alias, serde_json::to_value(pool).unwrap());
        }
        let mut offers = serde_json::Map::new();
        for offer in inputs.offers {
            let alias = offer.model_alias.clone();
            offers.insert(alias, serde_json::to_value(offer).unwrap());
        }
        Ok(json!({
            "version": 1,
            "static_models": {},
            "routes": routes,
            "pools": pools,
            "offers": offers
        }))
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL"]
async fn migration_0435_atomically_publishes_new_generation_without_emptying_active(pool: PgPool) {
    // 1. Run all migrations strictly before 0435 (simulating an already-running v0.3.0/pre-0435 DB).
    let before_0435: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|m| m.version < 435)
        .cloned()
        .collect();
    Migrator {
        migrations: Cow::Owned(before_0435),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    }
    .run(&pool)
    .await
    .unwrap();

    let identity = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let store =
        Store::from_pool(pool.clone()).with_route_compiler(Arc::new(StaticTestCompiler(identity)));
    store.bootstrap_route_registry(vec![], None).await.unwrap();

    // Seed one commercial route (public_catalog=false), one personal route (public_catalog=false),
    // and one platform-shared pool (public_catalog=false).
    let scope = store.default_workspace().await.unwrap();
    let comm_vendor_id = Uuid::new_v4();
    store
        .create_vendor(VendorInput {
            id: comm_vendor_id,
            name: "Commercial Provider".into(),
            adapter: "openai".into(),
            api_base: "https://comm.example.invalid/v1".into(),
            enabled: true,
            credential_ciphertext: vec![1; 48],
        })
        .await
        .unwrap();
    store
        .upsert_vendor_model(
            comm_vendor_id,
            VendorModelInput {
                alias: "comm/shared".into(),
                upstream_model: "upstream/shared".into(),
                public_catalog: false,
                enabled: true,
                capabilities: json!({}),
                pricing: Some(json!({
                    "currency": "USD",
                    "api_prompt_rate": 100,
                    "api_completion_rate": 200,
                    "cash_prompt_rate": 100,
                    "cash_completion_rate": 200,
                    "max_input_tokens": 1000,
                    "max_output_tokens": 100
                })),
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    let personal_vendor_id = Uuid::new_v4();
    store
        .create_vendor(VendorInput {
            id: personal_vendor_id,
            name: "Personal Provider".into(),
            adapter: "openai".into(),
            api_base: "https://personal.example.invalid/v1".into(),
            enabled: true,
            credential_ciphertext: vec![1; 48],
        })
        .await
        .unwrap();
    store
        .assign_personal_vendor_owner(personal_vendor_id, scope.organization_id, 1)
        .await
        .unwrap();
    store
        .upsert_vendor_model(
            personal_vendor_id,
            VendorModelInput {
                alias: "priv/personal".into(),
                upstream_model: "upstream/personal".into(),
                public_catalog: false,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    store
        .set_model_route_pool(&niu_storage::ModelRoutePool {
            provider_managed: false,
            alias: "pool/shared".into(),
            organization_id: None,
            project_id: None,
            display_name: Some("Shared Pool".into()),
            description: None,
            slug: None,
            public_catalog: false,
            billing_mode: niu_storage::RoutePoolBillingMode::PoolTariff,
            enabled: true,
            revision: 0,
            candidates: vec![RoutePoolCandidate {
                alias: "comm/shared".into(),
                priority: 100,
                weight: 100,
                enabled: true,
            }],
            rules: vec![],
            default_action: niu_storage::RoutePoolDefaultAction::Candidates,
            selling_price_ready: None,
            callable_status: None,
        })
        .await
        .unwrap();

    let gen_before = store.route_registry_generation().await.unwrap().unwrap();

    // 2. Now run the remaining migrations via production compatibility runner (0435..=latest).
    niu_storage::run_migrations(&pool).await.unwrap();

    // 3. Immediately after migrating (before any new replica bootstraps),
    // routing_registry_active MUST remain populated with a valid generation!
    let gen_after = store
        .route_registry_generation()
        .await
        .unwrap()
        .expect("routing_registry_active must never be empty after migration 0435");
    assert!(gen_after > gen_before);

    let pub_after = store.route_registry_publication(gen_after).await.unwrap();
    assert_eq!(pub_after.static_identity, identity);
    assert_eq!(
        pub_after.compiled["routes"]["comm/shared"]["metadata"]["model"]["public_catalog"],
        json!(true)
    );
    assert_eq!(
        pub_after.compiled["routes"]["comm/shared"]["model"]["public_catalog"],
        json!(true)
    );
    assert_eq!(
        pub_after.compiled["routes"]["priv/personal"]["metadata"]["model"]["public_catalog"],
        json!(false)
    );
    assert_eq!(
        pub_after.compiled["pools"]["pool/shared"]["public_catalog"],
        json!(true)
    );
    assert_eq!(
        pub_after.compiled["pools"]["pool/shared"]["revision"],
        json!(2)
    );

    // 4. Starting a new replica with NIU_ROUTING_EXPECTED_GENERATION set to the
    // active generation must succeed (no StoreError::Conflict).
    store
        .bootstrap_route_registry(vec![], Some(gen_after))
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL"]
async fn migration_0439_backfills_bank_memo_without_volatile_not_null_add_column(pool: PgPool) {
    let sql_0439 = include_str!("../compatibility/0439_safe.sql");
    assert!(
        !sql_0439.contains("ADD COLUMN bank_memo text NOT NULL"),
        "0439_safe.sql must not use volatile-default ADD COLUMN NOT NULL which forces ACCESS EXCLUSIVE rewrite"
    );

    // Run migrations before 0439 and seed two organizations.
    let before_0439: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|m| m.version < 439)
        .cloned()
        .collect();
    Migrator {
        migrations: Cow::Owned(before_0439),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    }
    .run(&pool)
    .await
    .unwrap();

    let org_a = Store::from_pool(pool.clone())
        .create_organization("Org Alpha")
        .await
        .unwrap();
    let org_b = Store::from_pool(pool.clone())
        .create_organization("Org Beta")
        .await
        .unwrap();

    // Run remaining migrations including 0439..=latest via production compatibility runner.
    niu_storage::run_migrations(&pool).await.unwrap();

    let memos: Vec<String> =
        sqlx::query_scalar("SELECT bank_memo FROM organizations WHERE id = ANY($1) ORDER BY id")
            .bind(vec![org_a, org_b])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(memos.len(), 2);
    assert_ne!(memos[0], memos[1]);
    assert!(memos.iter().all(|m| m.starts_with("NIU-") && m.len() == 16));

    // Newly inserted organizations also automatically get a bank_memo via DEFAULT.
    let org_c = Store::from_pool(pool.clone())
        .create_organization("Org Gamma")
        .await
        .unwrap();
    let memo_c: String = sqlx::query_scalar("SELECT bank_memo FROM organizations WHERE id = $1")
        .bind(org_c)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(memo_c.starts_with("NIU-") && memo_c.len() == 16);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL"]
async fn pre_tag_0435_and_0439_checksums_remain_compatible_on_upgrade(pool: PgPool) {
    // Simulate a v0.3.1 DB that already ran the immutable released 0435 and 0439 SQL.
    let staged: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|m| m.version <= 439)
        .cloned()
        .collect();
    Migrator {
        migrations: Cow::Owned(staged),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    }
    .run(&pool)
    .await
    .unwrap();

    let url = pool.connect_options().to_url_lossy().to_string();
    let store = Store::connect(&url).await.unwrap();
    store.require_current_inspection_schema().await.unwrap();
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn limited_preview_approved_empty_workspace_can_be_deleted_and_fks_match_immutability(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let hash = niu_storage::passwords::hash_password("synthetic preview passphrase 1").unwrap();
    let submitted = store
        .submit_registration_request(RegistrationSubmissionInput {
            email: "preview-delete@example.test",
            applicant_name: "Ada",
            organization_name: Some("Preview Delete Org"),
            workspace_name: Some("Initial Empty Studio"),
            password_hash: &hash,
            note: None,
        })
        .await
        .unwrap();
    let niu_storage::RegistrationSubmissionOutcome::Created { id: request_id } = submitted else {
        panic!("expected Created");
    };
    let approved = store
        .approve_registration_request(
            request_id,
            1,
            None,
            None,
            Some("Approved for deletion test"),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let scope: (Uuid, Uuid) = sqlx::query_as(
        "SELECT approved_organization_id, approved_project_id \
         FROM account_registration_requests WHERE id = $1",
    )
    .bind(approved.id)
    .fetch_one(&pool)
    .await
    .unwrap();

    // Deleting the empty initial approved workspace must succeed (no FK 23503 -> WorkspaceNotEmpty).
    let deleted = store
        .delete_empty_workspace(niu_storage::TenantScope {
            organization_id: scope.0,
            project_id: scope.1,
        })
        .await
        .unwrap();
    assert!(deleted);

    // Registration audit record remains readable even after workspace deletion.
    let loaded = store
        .list_registration_requests(Some(niu_storage::RegistrationStatus::Approved), None, 20)
        .await
        .unwrap();
    assert_eq!(loaded.data.len(), 1);
    assert_eq!(loaded.data[0].id, approved.id);
    assert!(loaded.data[0].approved_workspace_slug.is_none());

    // None of the immutable registration tables may carry contradictory ON DELETE SET NULL/CASCADE.
    let bad_fks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE conrelid IN ( \
             'account_registration_requests'::regclass, \
             'platform_registration_policy_events'::regclass, \
             'account_registration_review_events'::regclass \
         ) \
           AND contype = 'f' \
           AND confdeltype IN ('n', 'c')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bad_fks, 0);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL"]
async fn bootstrap_capability_backfill_preserves_active_commercial_offers(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();

    let identity = "1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let store =
        Store::from_pool(pool.clone()).with_route_compiler(Arc::new(StaticTestCompiler(identity)));
    store.bootstrap_route_registry(vec![], None).await.unwrap();

    // Create a commercial Provider with two active models (one authorized via
    // provider_offer_authorizations, one via legacy qualification review) whose
    // legacy capabilities have supports_structured_output = false.
    let supplier = store.create_provider_business("Qiniu Test").await.unwrap();
    let vendor_id = Uuid::new_v4();
    store
        .create_vendor_with_personal_owner(
            VendorInput {
                id: vendor_id,
                name: "Qiniu Key".into(),
                adapter: "openai".into(),
                api_base: "https://api.qnaigc.com/v1".into(),
                enabled: true,
                credential_ciphertext: vec![1; 48],
            },
            false,
            Some(supplier),
            None,
        )
        .await
        .unwrap();

    for alias in ["qiniu/auth-chat", "qiniu/review-chat"] {
        store
            .upsert_vendor_model(
                vendor_id,
                VendorModelInput {
                    alias: alias.into(),
                    upstream_model: alias.replace("qiniu/", ""),
                    public_catalog: true,
                    enabled: true,
                    capabilities: json!({
                        "supports_tool_calls": true,
                        "supports_streaming_tool_calls": true,
                        "supports_structured_output": false,
                        "catalog": {"supported_parameters": ["tools"]}
                    }),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
    }

    let auth_rev = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "qiniu/auth-chat".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let auth_offer: Uuid =
        sqlx::query_scalar("SELECT id FROM provider_offers WHERE model_alias = 'qiniu/auth-chat'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let auth_id = store
        .enable_authorized_provider_offer(
            supplier,
            auth_offer,
            auth_rev,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let review_rev = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "qiniu/review-chat".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let review_offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE model_alias = 'qiniu/review-chat'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let valid_until_ms = 2_000_000_000_000i64;
    let business_review = Uuid::new_v4();
    let offer_review = Uuid::new_v4();
    {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('niu.registry_writer', 'v1', true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO provider_qualification_reviews(id,provider_id,supply_rights_sha256,supply_capability_sha256,data_handling_sha256,valid_until) \
             VALUES($1,$2,$3,$4,$5,to_timestamp($6::double precision/1000.0))",
        )
        .bind(business_review)
        .bind(supplier)
        .bind("a".repeat(64))
        .bind("b".repeat(64))
        .bind("c".repeat(64))
        .bind(valid_until_ms)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("UPDATE provider_businesses SET current_qualification_review=$2 WHERE id=$1")
            .bind(supplier)
            .bind(business_review)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO provider_offer_qualification_reviews(id,provider_id,offer_id,rate_revision,model_identity_sha256,protocol_matrix_sha256,protocol_matrix_version,data_handling_sha256,availability_sha256,agreed_rates_sha256,valid_until) \
             VALUES($1,$2,$3,$4,$5,$6,'chat-v1',$7,$8,$9,to_timestamp($10::double precision/1000.0))",
        )
        .bind(offer_review)
        .bind(supplier)
        .bind(review_offer)
        .bind(review_rev)
        .bind("d".repeat(64))
        .bind("e".repeat(64))
        .bind("f".repeat(64))
        .bind("1".repeat(64))
        .bind("2".repeat(64))
        .bind(valid_until_ms)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("UPDATE provider_offers SET current_qualification_review=$2 WHERE id=$1")
            .bind(review_offer)
            .bind(offer_review)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
            .bind(review_offer)
            .execute(&mut *tx)
            .await
            .unwrap();
        let new_generation: i64 = sqlx::query_scalar(
            "INSERT INTO routing_registry_generations(static_identity, compiled, offer_revisions) \
             SELECT g.static_identity, g.compiled, g.offer_revisions \
             FROM routing_registry_active a \
             JOIN routing_registry_generations g ON g.generation = a.generation \
             RETURNING generation",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        sqlx::query("UPDATE routing_registry_active SET generation=$1 WHERE singleton")
            .bind(new_generation)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SELECT set_config('niu.registry_dirty', '0', true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    assert!(
        store
            .supplier_model_available("qiniu/auth-chat")
            .await
            .unwrap()
    );
    assert!(
        store
            .supplier_model_available("qiniu/review-chat")
            .await
            .unwrap()
    );

    // Simulate a fresh upgrade where openai_chat_default_capabilities_v2 has not run yet.
    sqlx::query("DELETE FROM registry_capability_backfills WHERE name = 'openai_chat_default_capabilities_v2'")
        .execute(&pool)
        .await
        .unwrap();

    store.bootstrap_route_registry(vec![], None).await.unwrap();

    // Both models must be upgraded to supports_structured_output = true...
    for alias in ["qiniu/auth-chat", "qiniu/review-chat"] {
        let caps: serde_json::Value =
            sqlx::query_scalar("SELECT capabilities FROM vendor_models WHERE alias = $1")
                .bind(alias)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            caps["supports_structured_output"],
            json!(true),
            "alias={alias}"
        );
        assert_eq!(caps["supports_tool_calls"], json!(true), "alias={alias}");
        assert_eq!(
            caps["supports_streaming_tool_calls"],
            json!(true),
            "alias={alias}"
        );
        // ...and BOTH commercial offers must remain active and routable!
        assert!(
            store.supplier_model_available(alias).await.unwrap(),
            "commercial offer for {alias} must remain available after capability backfill"
        );
    }

    let auth_state: (bool, Option<Uuid>) =
        sqlx::query_as("SELECT active, current_authorization FROM provider_offers WHERE id = $1")
            .bind(auth_offer)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(auth_state, (true, Some(auth_id)));

    let review_state: (bool, Option<Uuid>) = sqlx::query_as(
        "SELECT active, current_qualification_review FROM provider_offers WHERE id = $1",
    )
    .bind(review_offer)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(review_state, (true, Some(offer_review)));

    let invalidations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM provider_audit_events \
         WHERE provider_id = $1 AND action = 'model_qualification_invalidated'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(invalidations, 0);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires PostgreSQL"]
async fn migration_0463_recovers_offers_invalidated_by_legacy_capability_backfill(pool: PgPool) {
    // Run migrations strictly before 0463 (simulating pre-0463 DB impacted by buggy v2 backfill).
    let before_0463: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|m| m.version < 463)
        .cloned()
        .collect();
    Migrator {
        migrations: Cow::Owned(before_0463),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    }
    .run(&pool)
    .await
    .unwrap();

    let identity = "2223456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let store =
        Store::from_pool(pool.clone()).with_route_compiler(Arc::new(StaticTestCompiler(identity)));
    store.bootstrap_route_registry(vec![], None).await.unwrap();

    let supplier = store
        .create_provider_business("Staging Qiniu")
        .await
        .unwrap();
    let vendor_id = Uuid::new_v4();
    store
        .create_vendor_with_personal_owner(
            VendorInput {
                id: vendor_id,
                name: "Qiniu Key".into(),
                adapter: "openai".into(),
                api_base: "https://api.qnaigc.com/v1".into(),
                enabled: true,
                credential_ciphertext: vec![1; 48],
            },
            false,
            Some(supplier),
            None,
        )
        .await
        .unwrap();

    for alias in ["qiniu/recover-auth", "qiniu/revoked-stay-off"] {
        store
            .upsert_vendor_model(
                vendor_id,
                VendorModelInput {
                    alias: alias.into(),
                    upstream_model: alias.replace("qiniu/", ""),
                    public_catalog: true,
                    enabled: true,
                    capabilities: json!({
                        "supports_tool_calls": true,
                        "supports_structured_output": false
                    }),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
    }

    let rev_ok = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "qiniu/recover-auth".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_ok: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE model_alias = 'qiniu/recover-auth'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let auth_ok = store
        .enable_authorized_provider_offer(
            supplier,
            offer_ok,
            rev_ok,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let rev_revoked = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "qiniu/revoked-stay-off".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_revoked: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE model_alias = 'qiniu/revoked-stay-off'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let auth_revoked = store
        .enable_authorized_provider_offer(
            supplier,
            offer_revoked,
            rev_revoked,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Simulate the buggy a08fce41 startup transaction on a pre-0463 database:
    // inserts openai_chat_default_capabilities_v2 and updates vendor_models.capabilities
    // WITHOUT the 0463 trigger guard, tripping supplier_model_requires_new_review.
    {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock(716554)")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SELECT set_config('niu.registry_writer', 'v1', true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO registry_capability_backfills(name) \
             VALUES('openai_chat_default_capabilities_v2')",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE vendor_models \
             SET capabilities = capabilities || '{\"supports_structured_output\":true}'::jsonb, \
                 revision = revision + 1, updated_at = now() \
             WHERE alias IN ('qiniu/recover-auth', 'qiniu/revoked-stay-off')",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        let new_generation: i64 = sqlx::query_scalar(
            "INSERT INTO routing_registry_generations(static_identity, compiled, offer_revisions) \
             SELECT g.static_identity, g.compiled, g.offer_revisions \
             FROM routing_registry_active a \
             JOIN routing_registry_generations g ON g.generation = a.generation \
             RETURNING generation",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        sqlx::query("UPDATE routing_registry_active SET generation=$1 WHERE singleton")
            .bind(new_generation)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SELECT set_config('niu.registry_dirty', '0', true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    // Explicitly revoke the second offer's authorization before 0463 runs.
    store
        .revoke_provider_offer_authorization(
            supplier,
            offer_revoked,
            auth_revoked,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Confirm both offers are currently unavailable before 0463.
    assert!(
        !store
            .supplier_model_available("qiniu/recover-auth")
            .await
            .unwrap()
    );
    assert!(
        !store
            .supplier_model_available("qiniu/revoked-stay-off")
            .await
            .unwrap()
    );

    // Now apply migration 0463!
    MIGRATOR.run(&pool).await.unwrap();

    // The un-revoked offer must be cleanly restored and active.
    assert!(
        store
            .supplier_model_available("qiniu/recover-auth")
            .await
            .unwrap()
    );
    let ok_state: (bool, Option<Uuid>) =
        sqlx::query_as("SELECT active, current_authorization FROM provider_offers WHERE id = $1")
            .bind(offer_ok)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ok_state, (true, Some(auth_ok)));

    // The explicitly revoked offer must stay inactive!
    assert!(
        !store
            .supplier_model_available("qiniu/revoked-stay-off")
            .await
            .unwrap()
    );
    let revoked_state: (bool, Option<Uuid>) =
        sqlx::query_as("SELECT active, current_authorization FROM provider_offers WHERE id = $1")
            .bind(offer_revoked)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(revoked_state, (false, None));
}
