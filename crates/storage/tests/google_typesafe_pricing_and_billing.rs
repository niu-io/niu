use niu_storage::{
    ContextPriceTier, MIGRATOR, ModelReadinessStage, OperatorAuditActor, ProviderOfferInput,
    ProviderOfferSchedule, RequestTokenCategories, Store, TokenRates, VendorModelInput,
};
use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn ready_model_pricing_expiry_is_claimed_without_disrupting_ready_stage(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let provider_id = Uuid::new_v4();
    let vendor_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_businesses (id, name, slug) VALUES ($1, 'Google AI Studio Test', 'google-expiry-test')",
    )
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO vendors (id, name, adapter, api_base, enabled, credential_ciphertext, credential_effective_revision, key_ordinal)
        VALUES ($1, 'Google Key 1', 'gemini', 'https://generativelanguage.googleapis.com/v1beta', TRUE, $2, 1, 1)
        "#,
    )
    .bind(vendor_id)
    .bind(vec![7u8; 40])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership (vendor_id, provider_id) VALUES ($1, $2)")
        .bind(vendor_id)
        .bind(provider_id)
        .execute(&pool)
        .await
        .unwrap();

    // Ready model with future `pricing_next_check_at` (+1 day) must NOT be claimed yet.
    sqlx::query(
        r#"
        INSERT INTO vendor_model_readiness (
            vendor_id, provider_id, credential_version, upstream_model,
            canonical_model_id, display_name, stage, pricing_status,
            pricing_next_check_at, next_check_at
        )
        VALUES (
            $1, $2, 1, 'models/gemini-3.8-flash',
            'google/gemini-3.8-flash', 'Gemini 3.8 Flash',
            'ready', 'quoted',
            statement_timestamp() + interval '1 day', NULL
        )
        "#,
    )
    .bind(vendor_id)
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();

    let not_due = store
        .claim_due_model_readiness_work("worker-a", 60, Some(provider_id), 10)
        .await
        .unwrap();
    assert!(not_due.is_empty());

    // Simulate UTC midnight rollover past `effective_until_inclusive` -> pricing_next_check_at is due!
    sqlx::query(
        "UPDATE vendor_model_readiness SET pricing_next_check_at = statement_timestamp() - interval '1 second' WHERE vendor_id = $1",
    )
    .bind(vendor_id)
    .execute(&pool)
    .await
    .unwrap();

    let due = store
        .claim_due_model_readiness_work("worker-a", 60, Some(provider_id), 10)
        .await
        .unwrap();
    assert_eq!(due.len(), 1);
    let item = &due[0];
    assert_eq!(item.stage, ModelReadinessStage::Ready);
    assert!(item.pricing_next_check_due);
    assert_eq!(item.canonical_model_id, "google/gemini-3.8-flash");

    // Verify DB stage remained 'ready' while leased (zero downtime during price rollover recheck).
    let stage_in_db: String = sqlx::query_scalar(
        "SELECT stage FROM vendor_model_readiness WHERE vendor_id = $1 AND upstream_model = 'models/gemini-3.8-flash'",
    )
    .bind(vendor_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stage_in_db, "ready");

    // Recording refreshed Ready outcome clears lease and persists next rollover check cleanly.
    let updated = store
        .record_model_pricing_outcome(
            item.vendor_id,
            item.provider_id,
            item.credential_version,
            item.lease_generation,
            &item.upstream_model,
            Some("google/gemini-3.8-flash"),
            ModelReadinessStage::Ready,
            "quoted",
            Some("official_list_public"),
            Some(2),
            true,
            None,
            None,
            None,
            false,
        )
        .await
        .unwrap();
    assert!(updated);

    let after = sqlx::query(
        "SELECT stage, pricing_attempt_count, pricing_next_check_at IS NULL AS cleared, lease_owner IS NULL AS lease_cleared FROM vendor_model_readiness WHERE vendor_id = $1",
    )
    .bind(vendor_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(after.get::<String, _>("stage"), "ready");
    assert_eq!(after.get::<i32, _>("pricing_attempt_count"), 1);
    assert!(after.get::<bool, _>("cleared"));
    assert!(after.get::<bool, _>("lease_cleared"));
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn google_context_tiers_and_typesafe_free_output_persist_and_bill_accurately(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let google_provider = Uuid::new_v4();
    let google_vendor = Uuid::new_v4();
    let ts_provider = Uuid::new_v4();
    let ts_vendor = Uuid::new_v4();

    for (pid, name, slug, vid, vname, adapter, api_base) in [
        (
            google_provider,
            "Google AI Studio",
            "google-tier-test",
            google_vendor,
            "Google Key 1",
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta",
        ),
        (
            ts_provider,
            "TypeSafe",
            "typesafe-jev-test",
            ts_vendor,
            "TypeSafe Key 1",
            "openai",
            "https://api.typesafe.ai/v1",
        ),
    ] {
        sqlx::query("INSERT INTO provider_businesses (id, name, slug) VALUES ($1, $2, $3)")
            .bind(pid)
            .bind(name)
            .bind(slug)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            r#"
            INSERT INTO vendors (id, name, adapter, api_base, enabled, credential_ciphertext, credential_effective_revision, key_ordinal)
            VALUES ($1, $2, $3, $4, TRUE, $5, 1, 1)
            "#,
        )
        .bind(vid)
        .bind(vname)
        .bind(adapter)
        .bind(api_base)
        .bind(vec![9u8; 40])
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO vendor_supplier_ownership (vendor_id, provider_id) VALUES ($1, $2)")
            .bind(vid)
            .bind(pid)
            .execute(&pool)
            .await
            .unwrap();
    }

    // 1. Materialize Google Gemini 3.1 Pro Preview route + context-tiered offer (>200k tier!)
    store
        .upsert_vendor_model(
            google_vendor,
            VendorModelInput {
                alias: "google/gemini-3.1-pro-preview".to_owned(),
                upstream_model: "models/gemini-3.1-pro-preview".to_owned(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({"supports_generate_content": true}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let google_tiers = vec![ContextPriceTier {
        minimum_input_tokens: "200001".to_owned(),
        prompt_rate: "4000000000".to_owned(),
        completion_rate: "18000000000".to_owned(),
        cached_prompt_rate: Some("400000000".to_owned()),
        cache_write_prompt_rate: None,
        reasoning_completion_rate: None,
    }];
    let (_offer_id, google_rev, _auth_id) = store
        .publish_and_activate_provider_offer_schedule(
            google_provider,
            &ProviderOfferInput {
                model_alias: "google/gemini-3.1-pro-preview".to_owned(),
                currency: "USD".to_owned(),
                prompt_rate: "2000000000".to_owned(),
                completion_rate: "12000000000".to_owned(),
                expected_revision: None,
            },
            ProviderOfferSchedule {
                cached_prompt_rate: Some(Some("200000000")),
                reasoning_completion_rate: None,
                cache_write_prompt_rate: None,
                context_tiers: Some(&google_tiers),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let persisted_tiers_val: serde_json::Value = sqlx::query_scalar(
        "SELECT context_tiers FROM provider_offer_revisions WHERE id = $1",
    )
    .bind(google_rev)
    .fetch_one(&pool)
    .await
    .unwrap();
    let persisted_tiers: Vec<ContextPriceTier> =
        serde_json::from_value(persisted_tiers_val).unwrap();
    assert_eq!(persisted_tiers.len(), 1);
    assert_eq!(persisted_tiers[0].minimum_input_tokens, "200001");

    // Verify <=200k vs >200k tier selection and exact math:
    assert!(niu_storage::select_context_tier(&persisted_tiers, 200_000).unwrap().is_none());
    let over_200k = niu_storage::select_context_tier(&persisted_tiers, 200_001)
        .unwrap()
        .expect("200,001 input tokens must enter >200k context tier");
    assert_eq!(over_200k.ordinary.prompt, 4_000_000_000);
    assert_eq!(over_200k.ordinary.completion, 18_000_000_000);
    assert_eq!(over_200k.cached_prompt, Some(400_000_000));
    // 250k input (50k cached @ $0.40/1M + 200k uncached @ $4/1M) + 1k output @ $18/1M
    // = $0.02 + $0.80 + $0.018 = $0.838 = 838_000_000 nanos
    let google_over_charge = over_200k
        .ordinary
        .charge_with_cache_write(250_000, 1_000, Some((50_000, 400_000_000)), None, None)
        .unwrap();
    assert_eq!(google_over_charge, 838_000_000);

    // 2. Materialize TypeSafe Jev route + explicit free output offer ($0.042 input / $0 output)
    store
        .upsert_vendor_model(
            ts_vendor,
            VendorModelInput {
                alias: "typesafe/jev-1.15".to_owned(),
                upstream_model: "jev-1.15".to_owned(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let (_ts_offer, ts_rev, _ts_auth) = store
        .publish_and_activate_provider_offer_schedule(
            ts_provider,
            &ProviderOfferInput {
                model_alias: "typesafe/jev-1.15".to_owned(),
                currency: "USD".to_owned(),
                prompt_rate: "42000000".to_owned(),
                completion_rate: "0".to_owned(),
                expected_revision: None,
            },
            ProviderOfferSchedule::default(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let ts_row = sqlx::query(
        "SELECT prompt_rate, completion_rate FROM provider_offer_revisions WHERE id = $1",
    )
    .bind(ts_rev)
    .fetch_one(&pool)
    .await
    .unwrap();
    let ts_rates = TokenRates {
        prompt: ts_row.get("prompt_rate"),
        completion: ts_row.get("completion_rate"),
    };
    assert_eq!(ts_rates.prompt, 42_000_000);
    assert_eq!(ts_rates.completion, 0);
    // Shared-state multi-question call: 1,000 input tokens billed ONCE, 25 free output tokens => 42,000 nanos!
    let ts_payable = ts_rates
        .charge_with_cache_write(1_000, 25, None, None, None)
        .unwrap();
    assert_eq!(ts_payable, 42_000);

    // Verify customer tariff breakdown reconciles explicit $0 output cleanly too!
    let ts_tariff = niu_storage::AttemptCustomerTariff {
        currency: "USD".to_owned(),
        prompt_rate: 42_000_000,
        completion_rate: 0,
        cached_prompt_rate: None,
        reasoning_completion_rate: None,
        cache_write_prompt_rate: None,
        context_tiers: vec![],
        minimum_charge_nanos: 0,
        request_fee_nanos: 0,
    };
    let computed = ts_tariff
        .compute_charge_nanos(
            1_000,
            25,
            Some(RequestTokenCategories {
                cached_input_tokens: None,
                cache_write_input_tokens: None,
                reasoning_output_tokens: None,
            }),
        )
        .unwrap();
    assert_eq!(computed, 42_000);
    let breakdown = ts_tariff
        .compute_breakdown(1_000, 25, None, 42_000)
        .unwrap();
    assert_eq!(breakdown.total_nanos, "42000");
}
