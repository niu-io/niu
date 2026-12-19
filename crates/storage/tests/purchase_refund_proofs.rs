use niu_metered_cost::CreditConversion;
use niu_storage::{
    CustomerUnitDefinitionInput, CustomerUnitPurchaseRuleInput, CustomerUnitQuoteInput,
    CustomerUnitRefundReceiptInput, MIGRATOR, OperatorAuditActor, Store, TopupInput,
    UnfreezeFailedPurchaseRefundInput, VerifiedExternalRefundProofInput,
};
use sqlx::PgPool;
use uuid::Uuid;

async fn setup_credits_org(pool: &PgPool) -> (Store, Uuid) {
    MIGRATOR.run(pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let company = store
        .create_prepaid_organization("Refund Proof Corp", "USD")
        .await
        .unwrap();
    store.configure_platform_currency("USD").await.unwrap();
    store
        .publish_customer_unit_definition(
            CustomerUnitDefinitionInput {
                name: "Niu Credits",
                display_precision: 2,
                expected_revision: 0,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .publish_customer_unit_purchase_rule(
            CustomerUnitPurchaseRuleInput {
                definition_revision: 1,
                payment_currency: "USD",
                conversion: CreditConversion::new(2, 1).unwrap(),
                expected_revision: 1,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let preview = store
        .prepare_customer_unit_mode(
            "credits",
            2,
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let preview_id = Uuid::parse_str(preview["id"].as_str().unwrap()).unwrap();
    store
        .publish_customer_unit_mode(
            preview_id,
            2,
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    (store, company)
}

async fn create_settled_stripe_purchase(
    store: &Store,
    company: Uuid,
    merchant: &str,
    amount_nanos: i64,
    checkout_session_id: &str,
    payment_intent: Option<&str>,
) -> Uuid {
    let quote = store
        .prepare_customer_unit_quote(
            company,
            CustomerUnitQuoteInput {
                rule_revision: 2,
                payment_nanos: amount_nanos,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let quote_id = Uuid::parse_str(quote["id"].as_str().unwrap()).unwrap();
    let order = store
        .create_authorized_customer_topup_with_quote(
            company,
            &TopupInput {
                currency: "USD",
                amount_nanos,
                aggregator: "stripe",
                merchant,
                payment_method: "card",
                idempotency_key: Uuid::new_v4(),
            },
            None,
            None,
            Some(quote_id),
        )
        .await
        .unwrap();
    store
        .bind_customer_topup_provider(company, order.id, checkout_session_id)
        .await
        .unwrap();
    store
        .settle_verified_customer_topup(company, order.id, checkout_session_id, amount_nanos)
        .await
        .unwrap();
    if let Some(pi) = payment_intent {
        store
            .record_payment_order_external_transaction(order.id, "stripe", merchant, pi, None)
            .await
            .unwrap();
    }
    order.id
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn refund_verification_enforces_payment_intent_binding_terminal_immutability_and_verified_unfreeze(
    pool: PgPool,
) {
    let (store, company) = setup_credits_org(&pool).await;
    let merchant = "acctlive01";
    let amount = 10_000_000_000_i64; // $10.00 -> 20.00 Niu Credits

    // 1. Order A with real verified payment_intent binding.
    let order_a = create_settled_stripe_purchase(
        &store,
        company,
        merchant,
        amount,
        "cs_live_order_a",
        Some("pi_live_order_a"),
    )
    .await;
    // 2. Order B with same merchant & same amount, DIFFERENT payment_intent.
    let order_b = create_settled_stripe_purchase(
        &store,
        company,
        merchant,
        amount,
        "cs_live_order_b",
        Some("pi_live_order_b"),
    )
    .await;
    // 3. Legacy Order C with NO payment_order_external_transactions row.
    let order_c = create_settled_stripe_purchase(
        &store,
        company,
        merchant,
        amount,
        "cs_live_order_c_legacy",
        None,
    )
    .await;

    // Reverse all three purchases locally (freezes credits; external refund NOT confirmed).
    let rev_a = store
        .reverse_customer_unit_purchase(
            company,
            order_a,
            20_000_000_000,
            "Refund A",
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let rev_a_id = Uuid::parse_str(rev_a["id"].as_str().unwrap()).unwrap();
    assert_eq!(rev_a["external_refund_status"], "awaiting_external_refund");
    assert_eq!(rev_a["external_refund_revision"], "1");
    assert_eq!(rev_a["external_refund_executed"], false);

    let rev_b = store
        .reverse_customer_unit_purchase(
            company,
            order_b,
            20_000_000_000,
            "Refund B",
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let rev_b_id = Uuid::parse_str(rev_b["id"].as_str().unwrap()).unwrap();

    let rev_c = store
        .reverse_customer_unit_purchase(
            company,
            order_c,
            20_000_000_000,
            "Refund C legacy",
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let rev_c_id = Uuid::parse_str(rev_c["id"].as_str().unwrap()).unwrap();

    // Pending freezes MUST reduce available_atoms, MUST appear in
    // pending_refund_frozen_atoms / pending_external_refund_freezes_nanos, and MUST
    // NEVER be counted as recorded_funding_reversals_nanos or settled reversed_atoms!
    let summary_pending = store.customer_financial_summary("USD", 30).await.unwrap();
    assert_eq!(summary_pending["recorded_funding_reversals_nanos"], "0");
    assert_eq!(
        summary_pending["pending_external_refund_freezes_nanos"],
        "30000000000"
    );
    assert_eq!(summary_pending["simulated_credit_withdrawals_nanos"], "0");
    let balance_pending = store.customer_unit_balance(company).await.unwrap().unwrap();
    let purchased_bal = balance_pending["balances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["provenance"] == "purchased")
        .unwrap();
    assert_eq!(purchased_bal["available_atoms"], "0");
    assert_eq!(purchased_bal["reversed_atoms"], "0");
    assert_eq!(purchased_bal["pending_refund_frozen_atoms"], "60000000000");
    assert_eq!(purchased_bal["simulated_withdrawn_atoms"], "0");

    // Legacy row without event row still matches frontend baseline revision 1 on submit!
    sqlx::query("DELETE FROM customer_unit_purchase_refund_events WHERE reversal_id = $1")
        .bind(rev_c_id)
        .execute(&pool)
        .await
        .unwrap_err(); // immutable trigger prevents DELETE — good!

    // Manual operator submits voucher on A -> ONLY transitions to receipt_submitted_pending_verification.
    let submitted_a = store
        .submit_customer_unit_purchase_refund_receipt(
            company,
            order_a,
            rev_a_id,
            CustomerUnitRefundReceiptInput {
                external_channel: Some("stripe"),
                external_reference: "re_voucher_a",
                note: Some("Submitted by finance"),
                expected_revision: 1,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        submitted_a["external_refund_status"],
        "receipt_submitted_pending_verification"
    );
    assert_eq!(submitted_a["external_refund_revision"], "2");
    assert_eq!(submitted_a["external_refund_executed"], false);

    // Duplicate manual submit while already pending/unknown MUST be rejected (no re-dispatch while unknown).
    let dup_pending = store
        .submit_customer_unit_purchase_refund_receipt(
            company,
            order_a,
            rev_a_id,
            CustomerUnitRefundReceiptInput {
                external_channel: Some("stripe"),
                external_reference: "re_voucher_a_2",
                note: None,
                expected_revision: 2,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await;
    assert!(dup_pending.is_err());

    // Admin CANNOT directly insert confirmed_external_refund at DB level.
    let admin_forge = sqlx::query(
        "INSERT INTO customer_unit_purchase_refund_events (
            id, reversal_id, organization_id, order_id, sequence, status,
            idempotency_key, actor_kind
        ) VALUES ($1, $2, $3, $4, 3, 'confirmed_external_refund', $5, 'admin')",
    )
    .bind(Uuid::new_v4())
    .bind(rev_a_id)
    .bind(company)
    .bind(order_a)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(admin_forge.is_err());

    // Same merchant & exact same amount, WRONG payment_intent MUST NOT resolve A,
    // and passing pi_live_order_b against order_a MUST be rejected by DB trigger!
    let target_wrong = store
        .purchase_reversal_verification_target_by_payment_intent(
            "stripe",
            merchant,
            "pi_live_order_b",
            "USD",
            amount,
            Some(rev_a_id),
        )
        .await
        .unwrap();
    assert!(target_wrong.is_none());

    let cross_order_proof = store
        .record_verified_external_refund_proof(
            company,
            order_a,
            rev_a_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_live_order_b", // belongs to B, not A!
                external_refund_id: "re_wrong_pi_001",
                event_id: "evt_wrong_pi_001",
                event_type: "refund.created",
                currency: "USD",
                amount_nanos: amount,
                succeeded: true,
                failure_reason: None,
                signature_sha256: &[1u8; 32],
                payload_sha256: &[2u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await;
    assert!(cross_order_proof.is_err());

    // Legacy Order C lacking payment_order_external_transactions stays safely pending;
    // neither lookup nor proof insertion can confirm it!
    let legacy_proof = store
        .record_verified_external_refund_proof(
            company,
            order_c,
            rev_c_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_unrecorded_legacy",
                external_refund_id: "re_legacy_001",
                event_id: "evt_legacy_001",
                event_type: "refund.created",
                currency: "USD",
                amount_nanos: amount,
                succeeded: true,
                failure_reason: None,
                signature_sha256: &[3u8; 32],
                payload_sha256: &[4u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await;
    assert!(legacy_proof.is_err());

    // Payment-success notification can NEVER prove a refund.
    let paid_as_refund = store
        .record_verified_external_refund_proof(
            company,
            order_a,
            rev_a_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_live_order_a",
                external_refund_id: "re_paid_spoof",
                event_id: "evt_paid_spoof",
                event_type: "checkout.session.completed",
                currency: "USD",
                amount_nanos: amount,
                succeeded: true,
                failure_reason: None,
                signature_sha256: &[5u8; 32],
                payload_sha256: &[6u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await;
    assert!(paid_as_refund.is_err());

    // Real verified refund.created (succeeded) matching exact pi_live_order_a confirms A!
    let target_a = store
        .purchase_reversal_verification_target_by_payment_intent(
            "stripe",
            merchant,
            "pi_live_order_a",
            "USD",
            amount,
            None,
        )
        .await
        .unwrap()
        .expect("target A should resolve unambiguously by pi_live_order_a");
    assert_eq!(target_a.reversal_id, rev_a_id);
    assert_eq!(target_a.order_id, order_a);

    let confirmed_a = store
        .record_verified_external_refund_proof(
            company,
            order_a,
            rev_a_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_live_order_a",
                external_refund_id: "re_real_a_001",
                event_id: "evt_real_a_001",
                event_type: "refund.created",
                currency: "USD",
                amount_nanos: amount,
                succeeded: true,
                failure_reason: None,
                signature_sha256: &[7u8; 32],
                payload_sha256: &[8u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        confirmed_a["external_refund_status"],
        "confirmed_external_refund"
    );
    assert_eq!(confirmed_a["external_refund_executed"], true);
    assert_eq!(confirmed_a["external_refund_terminal"], true);

    // Terminal state confirmed_external_refund CANNOT be unfrozen or mutated!
    let unfreeze_confirmed = store
        .unfreeze_failed_customer_unit_purchase_refund(
            company,
            order_a,
            rev_a_id,
            UnfreezeFailedPurchaseRefundInput {
                reason: "Attempt to undo confirmed refund",
                expected_revision: 3,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await;
    assert!(unfreeze_confirmed.is_err());

    // Order B: Unfreezing BEFORE verified failure is rejected!
    let early_unfreeze = store
        .unfreeze_failed_customer_unit_purchase_refund(
            company,
            order_b,
            rev_b_id,
            UnfreezeFailedPurchaseRefundInput {
                reason: "Premature unfreeze while awaiting",
                expected_revision: 1,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await;
    assert!(early_unfreeze.is_err());

    // Order B receives verified refund.failed proof -> explicit unfreeze succeeds and restores exact 20.00 credits!
    let failed_b = store
        .record_verified_external_refund_proof(
            company,
            order_b,
            rev_b_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_live_order_b",
                external_refund_id: "re_real_b_failed",
                event_id: "evt_real_b_failed",
                event_type: "refund.failed",
                currency: "USD",
                amount_nanos: amount,
                succeeded: false,
                failure_reason: Some("expired_or_canceled_card"),
                signature_sha256: &[9u8; 32],
                payload_sha256: &[10u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(failed_b["external_refund_status"], "external_refund_failed");
    assert_eq!(
        failed_b["external_refund_failure_reason"],
        "expired_or_canceled_card"
    );

    let unfrozen_b = store
        .unfreeze_failed_customer_unit_purchase_refund(
            company,
            order_b,
            rev_b_id,
            UnfreezeFailedPurchaseRefundInput {
                reason: "Card closed; restore original credits",
                expected_revision: 2,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        unfrozen_b["external_refund_status"],
        "external_refund_failed_unfrozen"
    );
    assert_eq!(unfrozen_b["external_refund_terminal"], true);
    assert_eq!(unfrozen_b["external_refund_unfrozen"], true);

    // Order B's 20.00 Niu Credits (20_000_000_000 atoms) are restored as available in the original lot!
    let preview_b_again = store
        .preview_customer_unit_purchase_reversal(company, order_b, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview_b_again["available_atoms"], "20000000000");

    // Verify exact post-confirmation and post-unfreeze accounting split!
    // Order A ($10) is confirmed_external_refund -> recorded_funding_reversals_nanos = $10, reversed_atoms = 20 credits.
    // Order B ($10) is external_refund_failed_unfrozen -> unfrozen_failed_refund_requests_nanos = $10 (count=1), available_atoms = 20 credits.
    // Order C ($10) is awaiting_external_refund -> pending_external_refund_freezes_nanos = $10, pending_refund_frozen_atoms = 20 credits.
    let summary_after = store.customer_financial_summary("USD", 30).await.unwrap();
    assert_eq!(
        summary_after["recorded_funding_reversals_nanos"],
        "10000000000"
    );
    assert_eq!(
        summary_after["pending_external_refund_freezes_nanos"],
        "10000000000"
    );
    assert_eq!(
        summary_after["unfrozen_failed_refund_requests_nanos"],
        "10000000000"
    );
    assert_eq!(summary_after["unfrozen_failed_refund_count"], "1");
    assert_eq!(summary_after["simulated_credit_withdrawals_nanos"], "0");
    let balance_after = store.customer_unit_balance(company).await.unwrap().unwrap();
    let purchased_after = balance_after["balances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["provenance"] == "purchased")
        .unwrap();
    assert_eq!(purchased_after["available_atoms"], "20000000000");
    assert_eq!(purchased_after["reversed_atoms"], "20000000000");
    assert_eq!(
        purchased_after["pending_refund_frozen_atoms"],
        "20000000000"
    );
    assert_eq!(
        purchased_after["unfrozen_failed_refund_atoms"],
        "20000000000"
    );
    assert_eq!(purchased_after["simulated_withdrawn_atoms"], "0");

    // Once unfrozen (terminal), external refund proof cannot retroactively confirm B.
    let late_confirm_b = store
        .record_verified_external_refund_proof(
            company,
            order_b,
            rev_b_id,
            VerifiedExternalRefundProofInput {
                gateway: "stripe",
                merchant,
                original_transaction_ref: "pi_live_order_b",
                external_refund_id: "re_real_b_late",
                event_id: "evt_real_b_late",
                event_type: "refund.updated",
                currency: "USD",
                amount_nanos: amount,
                succeeded: true,
                failure_reason: None,
                signature_sha256: &[11u8; 32],
                payload_sha256: &[12u8; 32],
                livemode: true,
                simulated: false,
            },
        )
        .await;
    assert!(late_confirm_b.is_err());
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn simulated_purchase_reversal_cannot_promise_cash_refund_or_accept_vouchers(pool: PgPool) {
    let (store, company) = setup_credits_org(&pool).await;
    let amount = 5_000_000_000_i64;
    let quote = store
        .prepare_customer_unit_quote(
            company,
            CustomerUnitQuoteInput {
                rule_revision: 2,
                payment_nanos: amount,
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let quote_id = Uuid::parse_str(quote["id"].as_str().unwrap()).unwrap();
    let order = store
        .create_authorized_customer_topup_with_quote(
            company,
            &TopupInput {
                currency: "USD",
                amount_nanos: amount,
                aggregator: "mock",
                merchant: "simulated",
                payment_method: "mock",
                idempotency_key: Uuid::new_v4(),
            },
            None,
            None,
            Some(quote_id),
        )
        .await
        .unwrap();
    store
        .bind_customer_topup_provider(company, order.id, "mockorder001")
        .await
        .unwrap();
    store
        .settle_verified_customer_topup(company, order.id, "mockorder001", amount)
        .await
        .unwrap();

    let rev = store
        .reverse_customer_unit_purchase(
            company,
            order.id,
            10_000_000_000,
            "Withdraw simulated credits",
            Uuid::new_v4(),
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let rev_id = Uuid::parse_str(rev["id"].as_str().unwrap()).unwrap();
    assert_eq!(rev["cash_backed"], false);
    assert_eq!(rev["refund_backing_nanos"], "0");
    assert_eq!(rev["external_refund_status"], "simulated_credits_withdrawn");
    assert_eq!(rev["external_refund_terminal"], true);

    // Simulated withdrawal is reported independently; zero cash reversal, zero pending freeze!
    let sim_summary = store.customer_financial_summary("USD", 30).await.unwrap();
    assert_eq!(sim_summary["recorded_funding_reversals_nanos"], "0");
    assert_eq!(sim_summary["pending_external_refund_freezes_nanos"], "0");
    assert_eq!(
        sim_summary["simulated_credit_withdrawals_nanos"],
        "5000000000"
    );
    let sim_balance = store.customer_unit_balance(company).await.unwrap().unwrap();
    let sim_group = sim_balance["balances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["provenance"] == "simulated")
        .unwrap();
    assert_eq!(sim_group["available_atoms"], "0");
    assert_eq!(sim_group["reversed_atoms"], "0");
    assert_eq!(sim_group["pending_refund_frozen_atoms"], "0");
    assert_eq!(sim_group["simulated_withdrawn_atoms"], "10000000000");

    // Simulated reversal MUST reject voucher submission, external proof, and unfreeze.
    assert!(
        store
            .submit_customer_unit_purchase_refund_receipt(
                company,
                order.id,
                rev_id,
                CustomerUnitRefundReceiptInput {
                    external_channel: Some("stripe"),
                    external_reference: "re_fake_simulated",
                    note: None,
                    expected_revision: 1,
                    idempotency_key: Uuid::new_v4(),
                },
                OperatorAuditActor::Installation,
            )
            .await
            .is_err()
    );
    assert!(
        store
            .unfreeze_failed_customer_unit_purchase_refund(
                company,
                order.id,
                rev_id,
                UnfreezeFailedPurchaseRefundInput {
                    reason: "Cannot unfreeze simulated",
                    expected_revision: 1,
                    idempotency_key: Uuid::new_v4(),
                },
                OperatorAuditActor::Installation,
            )
            .await
            .is_err()
    );
}
