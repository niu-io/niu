use niu_storage::{
    ModalityTokenDetail, OperatorAuditActor, Store, StructuredProcurementTerm,
    UpsertProcurementAgreementInput, UpsertProcurementAgreementOutcome,
    parse_procurement_expression,
};
use serde_json::json;
use uuid::Uuid;

async fn test_store() -> (Store, sqlx::PgPool) {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL required");
    let store = Store::connect(&url).await.expect("connect");
    let pool = sqlx::PgPool::connect(&url).await.expect("pool");
    (store, pool)
}

async fn seed_org_project(pool: &sqlx::PgPool) -> (Uuid, Uuid) {
    let org_id = Uuid::new_v4();
    let proj_id = Uuid::new_v4();
    let org_slug = format!("rt-org-{}", org_id.simple());
    let proj_slug = format!("rt-proj-{}", proj_id.simple());
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
        .bind(org_id)
        .bind(&org_slug)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO projects (id, organization_id, name) VALUES ($1, $2, $3)")
        .bind(proj_id)
        .bind(org_id)
        .bind(&proj_slug)
        .execute(pool)
        .await
        .unwrap();
    (org_id, proj_id)
}

#[allow(clippy::too_many_arguments)]
async fn seed_provider_supply(
    pool: &sqlx::PgPool,
    provider_name: &str,
    adapter: &str,
    api_base: &str,
    alias: &str,
    upstream_model: &str,
    account_scope_key: Option<&str>,
    prompt_rate: i64,
    completion_rate: i64,
    cached_prompt_rate: Option<i64>,
    readiness_pricing_details: serde_json::Value,
) -> (Uuid, Uuid, Uuid, Uuid) {
    let provider_id = Uuid::new_v4();
    let slug = format!("rt-prov-{}", provider_id.simple());
    sqlx::query("INSERT INTO provider_businesses (id, name, slug) VALUES ($1, $2, $3)")
        .bind(provider_id)
        .bind(provider_name)
        .bind(&slug)
        .execute(pool)
        .await
        .unwrap();

    let vendor_id = Uuid::new_v4();
    let vname = format!("key-{}", vendor_id.simple());
    sqlx::query(
        "INSERT INTO vendors (id, name, adapter, api_base, credential_ciphertext, enabled, revision)
         VALUES ($1, $2, $3, $4, $5, TRUE, 1)",
    )
    .bind(vendor_id)
    .bind(&vname)
    .bind(adapter)
    .bind(api_base)
    .bind(vec![9u8; 48])
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO vendor_supplier_ownership (vendor_id, provider_id) VALUES ($1, $2)")
        .bind(vendor_id)
        .bind(provider_id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO vendor_credential_metadata (
            vendor_id, provider_id, short_label, key_last4, same_last4_disambiguator,
            account_scope_key, security_domain_key, adapter, api_base_normalized,
            credential_hmac_sha256, active_vendor_revision
         ) VALUES ($1, $2, 'K-01', '9999', 1, $3, 'commercial', $4, $5, $6, 1)",
    )
    .bind(vendor_id)
    .bind(provider_id)
    .bind(account_scope_key)
    .bind(adapter)
    .bind(api_base.trim_end_matches('/'))
    .bind(
        [
            vendor_id.as_bytes().as_slice(),
            vendor_id.as_bytes().as_slice(),
        ]
        .concat(),
    )
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO vendor_models (alias, vendor_id, upstream_model, public_catalog, enabled, capabilities, revision)
         VALUES ($1, $2, $3, TRUE, TRUE, '{}'::jsonb, 1)",
    )
    .bind(alias)
    .bind(vendor_id)
    .bind(upstream_model)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO vendor_model_readiness (
            vendor_id, model_alias, upstream_model, vendor_revision,
            discovery_status, pricing_status, pricing_basis, pricing_details,
            probe_status, callable_ready
         ) VALUES ($1, $2, $3, 1, 'discovered', 'verified_official', 'official_list', $4, 'verified', TRUE)",
    )
    .bind(vendor_id)
    .bind(alias)
    .bind(upstream_model)
    .bind(&readiness_pricing_details)
    .execute(pool)
    .await
    .unwrap();

    let offer_id = Uuid::new_v4();
    let offer_rev_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_offers (id, provider_id, vendor_id, model_alias, active)
         VALUES ($1, $2, $3, $4, FALSE)",
    )
    .bind(offer_id)
    .bind(provider_id)
    .bind(vendor_id)
    .bind(alias)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO provider_offer_revisions (
            id, offer_id, currency, prompt_rate, completion_rate, cached_prompt_rate,
            rate_kind, context_tiers
         ) VALUES ($1, $2, 'USD', $3, $4, $5, 'text', '[]'::jsonb)",
    )
    .bind(offer_rev_id)
    .bind(offer_id)
    .bind(prompt_rate)
    .bind(completion_rate)
    .bind(cached_prompt_rate)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_offers SET current_revision = $1, active = FALSE WHERE id = $2")
        .bind(offer_rev_id)
        .bind(offer_id)
        .execute(pool)
        .await
        .unwrap();
    let auth_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_offer_authorizations (
            id, provider_id, offer_id, rate_revision, actor_kind, actor_operator_id
         ) VALUES ($1, $2, $3, $4, 'installation', NULL)",
    )
    .bind(auth_id)
    .bind(provider_id)
    .bind(offer_id)
    .bind(offer_rev_id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE provider_offers SET current_qualification_review = NULL, current_authorization = $1 WHERE id = $2",
    )
    .bind(auth_id)
    .bind(offer_id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_offers SET active = TRUE WHERE id = $1")
        .bind(offer_id)
        .execute(pool)
        .await
        .unwrap();

    (provider_id, vendor_id, offer_id, offer_rev_id)
}

#[allow(clippy::too_many_arguments)]
async fn admit_and_complete_attempt(
    pool: &sqlx::PgPool,
    org_id: Uuid,
    proj_id: Uuid,
    provider_id: Uuid,
    vendor_id: Uuid,
    offer_id: Uuid,
    offer_rev_id: Uuid,
    alias: &str,
    prompt_bound: i64,
    completion_bound: i64,
    prompt_tokens: i64,
    completion_tokens: i64,
    cached_tokens: Option<i64>,
) -> Uuid {
    let op_id = Uuid::new_v4();
    let attempt_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO operations (id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, $4)",
    )
    .bind(op_id)
    .bind(org_id)
    .bind(proj_id)
    .bind(alias)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attempts (
            id, operation_id, organization_id, project_id,
            resource_id, offer_revision, execution, usage_confidence
         ) VALUES ($1, $2, $3, $4, $5, $6, 'not_sent', 'unknown')",
    )
    .bind(attempt_id)
    .bind(op_id)
    .bind(org_id)
    .bind(proj_id)
    .bind(alias)
    .bind(offer_rev_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO managed_attempt_routes (
            attempt_id, vendor_id, model_alias, vendor_revision, model_revision, nonexecution_policy
         ) VALUES ($1, $2, $3, 1, 1, 'gateway-safe-preexecution-v2')",
    )
    .bind(attempt_id)
    .bind(vendor_id)
    .bind(alias)
    .execute(pool)
    .await
    .unwrap();
    // Triggers `niu_pin_attempt_procurement_binding` atomically before dispatch!
    sqlx::query(
        "INSERT INTO provider_attempt_offers (attempt_id, provider_id, offer_id, revision_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(attempt_id)
    .bind(provider_id)
    .bind(offer_id)
    .bind(offer_rev_id)
    .execute(pool)
    .await
    .unwrap();

    // Seed project_budgets + price_revisions + cost_reservations to exercise reservation bound trigger!
    sqlx::query(
        "INSERT INTO project_budgets (organization_id, project_id, currency, limit_nanos, reserved_nanos, spent_nanos)
         VALUES ($1, $2, 'USD', 1000000000000, 0, 0)
         ON CONFLICT DO NOTHING",
    )
    .bind(org_id)
    .bind(proj_id)
    .execute(pool)
    .await
    .unwrap();
    let price_rev_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO price_revisions (
            id, organization_id, project_id, resource_id, offer_revision, currency,
            api_prompt_rate, api_completion_rate, cash_prompt_rate, cash_completion_rate
         ) VALUES ($1, $2, $3, $4, $5, 'USD', 1000000000, 4000000000, 1000000000, 4000000000)",
    )
    .bind(price_rev_id)
    .bind(org_id)
    .bind(proj_id)
    .bind(alias)
    .bind(offer_rev_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    // Triggers `niu_update_binding_reservation_bound`!
    sqlx::query(
        "INSERT INTO cost_reservations (
            attempt_id, organization_id, project_id, price_revision_id,
            reserved_nanos, prompt_bound, completion_bound, state
         ) VALUES ($1, $2, $3, $4, 1000000, $5, $6, 'held')",
    )
    .bind(attempt_id)
    .bind(org_id)
    .bind(proj_id)
    .bind(price_rev_id)
    .bind(prompt_bound)
    .bind(completion_bound)
    .execute(pool)
    .await
    .unwrap();

    // Transition attempt to dispatched + completed with reported usage.
    sqlx::query(
        "UPDATE attempts
            SET execution = 'confirmed_completed',
                usage_confidence = 'provider_reported',
                prompt_tokens = $2,
                completion_tokens = $3,
                dispatched_at = clock_timestamp(),
                completed_at = clock_timestamp()
          WHERE id = $1",
    )
    .bind(attempt_id)
    .bind(prompt_tokens)
    .bind(completion_tokens)
    .execute(pool)
    .await
    .unwrap();
    if let Some(cached) = cached_tokens {
        sqlx::query(
            "INSERT INTO request_token_categories (attempt_id, cached_input_tokens, cache_write_input_tokens, reasoning_output_tokens)
             VALUES ($1, $2, 0, 0)",
        )
        .bind(attempt_id)
        .bind(cached)
        .execute(pool)
        .await
        .unwrap();
    }

    attempt_id
}

#[tokio::test]
#[ignore = "requires DATABASE_URL PostgreSQL"]
async fn runtime_pinning_agreements_modality_settlement_reconciliation_and_canonical_routing() {
    let (store, pool) = test_store().await;
    let (org_id, proj_id) = seed_org_project(&pool).await;
    let uniq = Uuid::new_v4().simple().to_string();

    // =========================================================================
    // CHAIN 1: Dispatch-pinned 80% agreement + reservation bound + post-dispatch revision immunity
    // =========================================================================
    let alias1 = format!("google/gemini-rt-{uniq}");
    let (prov1, vend1, offer1, rev1) = seed_provider_supply(
        &pool,
        &format!("Google-RT-{uniq}"),
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta",
        &alias1,
        &format!("gemini-rt-{uniq}"),
        Some(&format!("acct:google-1-{uniq}")),
        1_000_000_000, // $1.00 / 1M input
        4_000_000_000, // $4.00 / 1M output
        Some(100_000_000),
        json!({
            "modality_rates": {
                "audio_input_tokens": 300_000_000,       // $0.30 / 1M audio input
                "cached_audio_input_tokens": 30_000_000, // $0.03 / 1M cached audio input
                "image_video_shares_text_rate": true
            }
        }),
    )
    .await;

    let eight_off = parse_procurement_expression("下浮二成", "2020-01-01T00:00:00Z", None);
    let ag_v1 = match store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id: prov1,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some(&format!("acct:google-1-{uniq}")),
            scope_kind: "account",
            model_aliases: &[],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2020-01-01T00:00:00Z",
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
        .unwrap()
    {
        UpsertProcurementAgreementOutcome::Saved(r) => r,
        UpsertProcurementAgreementOutcome::Conflict(_) => panic!("expected saved"),
    };

    // Admit attempt: 1000 prompt_bound, 500 completion_bound -> base bound = 1000*$1/1M + 500*$4/1M = 3,000,000 nanos;
    // at 80% pinned agreement => reserved_provider_bound_nanos = 2,400,000 nanos!
    let att1 = admit_and_complete_attempt(
        &pool,
        org_id,
        proj_id,
        prov1,
        vend1,
        offer1,
        rev1,
        &alias1,
        1_000,
        500,
        1_000,
        500,
        Some(0),
    )
    .await;

    let (pinned_ag_id, pinned_ag_rev, reserved_bound): (Option<Uuid>, Option<i64>, Option<i64>) =
        sqlx::query_as(
            "SELECT agreement_id, agreement_revision, reserved_provider_bound_nanos
             FROM provider_attempt_procurement_bindings WHERE attempt_id = $1",
        )
        .bind(att1)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(pinned_ag_id, Some(ag_v1.id));
    assert_eq!(pinned_ag_rev, Some(1));
    assert_eq!(reserved_bound, Some(2_400_000));

    // Post-dispatch, supersede agreement to 70% (revision 2). att1 MUST STILL settle at pinned 80% (revision 1)!
    let seven_off = parse_procurement_expression("七折", "2020-01-01T00:00:00Z", None);
    let _ag_v2 = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id: prov1,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some(&format!("acct:google-1-{uniq}")),
            scope_kind: "account",
            model_aliases: &[],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2020-01-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: Some(1),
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

    store.accrue_provider_earning(att1).await.unwrap();
    let earned1: i64 =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1")
            .bind(att1)
            .fetch_one(&pool)
            .await
            .unwrap();
    // 1000 * $0.80/1M + 500 * $3.20/1M = 800,000 + 1,600,000 = 2,400,000 nanos!
    assert_eq!(earned1, 2_400_000);

    // =========================================================================
    // CHAIN 2: Multimodal Gemini AUDIO + IMAGE + TEXT consuming `request_modality_token_details`
    //          AND dimension-specific override ("本月输入八折，图片原价")
    // =========================================================================
    let dim_parsed =
        parse_procurement_expression("本月输入八折，图片原价", "2020-01-01T00:00:00Z", None);
    let _ag_v3 = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id: prov1,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some(&format!("acct:google-1-{uniq}")),
            scope_kind: "account",
            model_aliases: &[],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2020-01-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: Some(2),
            raw_expression: Some("本月输入八折，图片原价"),
            parse_status: &dim_parsed.parse_status,
            parse_gaps: &json!(dim_parsed.parse_gaps),
            terms: &dim_parsed.terms,
            computation_tree: &dim_parsed.computation_tree,
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();

    // Prompt = 3500 total (TEXT 1000 + IMAGE 500 + AUDIO 2000 with 400 cached); completion = 100
    let att2 = admit_and_complete_attempt(
        &pool,
        org_id,
        proj_id,
        prov1,
        vend1,
        offer1,
        rev1,
        &alias1,
        4_000,
        200,
        3_500,
        100,
        Some(400),
    )
    .await;
    store
        .save_request_modality_token_details(
            att2,
            &[
                ModalityTokenDetail {
                    modality: "TEXT".into(),
                    input_tokens: 1_000,
                    cached_input_tokens: 0,
                    output_tokens: 100,
                },
                ModalityTokenDetail {
                    modality: "IMAGE".into(),
                    input_tokens: 500,
                    cached_input_tokens: 0,
                    output_tokens: 0,
                },
                ModalityTokenDetail {
                    modality: "AUDIO".into(),
                    input_tokens: 2_000,
                    cached_input_tokens: 400,
                    output_tokens: 0,
                },
            ],
        )
        .await
        .unwrap();
    store.accrue_provider_earning(att2).await.unwrap();
    // Expected exact math:
    // - AUDIO non-cached (1600 * $0.30/1M * 100%) = 480,000 nanos
    // - AUDIO cached (400 * $0.03/1M * 100%)      =  12,000 nanos
    // - IMAGE (500 * $1.00/1M * 100%)             = 500,000 nanos (图片原价!)
    // - TEXT input (1000 * $1.00/1M * 80%)        = 800,000 nanos (输入八折!)
    // - OUTPUT (100 * $4.00/1M * 100%)            = 400,000 nanos
    // Total = 2,192,000 nanos!
    let earned2: i64 =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1")
            .bind(att2)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(earned2, 2_192_000);

    // =========================================================================
    // CHAIN 3: Unpriced AUDIO modality stays `uncertain` (NULL payable, NEVER $0 or text!)
    //          until audited reconciliation posts the verified bill amount!
    // =========================================================================
    let alias_no_audio = format!("google/no-audio-{uniq}");
    let (prov_na, vend_na, offer_na, rev_na) = seed_provider_supply(
        &pool,
        &format!("NoAudio-{uniq}"),
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta",
        &alias_no_audio,
        &format!("no-audio-{uniq}"),
        None,
        1_000_000_000,
        4_000_000_000,
        None,
        json!({"modality_rates": {}}), // NO audio rate!
    )
    .await;
    let att3 = admit_and_complete_attempt(
        &pool,
        org_id,
        proj_id,
        prov_na,
        vend_na,
        offer_na,
        rev_na,
        &alias_no_audio,
        2_000,
        100,
        1_500,
        100,
        None,
    )
    .await;
    store
        .save_request_modality_token_details(
            att3,
            &[ModalityTokenDetail {
                modality: "AUDIO".into(),
                input_tokens: 1_500,
                cached_input_tokens: 0,
                output_tokens: 0,
            }],
        )
        .await
        .unwrap();
    store.accrue_provider_earning(att3).await.unwrap();

    // ZERO row in provider_earnings — NEVER silently $0 or flattened to text!
    let earning_row_3: Option<i64> =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1")
            .bind(att3)
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert_eq!(earning_row_3, None);

    let pending_breakdowns = store
        .list_provider_earning_breakdowns(prov_na, true, 10)
        .await
        .unwrap();
    assert_eq!(pending_breakdowns.len(), 1);
    assert_eq!(pending_breakdowns[0].settlement_certainty, "uncertain");
    assert_eq!(pending_breakdowns[0].settled_payable_nanos, None);
    assert_eq!(
        pending_breakdowns[0].reconciliation_status,
        "pending_reconciliation"
    );
    assert!(
        pending_breakdowns[0]
            .unsupported_dimensions
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u["dimension"] == "audio_input_tokens")
    );

    // Reconcile against actual invoice statement -> posts verified payable into provider_earnings!
    let reconciled = store
        .reconcile_provider_attempt_breakdown(
            att3,
            850_000,
            "Verified against Google AI Studio December invoice audio line item",
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert_eq!(reconciled.reconciliation_status, "reconciled");
    assert_eq!(reconciled.reconciled_amount_nanos, Some(850_000));
    let earning_after_reconcile: i64 =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1")
            .bind(att3)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(earning_after_reconcile, 850_000);

    // =========================================================================
    // CHAIN 4: Canonical Multi-Source Cross-Provider Routing (lowest agreement-adjusted cost first)
    // =========================================================================
    let canonical_model = format!("google/gemini-2.5-canon-{uniq}");
    let upstream_google = format!("gemini-2.5-canon-{uniq}");
    let alias_expensive = format!("google/gemini-2.5-canon-{uniq}");
    let alias_cheaper = format!("openrouter/google/gemini-2.5-canon-{uniq}");

    // Provider A (direct Google, $2.00 + $6.00 = $8.00)
    let (_p_a, _v_a, _, _) = seed_provider_supply(
        &pool,
        &format!("CanonA-{uniq}"),
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta",
        &alias_expensive,
        &upstream_google,
        None,
        2_000_000_000,
        6_000_000_000,
        None,
        json!({}),
    )
    .await;

    // Provider B (OpenRouter carrying the SAME canonical `google/gemini-2.5-canon-{uniq}` at $1.00 + $3.00 = $4.00)
    let (p_b, v_b, _, _) = seed_provider_supply(
        &pool,
        &format!("CanonB-{uniq}"),
        "openrouter",
        "https://openrouter.ai/api/v1",
        &alias_cheaper,
        &canonical_model,
        Some(&format!("acct:or-{uniq}")),
        1_000_000_000,
        3_000_000_000,
        None,
        json!({}),
    )
    .await;
    // Also attach a monthly_minimum agreement on Provider B and verify single-attempt cost score works!
    let mm_terms = vec![StructuredProcurementTerm {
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
        effective_from: "2020-01-01T00:00:00Z".into(),
        effective_until: None,
        metadata: json!({}),
    }];
    let _ = store
        .upsert_procurement_agreement(UpsertProcurementAgreementInput {
            provider_id: p_b,
            vendor_id: None,
            vendor_revision: None,
            account_scope_key: Some(&format!("acct:or-{uniq}")),
            scope_kind: "account",
            model_aliases: &[],
            basis_kind: "official_list",
            currency: "USD",
            timezone: "UTC",
            effective_from: "2020-01-01T00:00:00Z",
            effective_until: None,
            status: "active",
            pricing_wait_status: "resolved",
            expected_revision: None,
            raw_expression: Some("下浮二成"),
            parse_status: "deterministic",
            parse_gaps: &json!([]),
            terms: &mm_terms,
            computation_tree: &json!({}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();

    let ranked = store
        .list_canonical_commercial_aliases(&canonical_model)
        .await
        .unwrap();
    assert_eq!(ranked.len(), 2);
    // Cheaper effective agreement-adjusted source (Provider B) ranks FIRST!
    assert_eq!(ranked[0], alias_cheaper);
    assert_eq!(ranked[1], alias_expensive);

    // Pause Provider B -> Provider A seamlessly continues serving under the SAME calling model name!
    sqlx::query("UPDATE vendors SET enabled = FALSE WHERE id = $1")
        .bind(v_b)
        .execute(&pool)
        .await
        .unwrap();
    let fallback = store
        .resolve_pooled_vendor_route(&ranked[1], &[])
        .await
        .unwrap()
        .unwrap();
    assert!(!fallback.all_disabled);
    assert_eq!(fallback.route.model.alias, alias_expensive);

    // =========================================================================
    // CHAIN 5: Single truth across breakdowns, dashboard, unpaid, settlements,
    // commercial reports + missing usage -> late usage -> replay zero double-count
    // =========================================================================
    let alias5 = format!("deepseek/ds-recon-{uniq}");
    let (prov5, vend5, offer5, rev5) = seed_provider_supply(
        &pool,
        &format!("DeepSeek-Recon-{uniq}"),
        "openai",
        "https://api.deepseek.com/v1",
        &alias5,
        &format!("ds-recon-{uniq}"),
        Some(&format!("acct:ds-{uniq}")),
        1_000_000_000, // $1.00 / 1M input
        2_000_000_000, // $2.00 / 1M output
        None,
        json!({"source_rules": {"holiday_calendar_absent_uses_peak_upper_bound": true}}),
    )
    .await;
    // 5a) Pending-reconciliation attempt accrued at $0.0020 (1000 in + 500 out -> 1000+1000 = 2000 nanos)
    let attempt5 = admit_and_complete_attempt(
        &pool, org_id, proj_id, prov5, vend5, offer5, rev5, &alias5, 2_000, 1_000, 1_000, 500, None,
    )
    .await;
    store.accrue_provider_earning(attempt5).await.unwrap();
    let dash_before = store.provider_dashboard(prov5, 30).await.unwrap();
    assert_eq!(dash_before["balances"][0]["earned_nanos"], "2000000");
    assert_eq!(dash_before["balances"][0]["unpaid_nanos"], "2000000");
    assert_eq!(dash_before["balances"][0]["paid_nanos"], "0");

    // Reconcile down to 1_500_000 nanos (off-peak holiday variance = -500_000).
    let rec5 = store
        .reconcile_provider_attempt_breakdown(
            attempt5,
            1_500_000,
            "Official off-peak holiday bill adjustment",
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert_eq!(rec5.reconciled_amount_nanos, Some(1_500_000));
    assert_eq!(rec5.variance_nanos, Some(-500_000));

    // Replay with exact same amount & reason -> strict idempotent no-op!
    let rec5_replay = store
        .reconcile_provider_attempt_breakdown(
            attempt5,
            1_500_000,
            "Official off-peak holiday bill adjustment",
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert_eq!(rec5_replay.reconciled_amount_nanos, Some(1_500_000));
    // Conflicting re-reconciliation is rejected with Conflict!
    assert!(matches!(
        store
            .reconcile_provider_attempt_breakdown(
                attempt5,
                1_200_000,
                "Conflicting second edit",
                OperatorAuditActor::Installation,
            )
            .await,
        Err(niu_storage::StoreError::Conflict)
    ));

    // Verify provider_dashboard AND settlement BOTH reflect 1_500_000 (unified truth!).
    let dash_after_rec = store.provider_dashboard(prov5, 30).await.unwrap();
    assert_eq!(dash_after_rec["balances"][0]["earned_nanos"], "1500000");
    assert_eq!(dash_after_rec["balances"][0]["unpaid_nanos"], "1500000");
    assert_eq!(dash_after_rec["balances"][0]["paid_nanos"], "0");

    let settlement_id = store
        .record_provider_settlement(prov5, Uuid::new_v4(), &format!("PAY-{uniq}"), &[attempt5])
        .await
        .unwrap();
    let settled_amount: i64 =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_settlements WHERE id = $1")
            .bind(settlement_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(settled_amount, 1_500_000);

    let dash_after_pay = store.provider_dashboard(prov5, 30).await.unwrap();
    assert_eq!(dash_after_pay["balances"][0]["earned_nanos"], "1500000");
    assert_eq!(dash_after_pay["balances"][0]["paid_nanos"], "1500000");
    assert_eq!(dash_after_pay["balances"][0]["unpaid_nanos"], "0");

    // 5b) Completed attempt with missing usage -> uncertain breakdown, 0 provider_earnings ->
    // late usage arrives -> upgrades cleanly once, replay never double-counts!
    let op_late = Uuid::new_v4();
    let att_late = Uuid::new_v4();
    sqlx::query("INSERT INTO operations (id, organization_id, project_id, model_alias) VALUES ($1, $2, $3, $4)")
        .bind(op_late).bind(org_id).bind(proj_id).bind(&alias5).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO attempts (id, operation_id, organization_id, project_id, resource_id, offer_revision, execution, usage_confidence) VALUES ($1, $2, $3, $4, $5, $6, 'not_sent', 'unknown')")
        .bind(att_late).bind(op_late).bind(org_id).bind(proj_id).bind(&alias5).bind(rev5.to_string()).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO managed_attempt_routes (attempt_id, vendor_id, model_alias, vendor_revision, model_revision, nonexecution_policy) VALUES ($1, $2, $3, 1, 1, 'gateway-safe-preexecution-v2')")
        .bind(att_late).bind(vend5).bind(&alias5).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO provider_attempt_offers (attempt_id, provider_id, offer_id, revision_id) VALUES ($1, $2, $3, $4)")
        .bind(att_late).bind(prov5).bind(offer5).bind(rev5).execute(&pool).await.unwrap();
    sqlx::query("UPDATE attempts SET execution='confirmed_completed', usage_confidence='unknown', settlement='reconciliation_required', dispatched_at=clock_timestamp(), completed_at=clock_timestamp() WHERE id=$1")
        .bind(att_late).execute(&pool).await.unwrap();

    store.accrue_provider_earning(att_late).await.unwrap();
    let late_bds = store
        .list_provider_earning_breakdowns(prov5, true, 50)
        .await
        .unwrap();
    let late_bd = late_bds.iter().find(|r| r.attempt_id == att_late).unwrap();
    assert_eq!(late_bd.settlement_certainty, "uncertain");
    assert_eq!(late_bd.settled_payable_nanos, None);
    let late_pe_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_earnings WHERE attempt_id = $1")
            .bind(att_late)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(late_pe_count, 0);

    // Late usage arrives!
    sqlx::query("UPDATE attempts SET usage_confidence='provider_reported', prompt_tokens=1000, completion_tokens=250 WHERE id=$1")
        .bind(att_late).execute(&pool).await.unwrap();
    store.accrue_provider_earning(att_late).await.unwrap();
    // Replay accrual twice -> must NOT double-count or mutate!
    store.accrue_provider_earning(att_late).await.unwrap();
    let late_pe_after: Vec<i64> =
        sqlx::query_scalar("SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1")
            .bind(att_late)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(late_pe_after, vec![1_500_000]); // 1000 * $1/1M + 250 * $2/1M = 1_000_000 + 500_000 = 1_500_000
    let dash_final = store.provider_dashboard(prov5, 30).await.unwrap();
    assert_eq!(dash_final["balances"][0]["earned_nanos"], "3000000"); // 1_500_000 (reconciled & paid) + 1_500_000 (late usage)
    assert_eq!(dash_final["balances"][0]["paid_nanos"], "1500000");
    assert_eq!(dash_final["balances"][0]["unpaid_nanos"], "1500000");
}
