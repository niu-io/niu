use niu_storage::{
    OperatorAuditActor, Store, StructuredProcurementTerm, UpsertProcurementAgreementInput,
    UpsertProcurementAgreementOutcome, parse_procurement_expression,
};
use serde_json::json;
use uuid::Uuid;

async fn test_store() -> (Store, sqlx::PgPool) {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL required");
    let store = Store::connect(&url).await.expect("connect");
    let pool = sqlx::PgPool::connect(&url).await.expect("pool");
    (store, pool)
}

#[tokio::test]
#[ignore = "requires DATABASE_URL PostgreSQL"]
async fn procurement_agreements_enforce_optimistic_lock_official_basis_and_full_schedule() {
    let (store, pool) = test_store().await;
    let provider_id = Uuid::new_v4();
    let provider_name = format!("AgreementTest-{}", provider_id.simple());
    let provider_slug = format!("agreement-test-{}", provider_id.simple());
    sqlx::query("INSERT INTO provider_businesses (id, name, slug) VALUES ($1, $2, $3)")
        .bind(provider_id)
        .bind(&provider_name)
        .bind(&provider_slug)
        .execute(&pool)
        .await
        .unwrap();

    // 1. Percentage multiplier on channel_advertised MUST be rejected!
    let eight_off = parse_procurement_expression("下浮二成", "2026-12-01T00:00:00Z", None);
    let err = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some("acct:channel-1"),
            scope_kind: "account",
            model_aliases: &["gemini-2.5-flash".into()],
            basis_kind: "channel_advertised",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2026-12-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: None,
            raw_expression: Some("下浮二成"),
            parse_status: &eight_off.parse_status,
            parse_gaps: &json!(eight_off.parse_gaps),
            terms: &eight_off.terms,
            computation_tree: &eight_off.computation_tree,
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, niu_storage::StoreError::InvalidPrice));

    // 2. Ambiguous expression cannot be activated directly — rejected unless status = draft.
    let ambig = parse_procurement_expression("大概八折左右", "2026-12-01T00:00:00Z", None);
    assert_ne!(ambig.parse_status, "deterministic");
    let ambig_err = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some("acct:official-1"),
            scope_kind: "account",
            model_aliases: &["gemini-2.5-flash".into()],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2026-12-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: None,
            raw_expression: Some("大概八折左右"),
            parse_status: &ambig.parse_status,
            parse_gaps: &json!(ambig.parse_gaps),
            terms: &ambig.terms,
            computation_tree: &ambig.computation_tree,
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap_err();
    assert!(matches!(ambig_err, niu_storage::StoreError::InvalidPrice));

    // 3. Save multi-term schedule (current free + next-quarter 80% + monthly minimum + April restore).
    let multi_terms = vec![
        StructuredProcurementTerm {
            term_kind: "free_allowance".into(),
            applies_to_dimension: None,
            multiplier_num: Some(0),
            multiplier_den: Some(10_000),
            threshold_nanos: None,
            extra_amount_nanos: None,
            cap_tokens: None,
            cap_months: None,
            minimum_spend_nanos: None,
            account_shared: true,
            effective_from: "2026-12-01T00:00:00Z".into(),
            effective_until: Some("2027-01-01T00:00:00Z".into()),
            metadata: json!({"label": "Current promotional zero upstream fee"}),
        },
        StructuredProcurementTerm {
            term_kind: "multiplier".into(),
            applies_to_dimension: None,
            multiplier_num: Some(8_000),
            multiplier_den: Some(10_000),
            threshold_nanos: None,
            extra_amount_nanos: None,
            cap_tokens: None,
            cap_months: None,
            minimum_spend_nanos: None,
            account_shared: true,
            effective_from: "2027-01-01T00:00:00Z".into(),
            effective_until: Some("2027-04-01T00:00:00Z".into()),
            metadata: json!({"label": "Q1 2027 20% off official list, restores April 1"}),
        },
        StructuredProcurementTerm {
            term_kind: "monthly_minimum".into(),
            applies_to_dimension: None,
            multiplier_num: None,
            multiplier_den: None,
            threshold_nanos: None,
            extra_amount_nanos: None,
            cap_tokens: None,
            cap_months: None,
            minimum_spend_nanos: Some(500_000_000_000),
            account_shared: true,
            effective_from: "2027-01-01T00:00:00Z".into(),
            effective_until: Some("2027-04-01T00:00:00Z".into()),
            metadata: json!({"counted_once_per_account": true}),
        },
    ];
    let saved = match store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some("acct:official-1"),
            scope_kind: "account",
            model_aliases: &["gemini-2.5-flash".into()],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2026-12-01T00:00:00Z",
            effective_until: Some("2027-04-01T00:00:00Z".into()),
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: None,
            raw_expression: Some("当前免上游费；下季度八折，全账户每月保底500，4月1日恢复原价"),
            parse_status: "deterministic",
            parse_gaps: &json!([]),
            terms: &multi_terms,
            computation_tree: &json!({"arithmetic":"exact_rational_i128"}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap()
    {
        UpsertProcurementAgreementOutcome::Saved(rec) => rec,
        UpsertProcurementAgreementOutcome::Conflict(_) => panic!("expected first save to succeed"),
    };
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.terms_json.as_array().unwrap().len(), 3);

    // 4. Stale concurrent write (without revision or wrong revision) returns Conflict WITH active agreement!
    let seven_off = parse_procurement_expression("七折", "2026-12-01T00:00:00Z", None);
    let conflict = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some("acct:official-1"),
            scope_kind: "account",
            model_aliases: &["gemini-2.5-flash".into()],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2026-12-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: None,
            raw_expression: Some("七折"),
            parse_status: &seven_off.parse_status,
            parse_gaps: &json!(seven_off.parse_gaps),
            terms: &seven_off.terms,
            computation_tree: &seven_off.computation_tree,
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    match conflict {
        UpsertProcurementAgreementOutcome::Conflict(c) => {
            assert_eq!(c.active_agreement.id, saved.id);
            assert_eq!(c.active_agreement.revision, 1);
        }
        UpsertProcurementAgreementOutcome::Saved(_) => panic!("expected conflict on stale write"),
    }

    // 5. Full readback preserves all 3 structured terms.
    let listed = store
        .list_procurement_agreements(provider_id, None, false)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].terms_json.as_array().unwrap().len(), 3);

    // 6. Explicit cancel terminates target cleanly without creating a new discount.
    let cancelled = store
        .cancel_procurement_agreement(provider_id, saved.id, 1)
        .await
        .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(cancelled.cancelled_at.is_some());
    let active_after = store
        .list_procurement_agreements(provider_id, None, false)
        .await
        .unwrap();
    assert!(active_after.is_empty());
}
