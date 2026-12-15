use niu_storage::{MIGRATOR, ModelReadinessStage, OperatorAuditActor, Store};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn bv1_migration_0490_persists_awaiting_official_reference_and_claims_due_retry(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let provider_id = Uuid::new_v4();
    let vendor_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_businesses (id, name, slug) VALUES ($1, 'Xinghe Test', 'xinghe-bv1')",
    )
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
        INSERT INTO vendors (id, name, adapter, api_base, enabled, credential_ciphertext, credential_effective_revision, key_ordinal)
        VALUES ($1, 'Key 3', 'openai', 'https://api.example.com/v1', TRUE, $2, 1, 3)
        "#,
    )
    .bind(vendor_id)
    .bind(vec![1u8; 40])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership (vendor_id, provider_id) VALUES ($1, $2)")
        .bind(vendor_id)
        .bind(provider_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        r#"
        INSERT INTO vendor_model_readiness (
            vendor_id, provider_id, credential_version, upstream_model,
            canonical_model_id, display_name, stage, pricing_status,
            lease_generation, next_check_at
        )
        VALUES (
            $1, $2, 1, 'Qwen2.5-0.5B-Instruct',
            'qwen2.5-0.5b-instruct', 'Qwen2.5 0.5B Instruct',
            'checking_pricing', 'checking', 2, statement_timestamp()
        )
        "#,
    )
    .bind(vendor_id)
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();

    // Claim work item -> bumps lease_generation 2 -> 3
    let claimed = store
        .claim_due_model_readiness_work("test-worker", 60, Some(provider_id), 10)
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);
    let item = &claimed[0];
    assert_eq!(item.lease_generation, 3);
    assert_eq!(item.pricing_attempt_count, 0);

    // Record `awaiting_official_reference` -> MUST succeed without CHECK violation,
    // increment pricing_attempt_count (0 -> 1), and persist durable retry schedule!
    let updated = store
        .record_model_pricing_outcome(
            item.vendor_id,
            item.provider_id,
            item.credential_version,
            item.lease_generation,
            &item.upstream_model,
            Some("qwen2.5-0.5b-instruct--v3"),
            ModelReadinessStage::AwaitingPricing,
            "awaiting_official_reference",
            Some("account_terms"),
            Some(1),
            true,
            Some("awaiting_official_reference_price"),
            Some(300),
            Some(300),
            false,
        )
        .await
        .unwrap();
    assert!(updated);

    let row = sqlx::query(
        r#"
        SELECT stage, pricing_status, error_code, pricing_attempt_count,
               pricing_next_check_at IS NOT NULL AS has_pricing_next,
               next_check_at IS NOT NULL AS has_next,
               lease_owner IS NULL AS lease_cleared
        FROM vendor_model_readiness
        WHERE vendor_id = $1 AND upstream_model = $2
        "#,
    )
    .bind(vendor_id)
    .bind("Qwen2.5-0.5B-Instruct")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.get::<String, _>("stage"), "awaiting_pricing");
    assert_eq!(
        row.get::<String, _>("pricing_status"),
        "awaiting_official_reference"
    );
    assert_eq!(
        row.get::<Option<String>, _>("error_code").as_deref(),
        Some("awaiting_official_reference_price")
    );
    assert_eq!(row.get::<i32, _>("pricing_attempt_count"), 1);
    assert!(row.get::<bool, _>("has_pricing_next"));
    assert!(row.get::<bool, _>("has_next"));
    assert!(row.get::<bool, _>("lease_cleared"));

    // Discovery summary MUST NOT count a stored discount awaiting official reference as missing agreement!
    let summaries = store.provider_discovery_summaries().await.unwrap();
    let summary = summaries.get(&provider_id).expect("provider summary");
    assert_eq!(summary["awaiting_pricing_models"].as_u64(), Some(0));
    assert_eq!(summary["awaiting_official_reference_models"].as_u64(), Some(1));
    let receipt = summary["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["vendor_id"].as_str() == Some(&vendor_id.to_string()))
        .unwrap();
    assert_eq!(receipt["awaiting_pricing_models"].as_u64(), Some(0));
    assert_eq!(receipt["awaiting_official_reference_models"].as_u64(), Some(1));

    // When next_check_at becomes due, `claim_due_model_readiness_work` MUST claim it for automatic recheck!
    sqlx::query(
        "UPDATE vendor_model_readiness SET next_check_at = statement_timestamp() - interval '1 second' WHERE vendor_id = $1",
    )
    .bind(vendor_id)
    .execute(&pool)
    .await
    .unwrap();
    let due_again = store
        .claim_due_model_readiness_work("test-worker-2", 60, Some(provider_id), 10)
        .await
        .unwrap();
    assert_eq!(due_again.len(), 1);
    assert_eq!(due_again[0].pricing_status, "awaiting_official_reference");
    assert_eq!(due_again[0].pricing_attempt_count, 1);

    // Silence unused import warning if OperatorAuditActor not needed
    let _ = OperatorAuditActor::Installation;
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn bv1_migration_0490_heals_pre_0490_upgraded_rows_and_preserves_ready_supply(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let provider_id = Uuid::new_v4();
    let vendor_ready = Uuid::new_v4();
    let vendor_stuck = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_businesses (id, name, slug) VALUES ($1, 'Xinghe Upgrade', 'xinghe-bv1-upg')",
    )
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();
    for (vid, name, ordinal) in [
        (vendor_ready, "Key 2", 2i32),
        (vendor_stuck, "Key 3", 3i32),
    ] {
        sqlx::query(
            r#"
            INSERT INTO vendors (id, name, adapter, api_base, enabled, credential_ciphertext, credential_effective_revision, key_ordinal)
            VALUES ($1, $2, 'openai', 'https://api.example.com/v1', TRUE, $3, 1, $4)
            "#,
        )
        .bind(vid)
        .bind(name)
        .bind(vec![2u8; 40])
        .bind(ordinal)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO vendor_supplier_ownership (vendor_id, provider_id) VALUES ($1, $2)")
            .bind(vid)
            .bind(provider_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    // Existing ready row (must remain completely preserved)
    sqlx::query(
        r#"
        INSERT INTO vendor_model_readiness (
            vendor_id, provider_id, credential_version, upstream_model,
            canonical_model_id, display_name, stage, pricing_status, pricing_attempt_count
        )
        VALUES (
            $1, $2, 1, 'Qwen2.5-0.5B-Instruct',
            'qwen2.5-0.5b-instruct', 'Qwen2.5 0.5B Instruct',
            'ready', 'existing_offer', 1
        )
        "#,
    )
    .bind(vendor_ready)
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();

    // Pre-0490 upgraded rows: one stuck in terms_required + awaiting_official_reference_price,
    // and one stuck in checking_pricing + checking with an expired lease after CHECK violations.
    sqlx::query(
        r#"
        INSERT INTO vendor_model_readiness (
            vendor_id, provider_id, credential_version, upstream_model,
            canonical_model_id, display_name, stage, pricing_status,
            error_code, pricing_attempt_count, lease_owner, lease_expires_at
        )
        VALUES
        (
            $1, $2, 1, 'Qwen2.5-0.5B-Instruct',
            'qwen2.5-0.5b-instruct', 'Qwen2.5 0.5B Instruct',
            'awaiting_pricing', 'terms_required',
            'awaiting_official_reference_price', 0, 'old-worker', statement_timestamp() - interval '5 minutes'
        ),
        (
            $1, $2, 1, 'Qwen2.5-1.5B-Instruct',
            'qwen2.5-1.5b-instruct', 'Qwen2.5 1.5B Instruct',
            'checking_pricing', 'checking',
            NULL, 0, 'old-worker', statement_timestamp() - interval '5 minutes'
        )
        "#,
    )
    .bind(vendor_stuck)
    .bind(provider_id)
    .execute(&pool)
    .await
    .unwrap();

    // Re-execute 0490 SQL directly (must be idempotent on upgraded DBs!)
    let migration_sql = include_str!("../migrations/0490_awaiting_official_reference_pricing_status.sql");
    sqlx::raw_sql(migration_sql).execute(&pool).await.unwrap();

    // Ready sibling key untouched
    let ready_row = sqlx::query(
        "SELECT stage, pricing_status, pricing_attempt_count FROM vendor_model_readiness WHERE vendor_id = $1",
    )
    .bind(vendor_ready)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ready_row.get::<String, _>("stage"), "ready");
    assert_eq!(ready_row.get::<String, _>("pricing_status"), "existing_offer");
    assert_eq!(ready_row.get::<i32, _>("pricing_attempt_count"), 1);

    // Stuck awaiting_official_reference_price healed to awaiting_official_reference with due retry
    let healed_awaiting = sqlx::query(
        "SELECT pricing_status, lease_owner IS NULL AS lease_cleared, next_check_at IS NOT NULL AS has_next FROM vendor_model_readiness WHERE vendor_id = $1 AND upstream_model = 'Qwen2.5-0.5B-Instruct'",
    )
    .bind(vendor_stuck)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        healed_awaiting.get::<String, _>("pricing_status"),
        "awaiting_official_reference"
    );
    assert!(healed_awaiting.get::<bool, _>("lease_cleared"));
    assert!(healed_awaiting.get::<bool, _>("has_next"));

    // Both healed models are now claimable by the readiness reconciler!
    let claimed = store
        .claim_due_model_readiness_work("reconciler-after-upgrade", 60, Some(provider_id), 10)
        .await
        .unwrap();
    assert_eq!(claimed.len(), 2);
}
