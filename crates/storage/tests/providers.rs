use niu_storage::{
    MIGRATOR, OperatorAuditActor, OperatorRole, OperatorScope, ProviderOfferInput, Store,
    StoreError,
};
use serde_json::json;
use sqlx::PgPool;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn default_review_expiry_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 30 * 24 * 60 * 60 * 1000
}

/// Seed the retired hash-review records directly. The write API is gone, but
/// existing reviews must retain their original eligibility and expiry meaning.
async fn seed_legacy_review(
    pool: &PgPool,
    supplier: Uuid,
    offer: Uuid,
    revision: Uuid,
    valid_until_ms: i64,
) {
    let business_review = Uuid::new_v4();
    sqlx::query("INSERT INTO provider_qualification_reviews(id,provider_id,supply_rights_sha256,supply_capability_sha256,data_handling_sha256,valid_until) VALUES($1,$2,$3,$4,$5,to_timestamp($6::double precision/1000.0))")
        .bind(business_review).bind(supplier).bind("a".repeat(64)).bind("b".repeat(64))
        .bind("c".repeat(64)).bind(valid_until_ms).execute(pool).await.unwrap();
    sqlx::query("UPDATE provider_businesses SET current_qualification_review=$2 WHERE id=$1")
        .bind(supplier)
        .bind(business_review)
        .execute(pool)
        .await
        .unwrap();
    let offer_review = Uuid::new_v4();
    sqlx::query("INSERT INTO provider_offer_qualification_reviews(id,provider_id,offer_id,rate_revision,model_identity_sha256,protocol_matrix_sha256,protocol_matrix_version,data_handling_sha256,availability_sha256,agreed_rates_sha256,valid_until) VALUES($1,$2,$3,$4,$5,$6,'chat-v1',$7,$8,$9,to_timestamp($10::double precision/1000.0))")
        .bind(offer_review).bind(supplier).bind(offer).bind(revision)
        .bind("d".repeat(64)).bind("e".repeat(64)).bind("f".repeat(64))
        .bind("1".repeat(64)).bind("2".repeat(64)).bind(valid_until_ms)
        .execute(pool).await.unwrap();
    sqlx::query(
        "UPDATE provider_offers SET current_qualification_review=$3 WHERE provider_id=$1 AND id=$2",
    )
    .bind(supplier)
    .bind(offer)
    .bind(offer_review)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn provider_earnings_pin_rates_reconcile_and_settle_exactly_once(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let operator = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "supplier member",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Test supplier")
        .await
        .unwrap();
    let other = store
        .create_provider_business("Other supplier")
        .await
        .unwrap();
    assert!(
        store
            .provider_memberships(operator.operator_id)
            .await
            .unwrap()
            .is_empty()
    );
    store
        .set_provider_member(supplier, operator.operator_id, "manager", true)
        .await
        .unwrap();
    assert!(
        store
            .provider_member(supplier, operator.operator_id, true)
            .await
            .unwrap()
    );
    assert!(
        !store
            .provider_member(other, operator.operator_id, false)
            .await
            .unwrap()
    );
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'test upstream','openai','https://example.com/v1',$2)").bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('test-model',$1,'qwen/test',$2)").bind(vendor).bind(json!({})).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)")
        .bind(vendor)
        .bind(supplier)
        .execute(&pool)
        .await
        .unwrap();
    let mut rate = ProviderOfferInput {
        model_alias: "test-model".into(),
        currency: "USD".into(),
        prompt_rate: "1000000000".into(),
        completion_rate: "2000000000".into(),
        expected_revision: None,
    };
    let revision = store.publish_provider_offer(supplier, &rate).await.unwrap();
    assert!(!store.supplier_model_available("test-model").await.unwrap());
    assert_eq!(
        store.vendor_models_with_availability(vendor).await.unwrap()[0]["available"],
        false
    );
    assert!(
        store
            .supplier_model_available("legacy-route-without-offer")
            .await
            .unwrap()
    );
    assert!(store.publish_provider_offer(other, &rate).await.is_err());
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='test-model'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let op = store.create_operation(scope, "test-model").await.unwrap();
    let attempt = store
        .prepare_attempt(scope, op, "test-model", "route-v1")
        .await
        .unwrap();
    assert!(
        store
            .bind_provider_offer(
                scope,
                attempt,
                "test-model",
                "qwen/test",
                Some("https://example.com/v1"),
            )
            .await
            .is_err()
    );
    store
        .enable_authorized_provider_offer(
            supplier,
            offer,
            revision,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert!(store.supplier_model_available("test-model").await.unwrap());
    assert_eq!(
        store.vendor_models_with_availability(vendor).await.unwrap()[0]["available"],
        true
    );
    assert!(
        !store
            .unavailable_supplier_models()
            .await
            .unwrap()
            .contains(&"test-model".to_owned())
    );
    store
        .bind_provider_offer(
            scope,
            attempt,
            "test-model",
            "qwen/test",
            Some("https://example.com/v1"),
        )
        .await
        .unwrap();
    let retail = ProviderOfferInput {
        prompt_rate: "4000000000".into(),
        completion_rate: "8000000000".into(),
        model_alias: rate.model_alias.clone(),
        currency: rate.currency.clone(),
        expected_revision: None,
    };
    store.publish_customer_tariff(scope, &retail).await.unwrap();
    store
        .bind_customer_tariff(scope, attempt, "test-model")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
    )
    .bind(attempt)
    .execute(&pool)
    .await
    .unwrap();
    store.accrue_provider_earning(attempt).await.unwrap();
    let unresolved = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(unresolved["traffic"]["unresolved"], "1");
    assert!(unresolved["balances"].as_array().unwrap().is_empty());
    rate.expected_revision = Some(revision);
    rate.prompt_rate = "9000000000".into();
    let updated_revision = store.publish_provider_offer(supplier, &rate).await.unwrap();
    let updated = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(
        updated["offers"][0]["revision"],
        updated_revision.to_string()
    );
    assert_eq!(updated["offers"][0]["prompt_rate"], "9000000000");
    assert_eq!(updated["offers"][0]["active"], false);
    assert_eq!(updated["offers"][0]["qualified"], false);
    assert!(
        store
            .unavailable_supplier_models()
            .await
            .unwrap()
            .contains(&"test-model".to_owned())
    );
    assert!(!store.supplier_model_available("test-model").await.unwrap());
    // Reusing the former revision cannot replace a newer agreed rate.
    assert!(store.publish_provider_offer(supplier, &rate).await.is_err());
    let preserved = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(preserved["offers"], updated["offers"]);
    rate.expected_revision = Some(updated_revision);
    let competing = ProviderOfferInput {
        model_alias: rate.model_alias.clone(),
        currency: rate.currency.clone(),
        prompt_rate: "7000000000".into(),
        completion_rate: rate.completion_rate.clone(),
        expected_revision: Some(updated_revision),
    };
    let (first_edit, second_edit) = tokio::join!(
        store.publish_provider_offer(supplier, &rate),
        store.publish_provider_offer(supplier, &competing)
    );
    assert_ne!(first_edit.is_ok(), second_edit.is_ok());
    let winning_revision = first_edit.or(second_edit).unwrap();
    let concurrent = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(
        concurrent["offers"][0]["revision"],
        winning_revision.to_string()
    );
    assert_eq!(concurrent["offers"][0]["active"], false);
    assert_eq!(concurrent["offers"][0]["qualified"], false);
    store
        .complete_and_settle(scope, attempt, Some((1_000_000, 500_000)))
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        store.accrue_provider_earning(attempt),
        store.accrue_provider_earning(attempt)
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(
        store.customer_billing(scope).await.unwrap()["balances"][0]["charged_nanos"],
        "8000000000"
    );
    let report = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(report["balances"][0]["earned_nanos"], "2000000000");
    assert_eq!(report["balances"][0]["unpaid_nanos"], "2000000000");
    assert_eq!(report["earnings"].as_array().unwrap().len(), 1);
    assert_eq!(report["daily"].as_array().unwrap().len(), 1);
    assert!(report.to_string().find("credential").is_none());
    assert!(
        store
            .record_provider_settlement(other, Uuid::new_v4(), "payment", &[attempt])
            .await
            .is_err()
    );
    let key = Uuid::new_v4();
    let payment_attempts = [attempt];
    let (first, second) = tokio::join!(
        store.record_provider_settlement(supplier, key, "external-payment-1", &payment_attempts),
        store.record_provider_settlement(supplier, key, "external-payment-1", &payment_attempts)
    );
    assert_eq!(first.unwrap(), second.unwrap());
    assert!(
        store
            .record_provider_settlement(supplier, key, "changed-reference", &[attempt])
            .await
            .is_err()
    );
    assert!(
        store
            .record_provider_settlement(supplier, Uuid::new_v4(), "another-payment", &[attempt])
            .await
            .is_err()
    );
    let report = store.provider_dashboard(supplier, 30).await.unwrap();
    assert_eq!(report["balances"][0]["unpaid_nanos"], "0");
    assert_eq!(report["balances"][0]["paid_nanos"], "2000000000");
    assert_eq!(report["earnings"][0]["status"], "paid");
    let offer = Uuid::parse_str(report["offers"][0]["id"].as_str().unwrap()).unwrap();
    store
        .set_provider_offer_active(supplier, offer, operator.operator_id, false)
        .await
        .unwrap();
    let attempt2 = store
        .prepare_attempt(scope, op, "test-model", "route-v1")
        .await
        .unwrap();
    assert!(
        store
            .bind_provider_offer(
                scope,
                attempt2,
                "test-model",
                "qwen/test",
                Some("https://example.com/v1")
            )
            .await
            .is_err()
    );
    store
        .set_provider_member(supplier, operator.operator_id, "manager", false)
        .await
        .unwrap();
    assert!(
        store
            .provider_memberships(operator.operator_id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .set_provider_offer_active(supplier, offer, operator.operator_id, true)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE provider_earnings SET amount_nanos=0")
            .execute(&pool)
            .await
            .is_err()
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn provider_period_settlement_selects_unpaid_earnings_by_currency_and_cutoff(pool: PgPool) {
    const DAY_MS: i64 = 86_400_000;
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let supplier = store
        .create_provider_business("Period settlement provider")
        .await
        .unwrap();
    let operator = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "period settlement operator",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_provider_member(supplier, operator.operator_id, "manager", true)
        .await
        .unwrap();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let cutoff_ms = now_ms;
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'period upstream','openai','https://example.com/v1',$2)")
        .bind(vendor)
        .bind(vec![1u8; 48])
        .execute(&pool)
        .await
        .unwrap();
    for (alias, upstream) in [
        ("period-model", "qwen/period"),
        ("period-model-eur", "qwen/period-eur"),
    ] {
        sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES($1,$2,$3,$4)")
            .bind(alias)
            .bind(vendor)
            .bind(upstream)
            .bind(json!({}))
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)")
        .bind(vendor)
        .bind(supplier)
        .execute(&pool)
        .await
        .unwrap();
    let usd_revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "period-model".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let usd_offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='period-model'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            supplier,
            usd_offer,
            usd_revision,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let eur_revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "period-model-eur".into(),
                currency: "EUR".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let eur_offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='period-model-eur'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            supplier,
            eur_offer,
            eur_revision,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let usd_operation = store.create_operation(scope, "period-model").await.unwrap();
    let eur_operation = store
        .create_operation(scope, "period-model-eur")
        .await
        .unwrap();
    let attempt_a = store
        .prepare_attempt(scope, usd_operation, "period-model", "route-v1")
        .await
        .unwrap();
    let attempt_b = store
        .prepare_attempt(scope, usd_operation, "period-model", "route-v1")
        .await
        .unwrap();
    let attempt_c = store
        .prepare_attempt(scope, usd_operation, "period-model", "route-v1")
        .await
        .unwrap();
    let attempt_d = store
        .prepare_attempt(scope, eur_operation, "period-model-eur", "route-v1")
        .await
        .unwrap();
    for attempt in [attempt_a, attempt_b, attempt_c] {
        store
            .bind_provider_offer(
                scope,
                attempt,
                "period-model",
                "qwen/period",
                Some("https://example.com/v1"),
            )
            .await
            .unwrap();
    }
    store
        .bind_provider_offer(
            scope,
            attempt_d,
            "period-model-eur",
            "qwen/period-eur",
            Some("https://example.com/v1"),
        )
        .await
        .unwrap();
    for attempt in [attempt_a, attempt_b, attempt_c, attempt_d] {
        sqlx::query(
            "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
        )
        .bind(attempt)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (attempt, revision, currency, amount, created_ms) in [
        (
            attempt_a,
            usd_revision,
            "USD",
            1_000_000_000i64,
            now_ms - 3 * DAY_MS,
        ),
        (
            attempt_b,
            usd_revision,
            "USD",
            2_000_000_000i64,
            now_ms - 2 * DAY_MS,
        ),
        (
            attempt_c,
            usd_revision,
            "USD",
            3_000_000_000i64,
            now_ms + DAY_MS,
        ),
        (
            attempt_d,
            eur_revision,
            "EUR",
            4_000_000_000i64,
            now_ms - DAY_MS,
        ),
    ] {
        sqlx::query("INSERT INTO provider_earnings(attempt_id,provider_id,revision_id,currency,amount_nanos,prompt_tokens,completion_tokens,created_at) VALUES($1,$2,$3,$4,$5,1,1,to_timestamp($6::bigint / 1000.0))")
            .bind(attempt)
            .bind(supplier)
            .bind(revision)
            .bind(currency)
            .bind(amount)
            .bind(created_ms)
            .execute(&pool)
            .await
            .unwrap();
    }
    let preview = store
        .preview_provider_period_settlement(supplier, "USD", None, cutoff_ms)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.entry_count, 2);
    assert_eq!(preview.amount_nanos, "3000000000");
    assert_eq!(preview.remaining_unpaid_nanos, "3000000000");
    assert_eq!(preview.remaining_entry_count, 1);
    let partial = store
        .preview_provider_period_settlement(
            supplier,
            "USD",
            Some(now_ms - 2 * DAY_MS - DAY_MS / 2),
            cutoff_ms,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(partial.entry_count, 1);
    assert_eq!(partial.amount_nanos, "2000000000");
    assert_eq!(partial.remaining_unpaid_nanos, "4000000000");
    assert_eq!(partial.remaining_entry_count, 2);
    assert!(
        store
            .preview_provider_period_settlement(Uuid::new_v4(), "USD", None, cutoff_ms)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        store
            .preview_provider_period_settlement(supplier, "usd", None, cutoff_ms)
            .await,
        Err(StoreError::InvalidProviderSettlement)
    ));
    assert!(matches!(
        store
            .preview_provider_period_settlement(supplier, "USD", Some(cutoff_ms), cutoff_ms)
            .await,
        Err(StoreError::InvalidProviderSettlement)
    ));
    let key = Uuid::new_v4();
    let first = store
        .record_provider_period_settlement(supplier, key, "period-payment", "USD", None, cutoff_ms)
        .await
        .unwrap();
    assert_eq!(first.amount_nanos, "3000000000");
    assert_eq!(first.entry_count, 2);
    assert_eq!(first.remaining_unpaid_nanos, "3000000000");
    assert_eq!(first.remaining_entry_count, 1);
    let replay = store
        .record_provider_period_settlement(supplier, key, "period-payment", "USD", None, cutoff_ms)
        .await
        .unwrap();
    assert_eq!(replay.id, first.id);
    assert_eq!(replay.amount_nanos, first.amount_nanos);
    assert!(matches!(
        store
            .record_provider_period_settlement(
                supplier,
                key,
                "period-payment",
                "USD",
                None,
                cutoff_ms - DAY_MS,
            )
            .await,
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        store
            .record_provider_period_settlement(
                supplier,
                key,
                "period-payment",
                "EUR",
                None,
                cutoff_ms,
            )
            .await,
        Err(StoreError::Conflict)
    ));
    let legacy = store
        .record_provider_settlement(supplier, Uuid::new_v4(), "legacy-payment", &[attempt_c])
        .await
        .unwrap();
    assert_ne!(legacy, first.id);
    let settled = store
        .preview_provider_period_settlement(supplier, "USD", None, cutoff_ms)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.entry_count, 0);
    assert_eq!(settled.amount_nanos, "0");
    assert_eq!(settled.remaining_unpaid_nanos, "0");
    assert_eq!(settled.remaining_entry_count, 0);
    let report = store.provider_dashboard(supplier, 30).await.unwrap();
    let balances = report["balances"].as_array().unwrap();
    let usd = balances
        .iter()
        .find(|balance| balance["currency"] == "USD")
        .unwrap();
    assert_eq!(usd["unpaid_nanos"], "0");
    assert_eq!(usd["paid_nanos"], "6000000000");
    let eur = balances
        .iter()
        .find(|balance| balance["currency"] == "EUR")
        .unwrap();
    assert_eq!(eur["unpaid_nanos"], "4000000000");
    let audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM provider_audit_events WHERE provider_id=$1 AND action='external_payment_recorded'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 2);
    let entries: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_settlement_entries WHERE provider_id=$1")
            .bind(supplier)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(entries, 3);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn expired_supplier_evidence_blocks_a_bound_attempt_before_dispatch(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let supplier = store
        .create_provider_business("Expiring supplier")
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'expiring upstream','openai','https://example.com/v1',$2)")
        .bind(vendor)
        .bind(vec![1u8; 48])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('expiring-model',$1,'maker/model',$2)")
        .bind(vendor)
        .bind(json!({}))
        .execute(&pool)
        .await
        .unwrap();
    let revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "expiring-model".into(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "2000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='expiring-model'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    // Historical review records keep their original expiry semantics.
    let valid_until_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 1200;
    seed_legacy_review(&pool, supplier, offer, revision, valid_until_ms).await;
    sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
        .bind(offer)
        .execute(&pool)
        .await
        .unwrap();

    let operation = store
        .create_operation(scope, "expiring-model")
        .await
        .unwrap();
    let attempt = store
        .prepare_attempt(scope, operation, "expiring-model", "route-v1")
        .await
        .unwrap();
    store
        .bind_provider_offer(
            scope,
            attempt,
            "expiring-model",
            "maker/model",
            Some("https://example.com/v1"),
        )
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    let error = sqlx::query(
        "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
    )
    .bind(attempt)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        error
            .as_database_error()
            .and_then(|database_error| database_error.code())
            .as_deref(),
        Some("P0007")
    );
    assert_eq!(
        store
            .attempt(scope, attempt)
            .await
            .unwrap()
            .unwrap()
            .execution,
        "not_sent"
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn material_supplier_route_changes_require_new_qualification(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let supplier = store
        .create_provider_business("Route review fixture")
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'review route','openai','https://example.com/v1',$2)")
        .bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('review-model',$1,'model-original','{}')")
        .bind(vendor).execute(&pool).await.unwrap();
    let revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "review-model".into(),
                currency: "USD".into(),
                prompt_rate: "1".into(),
                completion_rate: "2".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar("SELECT id FROM provider_offers WHERE provider_id=$1")
        .bind(supplier)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'replacement review route','openai','https://replacement.example/v1',$2)")
        .bind(Uuid::new_v4()).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    for mutation in [
        "UPDATE vendors SET api_base='https://other.example/v1' WHERE id=$1",
        "UPDATE vendors SET credential_ciphertext=decode(repeat('02',48),'hex') WHERE id=$1",
        "UPDATE vendors SET adapter='openrouter' WHERE id=$1",
        "UPDATE vendor_models SET upstream_model='model-other' WHERE vendor_id=$1",
        "UPDATE vendor_models SET capabilities='{\"tools\":true}' WHERE vendor_id=$1",
        "UPDATE vendor_models SET vendor_id=(SELECT id FROM vendors WHERE name='replacement review route') WHERE vendor_id=$1",
    ] {
        seed_legacy_review(&pool, supplier, offer, revision, default_review_expiry_ms()).await;
        sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
            .bind(offer)
            .execute(&pool)
            .await
            .unwrap();
        let scope = store.default_workspace().await.unwrap();
        let operation = store.create_operation(scope, "review-model").await.unwrap();
        let pending = store
            .prepare_attempt(scope, operation, "review-model", "review-route")
            .await
            .unwrap();
        let upstream: String = sqlx::query_scalar(
            "SELECT upstream_model FROM vendor_models WHERE alias='review-model'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let endpoint: String = sqlx::query_scalar("SELECT api_base FROM vendors WHERE id=$1")
            .bind(vendor)
            .fetch_one(&pool)
            .await
            .unwrap();
        store
            .bind_provider_offer(scope, pending, "review-model", &upstream, Some(&endpoint))
            .await
            .unwrap();
        for disabled in [
            "UPDATE vendors SET enabled=FALSE WHERE id=$1",
            "UPDATE vendor_models SET enabled=FALSE WHERE vendor_id=$1",
        ] {
            let mut switch = pool.begin().await.unwrap();
            sqlx::query(disabled)
                .bind(vendor)
                .execute(&mut *switch)
                .await
                .unwrap();
            // Availability changes preserve qualification but still deny dispatch.
            let qualified: bool = sqlx::query_scalar("SELECT niu_offer_qualification_current(provider_id,id,current_revision) FROM provider_offers WHERE id=$1")
                .bind(offer).fetch_one(&mut *switch).await.unwrap();
            assert!(qualified);
            let available: bool =
                sqlx::query_scalar("SELECT niu_supplier_model_route_available('review-model')")
                    .fetch_one(&mut *switch)
                    .await
                    .unwrap();
            assert!(!available);

            let error = sqlx::query(
                "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
            )
            .bind(pending)
            .execute(&mut *switch)
            .await
            .unwrap_err();
            assert_eq!(
                error.as_database_error().and_then(|e| e.code()).as_deref(),
                Some("P0007")
            );
            switch.rollback().await.unwrap();
            assert_eq!(
                store
                    .attempt(scope, pending)
                    .await
                    .unwrap()
                    .unwrap()
                    .execution,
                "not_sent"
            );
        }
        // Display-name edits and unchanged connection values preserve the review.
        sqlx::query("UPDATE vendors SET name='renamed route',api_base=api_base WHERE id=$1")
            .bind(vendor)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            store
                .supplier_model_available("review-model")
                .await
                .unwrap()
        );
        let mut rollback = pool.begin().await.unwrap();
        sqlx::query(mutation)
            .bind(vendor)
            .execute(&mut *rollback)
            .await
            .unwrap();
        let available: bool = sqlx::query_scalar("SELECT niu_offer_qualification_current(provider_id,id,current_revision) FROM provider_offers WHERE id=$1")
            .bind(offer).fetch_one(&mut *rollback).await.unwrap();
        assert!(!available);
        rollback.rollback().await.unwrap();
        assert!(
            store
                .supplier_model_available("review-model")
                .await
                .unwrap()
        );
        sqlx::query(mutation)
            .bind(vendor)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            !store
                .supplier_model_available("review-model")
                .await
                .unwrap()
        );
        let state: (bool, Option<Uuid>) = sqlx::query_as(
            "SELECT active,current_qualification_review FROM provider_offers WHERE id=$1",
        )
        .bind(offer)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(state, (false, None));
        assert!(
            sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
                .bind(offer)
                .execute(&pool)
                .await
                .is_err()
        );
        // A historical review for the changed route must not revive an already
        // prepared request.
        seed_legacy_review(&pool, supplier, offer, revision, default_review_expiry_ms()).await;
        sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
            .bind(offer)
            .execute(&pool)
            .await
            .unwrap();
        let error = sqlx::query(
            "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
        )
        .bind(pending)
        .execute(&pool)
        .await
        .unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("P0007")
        );
        assert_eq!(
            store
                .attempt(scope, pending)
                .await
                .unwrap()
                .unwrap()
                .execution,
            "not_sent"
        );
    }
    let retained: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM provider_offer_qualification_reviews WHERE offer_id=$1",
    )
    .bind(offer)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retained, 12);
    let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM provider_audit_events WHERE provider_id=$1 AND action IN ('route_qualification_invalidated','model_qualification_invalidated')")
        .bind(supplier).fetch_one(&pool).await.unwrap();
    assert_eq!(audited, 6);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn supplier_configuration_counts_do_not_confuse_saved_disabled_and_qualified(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let supplier = store.create_provider_business("Setup test").await.unwrap();
    let other = store
        .create_provider_business("Other supplier")
        .await
        .unwrap();
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'Setup key','openai','https://example.com/v1',$2)").bind(vendor).bind(vec![1u8;48]).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership(vendor_id,provider_id) VALUES($1,$2)")
        .bind(vendor)
        .bind(supplier)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities,enabled) VALUES('setup-enabled',$1,'model-one','{}',true),('setup-disabled',$1,'model-two','{}',false)").bind(vendor).execute(&pool).await.unwrap();
    sqlx::query(
        "UPDATE provider_businesses SET logo_url='https://example.com/logo.svg' WHERE id=$1",
    )
    .bind(supplier)
    .execute(&pool)
    .await
    .unwrap();
    let rows = store.provider_businesses().await.unwrap();
    let setup = rows
        .iter()
        .find(|row| row["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(setup["logo_url"], "https://example.com/logo.svg");
    assert_eq!(setup["api_keys"], 1);
    assert_eq!(setup["models"], 2);
    assert_eq!(setup["ready_offers"], 0);
    assert_eq!(setup["enabled_api_keys"], 1);
    assert_eq!(setup["enabled_model_routes"], 1);
    let unrelated = rows
        .iter()
        .find(|row| row["id"] == other.to_string())
        .unwrap();
    assert_eq!(unrelated["logo_url"], "");
    assert_eq!(unrelated["enabled_model_routes"], 0);
    // An enabled API key and route alone do not make any commercial offer ready.
    let rate = ProviderOfferInput {
        model_alias: "setup-enabled".into(),
        currency: "USD".into(),
        prompt_rate: "1000000000".into(),
        completion_rate: "2000000000".into(),
        expected_revision: None,
    };
    let revision = store.publish_provider_offer(supplier, &rate).await.unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='setup-enabled'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let rows = store.provider_businesses().await.unwrap();
    let setup = rows
        .iter()
        .find(|row| row["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(setup["offers"], 1);
    assert_eq!(setup["ready_offers"], 0);
    store
        .enable_authorized_provider_offer(
            supplier,
            offer,
            revision,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let rows = store.provider_businesses().await.unwrap();
    let setup = rows
        .iter()
        .find(|row| row["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(setup["ready_offers"], 1);
    sqlx::query("UPDATE vendors SET enabled=false WHERE id=$1")
        .bind(vendor)
        .execute(&pool)
        .await
        .unwrap();
    let rows = store.provider_businesses().await.unwrap();
    let setup = rows
        .iter()
        .find(|row| row["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(setup["api_keys"], 1);
    assert_eq!(setup["configured_api_keys"], 1);
    assert_eq!(setup["models"], 2);
    assert_eq!(setup["enabled_api_keys"], 0);
    assert_eq!(setup["ready_offers"], 0);
    assert_eq!(setup["enabled_model_routes"], 0);
    sqlx::query("UPDATE vendors SET credential_ciphertext='\\x'::bytea WHERE id=$1")
        .bind(vendor)
        .execute(&pool)
        .await
        .unwrap();
    let rows = store.provider_businesses().await.unwrap();
    let erased = rows
        .iter()
        .find(|row| row["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(erased["api_keys"], 1);
    assert_eq!(erased["configured_api_keys"], 0);
    assert_eq!(erased["enabled_api_keys"], 0);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn provider_model_policy_defaults_validation_and_discovery_filtering(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let supplier = store
        .create_provider_business("Qiniu Policy Test")
        .await
        .unwrap();

    let profile = store.supplier_profile(supplier).await.unwrap().unwrap();
    assert_eq!(profile.model_access_mode, "all");
    assert_eq!(profile.default_discount_bps, 10000);
    assert!(profile.allowlisted_models.is_empty());
    assert!(profile.blocklisted_models.is_empty());

    assert!(matches!(
        store
            .update_supplier_profile(
                supplier,
                &niu_storage::SupplierProfileUpdate {
                    name: profile.name.clone(),
                    model_access_mode: Some("invalid-mode".into()),
                    ..Default::default()
                },
            )
            .await,
        Err(StoreError::InvalidAccount)
    ));
    assert!(matches!(
        store
            .update_supplier_profile(
                supplier,
                &niu_storage::SupplierProfileUpdate {
                    name: profile.name.clone(),
                    default_discount_bps: Some(0),
                    ..Default::default()
                },
            )
            .await,
        Err(StoreError::InvalidAccount)
    ));

    let updated = store
        .update_supplier_profile(
            supplier,
            &niu_storage::SupplierProfileUpdate {
                name: profile.name.clone(),
                model_access_mode: Some("blocklist".into()),
                default_discount_bps: Some(8500),
                allowlisted_models: Some(vec![
                    " z-model ".into(),
                    "a-model".into(),
                    "a-model".into(),
                ]),
                blocklisted_models: Some(vec!["blocked/model".into()]),
                expected_revision: Some(profile.revision),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.model_access_mode, "blocklist");
    assert_eq!(updated.default_discount_bps, 8500);
    assert_eq!(updated.allowlisted_models, vec!["a-model", "z-model"]);
    assert_eq!(updated.blocklisted_models, vec!["blocked/model"]);

    let directory = store.provider_businesses().await.unwrap();
    let row = directory
        .iter()
        .find(|item| item["id"] == supplier.to_string())
        .unwrap();
    assert_eq!(row["model_access_mode"], "blocklist");
    assert_eq!(row["default_discount_bps"], 8500);

    let vendor = store
        .create_vendor_with_access_scope(
            niu_storage::VendorInput {
                id: Uuid::new_v4(),
                name: "Qiniu Internal".into(),
                adapter: "openai".into(),
                api_base: "https://api.qnaigc.com/v1".into(),
                enabled: true,
                credential_ciphertext: vec![7u8; 48],
            },
            false,
            Some(supplier),
            Some(scope.organization_id),
            niu_storage::VendorAccessScope::Internal,
        )
        .await
        .unwrap();

    let imported = store
        .import_discovered_vendor_models(
            vendor.id,
            vendor.revision,
            vec![
                niu_storage::VendorModelInput {
                    alias: "allowed/model".into(),
                    upstream_model: "allowed/model".into(),
                    public_catalog: false,
                    enabled: true,
                    capabilities: json!({"chat": true}),
                    pricing: None,
                    expected_revision: None,
                },
                niu_storage::VendorModelInput {
                    alias: "blocked/model".into(),
                    upstream_model: "blocked/model".into(),
                    public_catalog: false,
                    enabled: true,
                    capabilities: json!({"chat": true}),
                    pricing: None,
                    expected_revision: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(imported, 2);

    let models = store.vendor_models(vendor.id).await.unwrap();
    let allowed = models.iter().find(|m| m.alias == "allowed/model").unwrap();
    let blocked = models.iter().find(|m| m.alias == "blocked/model").unwrap();
    assert!(allowed.enabled);
    assert!(!blocked.enabled);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn key_only_rotation_preserves_offers_and_clears_model_health_while_endpoint_change_invalidates(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let supplier = store
        .create_provider_business("Rotation Provider")
        .await
        .unwrap();
    let vendor = store
        .create_vendor_for_supplier(
            niu_storage::VendorInput {
                id: Uuid::new_v4(),
                name: "Primary OpenRouter Key".into(),
                adapter: "openrouter".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                credential_ciphertext: vec![1u8; 48],
            },
            false,
            Some(supplier),
        )
        .await
        .unwrap();
    store
        .upsert_vendor_model(
            vendor.id,
            niu_storage::VendorModelInput {
                alias: "openrouter/cn-fast".into(),
                upstream_model: "qwen/qwen3-coder".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({"chat": true}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "openrouter/cn-fast".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar("SELECT id FROM provider_offers WHERE provider_id=$1")
        .bind(supplier)
        .fetch_one(&pool)
        .await
        .unwrap();
    seed_legacy_review(&pool, supplier, offer, revision, default_review_expiry_ms()).await;
    sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
        .bind(offer)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        store
            .supplier_model_available("openrouter/cn-fast")
            .await
            .unwrap()
    );

    // An imported model awaiting activation must not look like a key cooldown.
    sqlx::query("UPDATE vendor_models SET enabled=false WHERE alias='openrouter/cn-fast'")
        .execute(&pool)
        .await
        .unwrap();
    let pending = store
        .vendor_models_with_availability(vendor.id)
        .await
        .unwrap();
    assert_eq!(pending[0]["upstream_isolated"], false);
    assert!(pending[0]["health_issue"].is_null());
    let page = store
        .provider_offer_page(supplier, None, 1)
        .await
        .unwrap()
        .unwrap();
    assert!(page["data"][0]["health_issue"].is_null());
    sqlx::query("UPDATE vendor_models SET enabled=true WHERE alias='openrouter/cn-fast'")
        .execute(&pool)
        .await
        .unwrap();

    // Seed an active per-model health exclusion on this key.
    store
        .record_vendor_model_unhealthy(vendor.id, "openrouter/cn-fast", "refused", Some(403), 900)
        .await
        .unwrap();
    let health = store.list_vendor_model_health(vendor.id).await.unwrap();
    assert_eq!(health.len(), 1);
    assert!(health[0].active_unhealthy);

    // All inventory views must agree while the offer is still qualified.
    let directory = store.provider_businesses().await.unwrap();
    let row = directory
        .iter()
        .find(|p| p["id"] == json!(supplier))
        .unwrap();
    assert_eq!(row["ready_offers"], 0);
    assert_eq!(row["isolated_offers"], 1);
    let page = store
        .provider_offer_page(supplier, None, 1)
        .await
        .unwrap()
        .unwrap();
    let models = store
        .vendor_models_with_availability(vendor.id)
        .await
        .unwrap();
    let item = &page["data"][0];
    assert_eq!(item["route_configured_enabled"], true);
    assert_eq!(item["route_ready"], false);
    assert_eq!(item["health_issue"], "upstream_refused");
    assert_eq!(item["health_issue"], models[0]["health_issue"]);
    assert_eq!(item["upstream_isolated"], true);
    assert_eq!(models[0]["available"], false);

    // Direct api_key overwrite via update_vendor_with_actor on an active connection
    // MUST be rejected (SafeKeyRotationRequired) without deleting health isolation
    // or re-authorizing commercial offers!
    let res = store
        .update_vendor_with_actor(
            vendor.id,
            niu_storage::VendorUpdate {
                name: "Primary OpenRouter Key".into(),
                api_base: "https://openrouter.ai/api/v1/".into(),
                enabled: true,
                expected_revision: vendor.revision,
                credential_ciphertext: Some(vec![2u8; 48]),
            },
            OperatorAuditActor::Installation,
            true,
        )
        .await;
    assert!(
        matches!(res, Err(StoreError::SafeKeyRotationRequired)),
        "direct PUT key overwrite on active connection must require safe candidate rotation"
    );
    let health_after_rejected = store.list_vendor_model_health(vendor.id).await.unwrap();
    assert_eq!(health_after_rejected.len(), 1);
    assert!(health_after_rejected[0].active_unhealthy);

    // Metadata-only edits (rename, disable->enable toggle, api_base edit) must
    // NEVER launder per-model health isolation!
    let (renamed, reauth_rename) = store
        .update_vendor_with_actor(
            vendor.id,
            niu_storage::VendorUpdate {
                name: "Primary OpenRouter Key Renamed".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                expected_revision: vendor.revision,
                credential_ciphertext: None,
            },
            OperatorAuditActor::Installation,
            true,
        )
        .await
        .unwrap();
    assert_eq!(reauth_rename, 0);
    assert!(
        !store
            .supplier_model_available("openrouter/cn-fast")
            .await
            .unwrap(),
        "renaming via PUT must not launder health isolation"
    );
    let (disabled, _) = store
        .update_vendor_with_actor(
            vendor.id,
            niu_storage::VendorUpdate {
                name: renamed.name.clone(),
                api_base: renamed.api_base.clone(),
                enabled: false,
                expected_revision: renamed.revision,
                credential_ciphertext: None,
            },
            OperatorAuditActor::Installation,
            false,
        )
        .await
        .unwrap();
    let (reenabled, _) = store
        .update_vendor_with_actor(
            vendor.id,
            niu_storage::VendorUpdate {
                name: disabled.name.clone(),
                api_base: disabled.api_base.clone(),
                enabled: true,
                expected_revision: disabled.revision,
                credential_ciphertext: None,
            },
            OperatorAuditActor::Installation,
            false,
        )
        .await
        .unwrap();
    assert!(
        !store
            .supplier_model_available("openrouter/cn-fast")
            .await
            .unwrap(),
        "disable->enable toggle via PUT must not launder health isolation"
    );
    let health_after_toggle = store.list_vendor_model_health(vendor.id).await.unwrap();
    assert_eq!(health_after_toggle.len(), 1);
    assert!(health_after_toggle[0].active_unhealthy);

    // Changing api_base (metadata-only) must invalidate commercial offers AND preserve health isolation.
    let (_, reauthorized_after_endpoint_change) = store
        .update_vendor_with_actor(
            vendor.id,
            niu_storage::VendorUpdate {
                name: reenabled.name,
                api_base: "https://other.openrouter.example/api/v1".into(),
                enabled: true,
                expected_revision: reenabled.revision,
                credential_ciphertext: None,
            },
            OperatorAuditActor::Installation,
            true,
        )
        .await
        .unwrap();
    assert_eq!(reauthorized_after_endpoint_change, 0);
    assert!(
        !store
            .supplier_model_available("openrouter/cn-fast")
            .await
            .unwrap(),
        "changing api_base must invalidate offers and preserve health isolation"
    );
    let _ = offer;
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn refresh_vendor_catalog_preserves_active_commercial_offers(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let supplier = store
        .create_provider_business("Catalog Refresh Provider")
        .await
        .unwrap();
    let vendor = store
        .create_vendor_for_supplier(
            niu_storage::VendorInput {
                id: Uuid::new_v4(),
                name: "Catalog Key".into(),
                adapter: "openrouter".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                credential_ciphertext: vec![9u8; 48],
            },
            false,
            Some(supplier),
        )
        .await
        .unwrap();
    store
        .upsert_vendor_model(
            vendor.id,
            niu_storage::VendorModelInput {
                alias: "openrouter/refresh-safe".into(),
                upstream_model: "qwen/qwen3-coder".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({"supports_tool_calls": true, "catalog": {"name": "Old Name"}}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let revision = store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "openrouter/refresh-safe".into(),
                currency: "USD".into(),
                prompt_rate: "100".into(),
                completion_rate: "200".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar("SELECT id FROM provider_offers WHERE provider_id=$1")
        .bind(supplier)
        .fetch_one(&pool)
        .await
        .unwrap();
    seed_legacy_review(&pool, supplier, offer, revision, default_review_expiry_ms()).await;
    sqlx::query("UPDATE provider_offers SET active=TRUE WHERE id=$1")
        .bind(offer)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        store
            .supplier_model_available("openrouter/refresh-safe")
            .await
            .unwrap()
    );

    let updated = store
        .refresh_vendor_catalog(
            vendor.id,
            vendor.revision,
            vec![(
                "qwen/qwen3-coder".into(),
                json!({"name": "Updated Qwen3 Coder", "context_length": 131072}),
            )],
        )
        .await
        .unwrap();
    assert_eq!(updated, 1);
    assert!(
        store
            .supplier_model_available("openrouter/refresh-safe")
            .await
            .unwrap(),
        "refresh_vendor_catalog must preserve active commercial offers"
    );
    let refreshed_models = store.vendor_models(vendor.id).await.unwrap();
    assert_eq!(
        refreshed_models[0].capabilities["catalog"]["name"],
        json!("Updated Qwen3 Coder")
    );

    // A sparse follow-up must preserve this alias's known limit and
    // leave its serving evidence intact across a display-only change.
    store
        .refresh_vendor_catalog(
            vendor.id,
            vendor.revision,
            vec![(
                "qwen/qwen3-coder".into(),
                json!({"name": "Updated label", "context_length": null}),
            )],
        )
        .await
        .unwrap();
    let refreshed_models = store.vendor_models(vendor.id).await.unwrap();
    assert_eq!(
        refreshed_models[0].capabilities["catalog"]["context_length"],
        131072
    );
    let floor = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT evidence_from_revision FROM vendor_models WHERE vendor_id=$1 AND alias=$2",
    )
    .bind(vendor.id)
    .bind(&refreshed_models[0].alias)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(floor, Some(refreshed_models[0].revision - 1));

    // A first explicit text-only declaration adds a constraint to the
    // catalog while retaining the previously verified text transport.
    store
        .refresh_vendor_catalog(
            vendor.id,
            vendor.revision,
            vec![(
                "qwen/qwen3-coder".into(),
                json!({
                    "name": "Updated label",
                    "context_length": 131072,
                    "input_modalities": ["text"],
                    "output_modalities": ["text"]
                }),
            )],
        )
        .await
        .unwrap();
    let refreshed_models = store.vendor_models(vendor.id).await.unwrap();
    for property in ["input_modalities", "output_modalities"] {
        assert_eq!(
            refreshed_models[0].capabilities["catalog"][property],
            json!(["text"])
        );
    }
    let retained = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT evidence_from_revision FROM vendor_models WHERE vendor_id=$1 AND alias=$2",
    )
    .bind(vendor.id)
    .bind(&refreshed_models[0].alias)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retained, floor);

    let rename = |model: &niu_storage::VendorModelView, name: Option<&str>| {
        let mut capabilities = model.capabilities.clone();
        capabilities["catalog"]["name"] = json!(name);
        niu_storage::VendorModelInput {
            alias: model.alias.clone(),
            upstream_model: model.upstream_model.clone(),
            public_catalog: model.public_catalog,
            enabled: model.enabled,
            capabilities,
            pricing: model.pricing.clone(),
            expected_revision: Some(model.revision),
        }
    };
    let original = &refreshed_models[0];
    store
        .upsert_vendor_model(vendor.id, rename(original, Some("Team coding")))
        .await
        .unwrap();
    assert!(
        store
            .upsert_vendor_model(vendor.id, rename(original, Some("Stale edit")))
            .await
            .is_err()
    );
    let refresh = || {
        store.refresh_vendor_catalog(
            vendor.id,
            vendor.revision,
            vec![(
                original.upstream_model.clone(),
                json!({"name": "Upstream name", "context_length": 262144}),
            )],
        )
    };
    assert_eq!(refresh().await.unwrap(), 1);
    assert_eq!(refresh().await.unwrap(), 0);
    let pinned = store.vendor_models(vendor.id).await.unwrap().remove(0);
    assert_eq!(pinned.capabilities["catalog"]["name"], "Team coding");
    assert_eq!(pinned.capabilities["catalog"]["context_length"], 262144);
    assert!(
        store
            .supplier_model_available(&original.alias)
            .await
            .unwrap()
    );
    store
        .upsert_vendor_model(vendor.id, rename(&pinned, None))
        .await
        .unwrap();
    refresh().await.unwrap();
    let reverted = store.vendor_models(vendor.id).await.unwrap().remove(0);
    assert_eq!(reverted.capabilities["catalog"]["name"], "Upstream name");
    assert!(
        store
            .supplier_model_available(&original.alias)
            .await
            .unwrap()
    );
    let mut mixed = rename(&reverted, Some("Different model"));
    mixed.upstream_model = "qwen/other".into();
    store.upsert_vendor_model(vendor.id, mixed).await.unwrap();
    assert!(
        !store
            .supplier_model_available(&original.alias)
            .await
            .unwrap()
    );
}
