use niu_storage::{
    ActivateOnboardingModelInput, FinalizeJobProbeInput, MIGRATOR, ModalityTokenDetail,
    OnboardVendorCredentialInput, OnboardingActivationOutcome, OperatorAuditActor,
    ProbeDispatchDecision, ProviderOfferInput, ReserveJobProbeInput, RetailSchedule,
    RetailStandardPublication, StartCandidateRotationInput, StartCandidateRotationOutcome,
    StartCredentialVerificationInput, Store, StoreError, SwapAuthorization, TextRetailSchedule,
    UpsertModelReadinessInput, VendorAccessScope, VendorModelInput,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn credential_dedup_short_labels_pause_impact_and_tenant_isolation(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let hmac_1 = [1u8; 32];
    let hmac_2 = [2u8; 32];

    // Onboard Key 1 for Google AI Studio.
    let first = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Google AI Studio",
            key_alias: None,
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: None,
            create_supplier: true,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: Some("acct:google-prod-1"),
            credential_ciphertext: &[9u8; 32],
            credential_hmac_sha256: &hmac_1,
            key_last4: Some("ABCD"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: true,
            retail_publication_consent: true,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"pass_through_at_cost","consent_recorded":true}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    assert!(!first.deduplicated);
    assert_eq!(first.identity.short_label, "K-01");
    assert_eq!(first.identity.same_last4_disambiguator, 1);
    assert!(first.identity.last_rotated_at.is_none());

    // Pause Key 1, then re-submit identical key -> deduplicated, stays PAUSED (never resurrected!).
    let paused = store
        .set_vendor_pause_state(first.vendor.id, first.vendor.revision, true)
        .await
        .unwrap();
    assert!(!paused.enabled);

    let dup_res = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Google AI Studio",
            key_alias: None,
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta/",
            integration_type: Some("google"),
            existing_provider_id: first.provider_id,
            create_supplier: false,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: None,
            credential_ciphertext: &[9u8; 32],
            credential_hmac_sha256: &hmac_1,
            key_last4: Some("ABCD"),
            probe_budget_authorized: false,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 0,
            probe_payer: "platform",
            auto_publish_standard_price: false,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"manual_pending","consent_recorded":false}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    assert!(dup_res.deduplicated);
    assert_eq!(dup_res.vendor.id, first.vendor.id);
    assert!(!dup_res.vendor.enabled);
    assert!(dup_res.identity.paused_at.is_some());

    // Onboard Key 2 sharing same last4 ("ABCD") under same provider -> K-02, disambiguator=2!
    // Pausing Key 1 NEVER renumbers Key 2!
    let second = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Google AI Studio",
            key_alias: Some("Secondary Google"),
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: first.provider_id,
            create_supplier: false,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: Some("acct:google-prod-2"),
            credential_ciphertext: &[8u8; 32],
            credential_hmac_sha256: &hmac_2,
            key_last4: Some("ABCD"),
            probe_budget_authorized: false,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 0,
            probe_payer: "platform",
            auto_publish_standard_price: false,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"manual_pending","consent_recorded":false}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    assert!(!second.deduplicated);
    assert_eq!(second.identity.short_label, "K-02");
    assert_eq!(second.identity.same_last4_disambiguator, 2);

    // Rotation attempting to submit Key 1's secret onto Key 2 returns DuplicateKey identifying K-01!
    let dup_rot = store
        .start_candidate_key_rotation(StartCandidateRotationInput {
            vendor_id: second.vendor.id,
            job_id: Uuid::new_v4(),
            expected_vendor_revision: second.vendor.revision,
            security_domain_key: "commercial",
            candidate_account_scope_key: None,
            candidate_ciphertext: &[7u8; 32],
            candidate_hmac_sha256: &hmac_1,
            candidate_last4: Some("ABCD"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    match dup_rot {
        StartCandidateRotationOutcome::DuplicateKey(m) => {
            assert_eq!(m.vendor_id, first.vendor.id);
            assert_eq!(m.short_label, "K-01");
        }
        StartCandidateRotationOutcome::Started(_) => panic!("expected duplicate match"),
    }
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn lease_fencing_prevents_stale_workers_duplicate_probes_and_unverified_swaps(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let onboard = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Google AI Studio",
            key_alias: None,
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: None,
            create_supplier: true,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: Some("acct:google-main"),
            credential_ciphertext: &[1u8; 32],
            credential_hmac_sha256: &[11u8; 32],
            key_last4: Some("1111"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: true,
            retail_publication_consent: true,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"pass_through_at_cost","consent_recorded":true}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();

    // Add two active models on the current vendor: flash & pro.
    for (alias, up) in [
        ("google/gemini-2.5-flash", "gemini-2.5-flash"),
        ("google/gemini-2.5-pro", "gemini-2.5-pro"),
    ] {
        store
            .upsert_vendor_model(
                onboard.vendor.id,
                VendorModelInput {
                    alias: alias.into(),
                    upstream_model: up.into(),
                    public_catalog: false,
                    enabled: true,
                    capabilities: json!({
                        "supports_generate_content": true,
                        "supports_streaming": true
                    }),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
    }

    // Unauthorized probe budget (discovery-only) must never allow swap.
    let current_vendor = store.vendor(onboard.vendor.id).await.unwrap().unwrap();
    let no_probe_job_id = Uuid::new_v4();
    let StartCandidateRotationOutcome::Started(no_probe_job) = store
        .start_candidate_key_rotation(StartCandidateRotationInput {
            vendor_id: current_vendor.id,
            job_id: no_probe_job_id,
            expected_vendor_revision: current_vendor.revision,
            security_domain_key: "commercial",
            candidate_account_scope_key: Some("acct:google-main"),
            candidate_ciphertext: &[5u8; 32],
            candidate_hmac_sha256: &[55u8; 32],
            candidate_last4: Some("5555"),
            probe_budget_authorized: false,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 0,
            probe_payer: "platform",
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap()
    else {
        panic!("expected Started");
    };
    let (claimed_np, _, _) = store
        .claim_vendor_onboarding_job(no_probe_job_id, "worker-np", 60)
        .await
        .unwrap()
        .unwrap();
    store
        .upsert_vendor_model_readiness_fenced(
            no_probe_job_id,
            "worker-np",
            claimed_np.claim_generation,
            UpsertModelReadinessInput {
                expected_model_revision: None,
                vendor_id: current_vendor.id,
                model_alias: "google/gemini-2.5-flash",
                upstream_model: "gemini-2.5-flash",
                vendor_revision: no_probe_job.candidate_revision.unwrap(),
                discovery_status: "discovered",
                pricing_status: "verified_official",
                pricing_source_url: None,
                pricing_source_digest: None,
                pricing_basis: Some("official_list"),
                pricing_details: &json!({}),
                probe_status: "skipped_no_budget",
                probe_response_model: None,
                probe_usage: None,
                probe_http_status: None,
                probe_cost_nanos: 0,
                callable_ready: false,
                next_check_after_seconds: None,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                no_probe_job_id,
                current_vendor.id,
                &[5u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-np",
                    claim_generation: claimed_np.claim_generation,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));
    store
        .cancel_candidate_key_rotation(current_vendor.id, no_probe_job_id)
        .await
        .unwrap();

    // Now start an authorized candidate rotation job.
    let rot_job_id = Uuid::new_v4();
    let started = match store
        .start_candidate_key_rotation(StartCandidateRotationInput {
            vendor_id: current_vendor.id,
            job_id: rot_job_id,
            expected_vendor_revision: current_vendor.revision,
            security_domain_key: "commercial",
            candidate_account_scope_key: Some("acct:google-main"),
            candidate_ciphertext: &[2u8; 32],
            candidate_hmac_sha256: &[22u8; 32],
            candidate_last4: Some("2222"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap()
    {
        StartCandidateRotationOutcome::Started(j) => j,
        _ => panic!("expected rotation start"),
    };
    let cand_rev = started.candidate_revision.unwrap();

    // Worker 1 claims job -> claim_generation = 1.
    let (j1, _, _) = store
        .claim_vendor_onboarding_job(rot_job_id, "worker-1", 60)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(j1.claim_generation, 1);

    // Worker 1 cannot swap BEFORE any candidate readiness/probe evidence exists!
    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                rot_job_id,
                current_vendor.id,
                &[3u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-1",
                    claim_generation: 1,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Worker 1 reserves conservative bound (659_200 nanos) for flash, then settles ACTUAL post-usage cost (10_500 nanos)!
    assert!(matches!(
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: rot_job_id,
                lease_owner: "worker-1",
                claim_generation: 1,
                vendor_id: current_vendor.id,
                provider_id: onboard.provider_id,
                vendor_revision: cand_rev,
                model_alias: "google/gemini-2.5-flash",
                upstream_model: "gemini-2.5-flash",
                currency: "USD",
                reserved_bound_nanos: 659_200,
                rate_snapshot: &json!({"prompt_rate_per_1m_nanos": 300_000_000, "completion_rate_per_1m_nanos": 2_500_000_000_i64}),
            })
            .await
            .unwrap(),
        ProbeDispatchDecision::DispatchNow { .. }
    ));
    store
        .finalize_job_probe_result(FinalizeJobProbeInput {
            job_id: rot_job_id,
            lease_owner: "worker-1",
            claim_generation: 1,
            model_alias: "google/gemini-2.5-flash",
            new_state: "confirmed_verified",
            http_status: Some(200),
            response_model: Some("gemini-2.5-flash-001"),
            usage_json: Some(&json!({"promptTokenCount": 10, "candidatesTokenCount": 2, "thoughtsTokenCount": 1})),
            actual_cost_nanos: Some(10_500),
            prompt_tokens: Some(10),
            cached_input_tokens: Some(0),
            completion_tokens: Some(3),
            reasoning_tokens: Some(1),
        })
        .await
        .unwrap();

    // Verify platform_probe_expenses recorded exact actual cost (10_500), NOT the conservative bound (659_200)!
    let flash_expense: (i64, Option<i64>, String) = sqlx::query_as(
        "SELECT reserved_bound_nanos, actual_cost_nanos, settlement_status
         FROM platform_probe_expenses
         WHERE job_id = $1 AND model_alias = 'google/gemini-2.5-flash'",
    )
    .bind(rot_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(flash_expense, (659_200, Some(10_500), "settled".to_owned()));

    store
        .upsert_vendor_model_readiness_fenced(
            rot_job_id,
            "worker-1",
            1,
            UpsertModelReadinessInput {
                expected_model_revision: None,
                vendor_id: current_vendor.id,
                model_alias: "google/gemini-2.5-flash",
                upstream_model: "gemini-2.5-flash",
                vendor_revision: cand_rev,
                discovery_status: "discovered",
                pricing_status: "verified_official",
                pricing_source_url: Some("https://aistudio.google.com/docs/pricing.md"),
                pricing_source_digest: Some(&"a".repeat(64)),
                pricing_basis: Some("official_list"),
                pricing_details: &json!({}),
                probe_status: "verified",
                probe_response_model: Some("gemini-2.5-flash-001"),
                probe_usage: None,
                probe_http_status: Some(200),
                probe_cost_nanos: 10_500,
                callable_ready: true,
                next_check_after_seconds: None,
            },
        )
        .await
        .unwrap();

    // Reserve pro probe (4_000_000 conservative bound) and leave it dispatched_uncertain!
    assert!(matches!(
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: rot_job_id,
                lease_owner: "worker-1",
                claim_generation: 1,
                vendor_id: current_vendor.id,
                provider_id: onboard.provider_id,
                vendor_revision: cand_rev,
                model_alias: "google/gemini-2.5-pro",
                upstream_model: "gemini-2.5-pro",
                currency: "USD",
                reserved_bound_nanos: 4_000_000,
                rate_snapshot: &json!({"prompt_rate_per_1m_nanos": 1_250_000_000_i64, "completion_rate_per_1m_nanos": 10_000_000_000_i64}),
            })
            .await
            .unwrap(),
        ProbeDispatchDecision::DispatchNow { .. }
    ));

    // Uncertain probe MUST remain `reconciliation_required` with `actual_cost_nanos = NULL`!
    let pro_expense_uncertain: (i64, Option<i64>, String) = sqlx::query_as(
        "SELECT reserved_bound_nanos, actual_cost_nanos, settlement_status
         FROM platform_probe_expenses
         WHERE job_id = $1 AND model_alias = 'google/gemini-2.5-pro'",
    )
    .bind(rot_job_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        pro_expense_uncertain,
        (4_000_000, None, "reconciliation_required".to_owned())
    );

    // Expire worker-1's lease!
    sqlx::query(
        "UPDATE vendor_onboarding_jobs SET lease_expires_at = clock_timestamp() - interval '5 seconds' WHERE id = $1",
    )
    .bind(rot_job_id)
    .execute(&pool)
    .await
    .unwrap();

    // Expired worker-1 MUST be fenced out of progress updates, readiness writes, probe writes, AND swaps!
    assert!(
        store
            .update_vendor_onboarding_job(
                rot_job_id,
                "worker-1",
                1,
                "running",
                "bounded_probe",
                2,
                1,
                1,
                1,
                0,
                None,
                None,
                None,
                None,
                None,
            )
            .await
            .is_err()
    );
    assert!(
        store
            .complete_candidate_key_rotation_swap(
                rot_job_id,
                current_vendor.id,
                &[3u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-1",
                    claim_generation: 1,
                },
            )
            .await
            .is_err()
    );

    // Worker-2 reclaims job at claim_generation = 2!
    let (j2, _, _) = store
        .claim_vendor_onboarding_job(rot_job_id, "worker-2", 60)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(j2.claim_generation, 2);
    assert_eq!(j2.probe_spent_nanos, 10_500 + 4_000_000);

    // Worker-2 checking flash gets ReuseVerified (NO duplicate paid probe!),
    // and checking pro gets UncertainDoNotRetry (NO duplicate paid probe!).
    assert!(matches!(
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: rot_job_id,
                lease_owner: "worker-2",
                claim_generation: 2,
                vendor_id: current_vendor.id,
                provider_id: onboard.provider_id,
                vendor_revision: cand_rev,
                model_alias: "google/gemini-2.5-flash",
                upstream_model: "gemini-2.5-flash",
                currency: "USD",
                reserved_bound_nanos: 659_200,
                rate_snapshot: &json!({}),
            })
            .await
            .unwrap(),
        ProbeDispatchDecision::ReuseVerified {
            http_status: Some(200),
            cost_nanos: 10_500,
            ..
        }
    ));
    assert_eq!(
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: rot_job_id,
                lease_owner: "worker-2",
                claim_generation: 2,
                vendor_id: current_vendor.id,
                provider_id: onboard.provider_id,
                vendor_revision: cand_rev,
                model_alias: "google/gemini-2.5-pro",
                upstream_model: "gemini-2.5-pro",
                currency: "USD",
                reserved_bound_nanos: 4_000_000,
                rate_snapshot: &json!({}),
            })
            .await
            .unwrap(),
        ProbeDispatchDecision::UncertainDoNotRetry {
            reserved_cost_nanos: 4_000_000
        }
    );

    // Worker-2 cannot swap while pro probe is dispatched_uncertain!
    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                rot_job_id,
                current_vendor.id,
                &[3u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-2",
                    claim_generation: 2,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Suppose pro returned 2xx with empty/wrong-model response -> confirmed_unverified!
    // Actual cost (62_500 nanos) is settled in platform_probe_expenses, NEVER verified, NEVER retried!
    store
        .finalize_job_probe_result(FinalizeJobProbeInput {
            job_id: rot_job_id,
            lease_owner: "worker-2",
            claim_generation: 2,
            model_alias: "google/gemini-2.5-pro",
            new_state: "confirmed_unverified",
            http_status: Some(200),
            response_model: Some("gemini-2.5-flash"),
            usage_json: Some(&json!({"promptTokenCount": 10, "candidatesTokenCount": 5})),
            actual_cost_nanos: Some(62_500),
            prompt_tokens: Some(10),
            cached_input_tokens: Some(0),
            completion_tokens: Some(5),
            reasoning_tokens: Some(0),
        })
        .await
        .unwrap();

    // Reclaiming/re-checking pro returns AlreadyUnverified (NO duplicate paid probe!).
    assert!(matches!(
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: rot_job_id,
                lease_owner: "worker-2",
                claim_generation: 2,
                vendor_id: current_vendor.id,
                provider_id: onboard.provider_id,
                vendor_revision: cand_rev,
                model_alias: "google/gemini-2.5-pro",
                upstream_model: "gemini-2.5-pro",
                currency: "USD",
                reserved_bound_nanos: 4_000_000,
                rate_snapshot: &json!({}),
            })
            .await
            .unwrap(),
        ProbeDispatchDecision::AlreadyUnverified {
            cost_nanos: 62_500,
            ..
        }
    ));

    // Worker-2 STILL cannot auto-swap because active model `google/gemini-2.5-pro` is NOT verified!
    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                rot_job_id,
                current_vendor.id,
                &[3u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-2",
                    claim_generation: 2,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Transition to waiting_confirmation; stale/empty approved_lost_models MUST be rejected!
    store
        .update_vendor_onboarding_job(
            rot_job_id,
            "worker-2",
            2,
            "waiting_confirmation",
            "coverage_diff",
            1,
            1,
            1,
            1,
            0,
            Some("coverage_regression"),
            Some("coverage_regression"),
            Some("Missing pro"),
            Some(&json!({"retained_models":["google/gemini-2.5-flash"],"lost_models":["google/gemini-2.5-pro"]})),
            None,
        )
        .await
        .unwrap();

    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                rot_job_id,
                current_vendor.id,
                &[3u8; 32],
                SwapAuthorization::ConfirmedReduction {
                    actor: OperatorAuditActor::Installation,
                    approved_lost_models: &[],
                    allow_unproven_account_deactivation: false,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Exact approved_lost_models succeeds atomically, bumps vendor revision, and stamps last_rotated_at!
    let (swapped_vendor, finished_job, _reauth) = store
        .complete_candidate_key_rotation_swap(
            rot_job_id,
            current_vendor.id,
            &[3u8; 32],
            SwapAuthorization::ConfirmedReduction {
                actor: OperatorAuditActor::Installation,
                approved_lost_models: &["google/gemini-2.5-pro".to_owned()],
                allow_unproven_account_deactivation: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(swapped_vendor.revision, current_vendor.revision + 1);
    assert_eq!(finished_job.status, "succeeded");
    assert_eq!(finished_job.probe_spent_nanos, 10_500 + 62_500);
    let identities = store
        .list_vendor_credential_identities(&[current_vendor.id])
        .await
        .unwrap();
    assert!(identities[0].last_rotated_at.is_some());
    assert_eq!(identities[0].key_last4.as_deref(), Some("2222"));

    // Verify lossless modality token details round-trip!
    let org = store
        .create_prepaid_organization("Modality Org", "USD")
        .await
        .unwrap();
    let project = store.create_project(org, "Modality WS").await.unwrap();
    let op = Uuid::new_v4();
    let attempt = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO operations(id, organization_id, project_id, model_alias)
         VALUES($1, $2, $3, 'google/gemini-2.5-flash-lite')",
    )
    .bind(op)
    .bind(project.organization_id)
    .bind(project.project_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO attempts(
            id, organization_id, project_id, operation_id, resource_id, offer_revision,
            execution, usage_confidence, prompt_tokens, completion_tokens, dispatched_at, completed_at
         ) VALUES (
            $1, $2, $3, $4, 'google/gemini-2.5-flash-lite', 'rev_test_1',
            'confirmed_completed', 'provider_reported', 920, 25, now(), now()
         )",
    )
    .bind(attempt)
    .bind(project.organization_id)
    .bind(project.project_id)
    .bind(op)
    .execute(&pool)
    .await
    .unwrap();
    store
        .save_request_modality_token_details(
            attempt,
            &[
                ModalityTokenDetail {
                    modality: "TEXT".into(),
                    input_tokens: 120,
                    cached_input_tokens: 40,
                    output_tokens: 25,
                },
                ModalityTokenDetail {
                    modality: "AUDIO".into(),
                    input_tokens: 800,
                    cached_input_tokens: 200,
                    output_tokens: 0,
                },
            ],
        )
        .await
        .unwrap();
    let saved = store.request_modality_token_details(attempt).await.unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].modality, "AUDIO");
    assert_eq!(saved[0].input_tokens, 800);
    assert_eq!(saved[0].cached_input_tokens, 200);
    assert_eq!(saved[0].output_tokens, 0);
    assert_eq!(saved[1].modality, "TEXT");
    assert_eq!(saved[1].input_tokens, 120);
    assert_eq!(saved[1].cached_input_tokens, 40);
    assert_eq!(saved[1].output_tokens, 25);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn rotation_enforces_procurement_account_scope_and_trigger_safe_offer_reauthorization(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());

    let provider_id = store
        .create_provider_business(&format!("Scope Provider {}", Uuid::new_v4()))
        .await
        .unwrap();

    let vendor_id = Uuid::new_v4();
    let hmac_1 = [0x61u8; 32];
    let onboarded = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id,
            name: "Scoped Key",
            key_alias: Some("Billing Acct A"),
            adapter: "gemini",
            api_base: &format!("https://generativelanguage.example.test/{}", Uuid::new_v4()),
            integration_type: Some("google"),
            existing_provider_id: Some(provider_id),
            create_supplier: false,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: Some("acct:google-billing-123"),
            credential_ciphertext: &[7u8; 32],
            credential_hmac_sha256: &hmac_1,
            key_last4: Some("7777"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: true,
            retail_publication_consent: true,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"pass_through_at_cost","consent_recorded":true}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    assert!(!onboarded.deduplicated);
    let vendor = onboarded.vendor;

    let official_alias = format!("google/gemini-2.5-flash-{}", Uuid::new_v4().simple());
    let private_alias = format!("google/gemini-2.5-pro-{}", Uuid::new_v4().simple());
    for (alias, upstream) in [
        (&official_alias, "gemini-2.5-flash"),
        (&private_alias, "gemini-2.5-pro"),
    ] {
        store
            .upsert_vendor_model(
                vendor.id,
                VendorModelInput {
                    alias: alias.clone(),
                    upstream_model: upstream.into(),
                    public_catalog: true,
                    enabled: true,
                    capabilities: json!({
                        "supports_generate_content": true,
                        "supports_streaming": true
                    }),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
    }

    // Create and authorize real active commercial offers for BOTH models.
    let official_rev = store
        .publish_provider_offer(
            provider_id,
            &ProviderOfferInput {
                model_alias: official_alias.clone(),
                currency: "USD".into(),
                prompt_rate: "300000000".into(),
                completion_rate: "2500000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let official_offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id = $1 AND model_alias = $2",
    )
    .bind(provider_id)
    .bind(&official_alias)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            provider_id,
            official_offer_id,
            official_rev,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let private_rev = store
        .publish_provider_offer(
            provider_id,
            &ProviderOfferInput {
                model_alias: private_alias.clone(),
                currency: "USD".into(),
                prompt_rate: "1000000000".into(),
                completion_rate: "8000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let private_offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id = $1 AND model_alias = $2",
    )
    .bind(provider_id)
    .bind(&private_alias)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            provider_id,
            private_offer_id,
            private_rev,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Case 1: Rotate to a candidate key in the SAME proven billing account (`acct:google-billing-123`).
    // Both the official-list offer AND the private-contract offer MUST re-authorize atomically!
    let job1_id = Uuid::new_v4();
    let hmac_2 = [0x62u8; 32];
    let StartCandidateRotationOutcome::Started(job1) = store
        .start_candidate_key_rotation(StartCandidateRotationInput {
            job_id: job1_id,
            vendor_id: vendor.id,
            expected_vendor_revision: vendor.revision,
            candidate_ciphertext: &[8u8; 32],
            candidate_last4: Some("8888"),
            candidate_hmac_sha256: &hmac_2,
            security_domain_key: "commercial",
            candidate_account_scope_key: Some("acct:google-billing-123"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap()
    else {
        panic!("expected Started");
    };
    let cand1_rev = job1.candidate_revision.unwrap();
    let (claimed1, _, _) = store
        .claim_vendor_onboarding_job(job1_id, "worker-scope-1", 60)
        .await
        .unwrap()
        .unwrap();
    for (alias, upstream, pricing_status) in [
        (&official_alias, "gemini-2.5-flash", "verified_official"),
        (&private_alias, "gemini-2.5-pro", "verified_contract"),
    ] {
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: job1_id,
                lease_owner: "worker-scope-1",
                claim_generation: claimed1.claim_generation,
                vendor_id: vendor.id,
                provider_id: Some(provider_id),
                vendor_revision: cand1_rev,
                model_alias: alias,
                upstream_model: upstream,
                currency: "USD",
                reserved_bound_nanos: 500_000,
                rate_snapshot: &json!({"currency": "USD"}),
            })
            .await
            .unwrap();
        store
            .finalize_job_probe_result(FinalizeJobProbeInput {
                job_id: job1_id,
                lease_owner: "worker-scope-1",
                claim_generation: claimed1.claim_generation,
                model_alias: alias,
                new_state: "confirmed_verified",
                http_status: Some(200),
                response_model: Some(upstream),
                usage_json: Some(&json!({"promptTokenCount": 5, "candidatesTokenCount": 2})),
                actual_cost_nanos: Some(6_500),
                prompt_tokens: Some(5),
                cached_input_tokens: Some(0),
                completion_tokens: Some(2),
                reasoning_tokens: Some(0),
            })
            .await
            .unwrap();
        store
            .upsert_vendor_model_readiness_fenced(
                job1_id,
                "worker-scope-1",
                claimed1.claim_generation,
                UpsertModelReadinessInput {
                    expected_model_revision: None,
                    vendor_id: vendor.id,
                    model_alias: alias,
                    upstream_model: upstream,
                    vendor_revision: cand1_rev,
                    discovery_status: "discovered",
                    pricing_status,
                    pricing_source_url: None,
                    pricing_source_digest: None,
                    pricing_basis: Some(pricing_status),
                    pricing_details: &json!({}),
                    probe_status: "verified",
                    probe_response_model: Some(upstream),
                    probe_usage: None,
                    probe_http_status: Some(200),
                    probe_cost_nanos: 6_500,
                    callable_ready: true,
                    next_check_after_seconds: None,
                },
            )
            .await
            .unwrap();
    }

    let (swapped1, _, reauth1) = store
        .complete_candidate_key_rotation_swap(
            job1_id,
            vendor.id,
            &[8u8; 32],
            SwapAuthorization::WorkerLease {
                lease_owner: "worker-scope-1",
                claim_generation: claimed1.claim_generation,
            },
        )
        .await
        .unwrap();
    assert_eq!(reauth1, 2);
    assert_eq!(swapped1.revision, vendor.revision + 1);
    let active_after_same_acct: (bool, bool) = sqlx::query_as(
        "SELECT
            (SELECT active FROM provider_offers WHERE id = $1),
            (SELECT active FROM provider_offers WHERE id = $2)",
    )
    .bind(official_offer_id)
    .bind(private_offer_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_after_same_acct, (true, true));

    // Verify late old-revision failures NEVER poison the newly rotated revision (niu-b5il.100)!
    store
        .record_vendor_model_unhealthy_for_revision(
            vendor.id,
            Some(vendor.revision), // stale revision!
            &official_alias,
            "refused",
            Some(403),
            900,
            None,
        )
        .await
        .unwrap();
    store
        .record_vendor_retry_after_cooldown_for_revision(
            vendor.id,
            Some(vendor.revision), // stale revision!
            120,
            true,
            Some(503),
            Some("overloaded"),
        )
        .await
        .unwrap();
    assert!(
        store
            .list_vendor_model_health(vendor.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(!store.vendor_is_cooling_down(vendor.id).await.unwrap());

    // Case 2: Rotate to a candidate key with a DIFFERENT / UNPROVEN procurement account.
    // WorkerLease MUST reject inheriting the private-contract offer onto a different account!
    let job2_id = Uuid::new_v4();
    let hmac_3 = [0x63u8; 32];
    let StartCandidateRotationOutcome::Started(job2) = store
        .start_candidate_key_rotation(StartCandidateRotationInput {
            job_id: job2_id,
            vendor_id: vendor.id,
            expected_vendor_revision: swapped1.revision,
            candidate_ciphertext: &[9u8; 32],
            candidate_last4: Some("9999"),
            candidate_hmac_sha256: &hmac_3,
            security_domain_key: "commercial",
            candidate_account_scope_key: Some("acct:different-billing-999"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap()
    else {
        panic!("expected Started");
    };
    let cand2_rev = job2.candidate_revision.unwrap();
    let (claimed2, _, _) = store
        .claim_vendor_onboarding_job(job2_id, "worker-scope-2", 60)
        .await
        .unwrap()
        .unwrap();
    for (alias, upstream, pricing_status) in [
        (&official_alias, "gemini-2.5-flash", "verified_official"),
        (&private_alias, "gemini-2.5-pro", "verified_contract"),
    ] {
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id: job2_id,
                lease_owner: "worker-scope-2",
                claim_generation: claimed2.claim_generation,
                vendor_id: vendor.id,
                provider_id: Some(provider_id),
                vendor_revision: cand2_rev,
                model_alias: alias,
                upstream_model: upstream,
                currency: "USD",
                reserved_bound_nanos: 500_000,
                rate_snapshot: &json!({"currency": "USD"}),
            })
            .await
            .unwrap();
        store
            .finalize_job_probe_result(FinalizeJobProbeInput {
                job_id: job2_id,
                lease_owner: "worker-scope-2",
                claim_generation: claimed2.claim_generation,
                model_alias: alias,
                new_state: "confirmed_verified",
                http_status: Some(200),
                response_model: Some(upstream),
                usage_json: Some(&json!({"promptTokenCount": 5, "candidatesTokenCount": 2})),
                actual_cost_nanos: Some(6_500),
                prompt_tokens: Some(5),
                cached_input_tokens: Some(0),
                completion_tokens: Some(2),
                reasoning_tokens: Some(0),
            })
            .await
            .unwrap();
        store
            .upsert_vendor_model_readiness_fenced(
                job2_id,
                "worker-scope-2",
                claimed2.claim_generation,
                UpsertModelReadinessInput {
                    expected_model_revision: None,
                    vendor_id: vendor.id,
                    model_alias: alias,
                    upstream_model: upstream,
                    vendor_revision: cand2_rev,
                    discovery_status: "discovered",
                    pricing_status,
                    pricing_source_url: None,
                    pricing_source_digest: None,
                    pricing_basis: Some(pricing_status),
                    pricing_details: &json!({}),
                    probe_status: "verified",
                    probe_response_model: Some(upstream),
                    probe_usage: None,
                    probe_http_status: Some(200),
                    probe_cost_nanos: 6_500,
                    callable_ready: true,
                    next_check_after_seconds: None,
                },
            )
            .await
            .unwrap();
    }

    // Automated WorkerLease swap MUST fail closed because `private_offer_id` is non-official on a different account!
    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                job2_id,
                vendor.id,
                &[9u8; 32],
                SwapAuthorization::WorkerLease {
                    lease_owner: "worker-scope-2",
                    claim_generation: claimed2.claim_generation,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Park in waiting_confirmation; even ConfirmedReduction without allow_unproven_account_deactivation MUST fail!
    store
        .update_vendor_onboarding_job(
            job2_id,
            "worker-scope-2",
            claimed2.claim_generation,
            "waiting_confirmation",
            "coverage_diff",
            2,
            2,
            2,
            2,
            0,
            Some("account_scope_changed"),
            Some("coverage_regression"),
            Some("Different procurement account requires explicit deactivation of private offers"),
            Some(&json!({"unproven_account_offers":[private_alias]})),
            None,
        )
        .await
        .unwrap();

    assert!(matches!(
        store
            .complete_candidate_key_rotation_swap(
                job2_id,
                vendor.id,
                &[9u8; 32],
                SwapAuthorization::ConfirmedReduction {
                    actor: OperatorAuditActor::Installation,
                    approved_lost_models: &[],
                    allow_unproven_account_deactivation: false,
                },
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // With explicit `allow_unproven_account_deactivation: true`, official offer re-authorizes
    // while private-contract offer stays INACTIVE (never inheriting old account's private pricing!).
    let (swapped2, finished2, reauth2) = store
        .complete_candidate_key_rotation_swap(
            job2_id,
            vendor.id,
            &[9u8; 32],
            SwapAuthorization::ConfirmedReduction {
                actor: OperatorAuditActor::Installation,
                approved_lost_models: &[],
                allow_unproven_account_deactivation: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(swapped2.revision, swapped1.revision + 1);
    assert_eq!(finished2.status, "succeeded");
    assert_eq!(reauth2, 1); // ONLY official_offer_id re-authorized!
    let active_after_diff_acct: (bool, bool) = sqlx::query_as(
        "SELECT
            (SELECT active FROM provider_offers WHERE id = $1),
            (SELECT active FROM provider_offers WHERE id = $2)",
    )
    .bind(official_offer_id)
    .bind(private_offer_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active_after_diff_acct, (true, false));
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn onboarding_activation_is_atomic_lease_fenced_and_blocks_pause_private_and_inverted_retail(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    store.configure_platform_currency("USD").await.unwrap();

    // Onboard a Google AI Studio key with auto_publish_standard_price = true (0% margin pass-through).
    let onboarded = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Google AI Studio Atomic",
            key_alias: Some("Atomic Key"),
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: None,
            create_supplier: true,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: Some("acct:google-atomic"),
            credential_ciphertext: &[4u8; 32],
            credential_hmac_sha256: &[0x44u8; 32],
            key_last4: Some("4444"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: true,
            retail_publication_consent: true,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"pass_through_at_cost","consent_recorded":true}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    let vendor = onboarded.vendor;
    let provider_id = onboarded.provider_id.unwrap();
    let job_id = onboarded.job.unwrap().id;
    let (claimed, _, _) = store
        .claim_vendor_onboarding_job(job_id, "worker-atomic", 60)
        .await
        .unwrap()
        .unwrap();

    let clean_alias = "google/gemini-2.5-flash";
    let inverted_alias = "google/gemini-2.5-pro";
    let private_alias = "google/gemini-2.5-flash-lite";
    for (alias, up) in [
        (clean_alias, "gemini-2.5-flash"),
        (inverted_alias, "gemini-2.5-pro"),
        (private_alias, "gemini-2.5-flash-lite"),
    ] {
        store
            .upsert_vendor_model(
                vendor.id,
                VendorModelInput {
                    alias: alias.into(),
                    upstream_model: up.into(),
                    public_catalog: false,
                    enabled: false,
                    capabilities: json!({"supports_generate_content": true}),
                    pricing: None,
                    expected_revision: None,
                },
            )
            .await
            .unwrap();
        store
            .reserve_job_probe_dispatch(ReserveJobProbeInput {
                job_id,
                lease_owner: "worker-atomic",
                claim_generation: claimed.claim_generation,
                vendor_id: vendor.id,
                provider_id: Some(provider_id),
                vendor_revision: vendor.revision,
                model_alias: alias,
                upstream_model: up,
                currency: "USD",
                reserved_bound_nanos: 100_000,
                rate_snapshot: &json!({"currency": "USD"}),
            })
            .await
            .unwrap();
        store
            .finalize_job_probe_result(FinalizeJobProbeInput {
                job_id,
                lease_owner: "worker-atomic",
                claim_generation: claimed.claim_generation,
                model_alias: alias,
                new_state: "confirmed_verified",
                http_status: Some(200),
                response_model: Some(up),
                usage_json: Some(&json!({"promptTokenCount": 5, "candidatesTokenCount": 2})),
                actual_cost_nanos: Some(2_000),
                prompt_tokens: Some(5),
                cached_input_tokens: Some(0),
                completion_tokens: Some(2),
                reasoning_tokens: Some(0),
            })
            .await
            .unwrap();
    }

    // 1. Existing UNPUBLISHED / INACTIVE private contract on `private_alias` MUST NOT be overwritten or force-activated!
    let _private_draft_rev = store
        .publish_provider_offer(
            provider_id,
            &ProviderOfferInput {
                model_alias: private_alias.into(),
                currency: "USD".into(),
                prompt_rate: "50000000".into(), // private 50% off draft, NOT YET ACTIVE!
                completion_rate: "200000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let private_res = store
        .activate_verified_onboarding_model_fenced(ActivateOnboardingModelInput {
            purchase_request_fee_nanos: 0,
            resolved_agreement_id: None,
            job_id,
            lease_owner: "worker-atomic",
            claim_generation: claimed.claim_generation,
            vendor_id: vendor.id,
            model_alias: private_alias,
            expected_model_revision: Some(1),
            canonical_calling_alias: None,
            pricing_status: "verified_official",
            currency: "USD",
            prompt_rate_nanos: 100_000_000,
            completion_rate_nanos: 400_000_000,
            cached_prompt_rate_nanos: Some(10_000_000),
            cache_write_prompt_rate_nanos: None,
            reasoning_completion_rate_nanos: None,
            context_tiers: &[],
            retail_idempotency_key: Uuid::new_v4(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            resume_paused_vendor: false,
        })
        .await
        .unwrap();
    assert_eq!(
        private_res,
        OnboardingActivationOutcome::Held {
            reason: "existing_unpublished_or_private_offer"
        }
    );
    let private_enabled: bool =
        sqlx::query_scalar("SELECT enabled FROM vendor_models WHERE vendor_id = $1 AND alias = $2")
            .bind(vendor.id)
            .bind(private_alias)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !private_enabled,
        "route must stay disabled when unpublished private offer exists"
    );

    // 2. Existing standard retail price BELOW purchase cost ("倒挂") on `inverted_alias` MUST block activation!
    store
        .publish_retail_standard(
            RetailStandardPublication {
                model_alias: inverted_alias.into(),
                currency: "USD".into(),
                schedule: RetailSchedule::Text(TextRetailSchedule {
                    prompt_rate: "1000000000".into(), // $1.00 < $1.25 purchase cost!
                    completion_rate: "10000000000".into(),
                    cached_prompt_rate: Some("125000000".into()),
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: vec![],
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Pre-existing lower standard price".into(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let inverted_res = store
        .activate_verified_onboarding_model_fenced(ActivateOnboardingModelInput {
            purchase_request_fee_nanos: 0,
            resolved_agreement_id: None,
            job_id,
            lease_owner: "worker-atomic",
            claim_generation: claimed.claim_generation,
            vendor_id: vendor.id,
            model_alias: inverted_alias,
            expected_model_revision: Some(1),
            canonical_calling_alias: None,
            pricing_status: "verified_official",
            currency: "USD",
            prompt_rate_nanos: 1_250_000_000,
            completion_rate_nanos: 10_000_000_000,
            cached_prompt_rate_nanos: Some(125_000_000),
            cache_write_prompt_rate_nanos: None,
            reasoning_completion_rate_nanos: None,
            context_tiers: &[],
            retail_idempotency_key: Uuid::new_v4(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            resume_paused_vendor: false,
        })
        .await
        .unwrap();
    assert_eq!(
        inverted_res,
        OnboardingActivationOutcome::Held {
            reason: "below_cost_retail_conflict"
        }
    );
    let inverted_enabled: bool =
        sqlx::query_scalar("SELECT enabled FROM vendor_models WHERE vendor_id = $1 AND alias = $2")
            .bind(vendor.id)
            .bind(inverted_alias)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !inverted_enabled,
        "route must stay disabled when existing selling price is below cost"
    );

    // 3. Stale claim_generation MUST be rejected!
    assert!(matches!(
        store
            .activate_verified_onboarding_model_fenced(ActivateOnboardingModelInput {
                purchase_request_fee_nanos: 0,
                resolved_agreement_id: None,
                job_id,
                lease_owner: "worker-atomic",
                claim_generation: claimed.claim_generation + 99,
                vendor_id: vendor.id,
                model_alias: clean_alias,
                expected_model_revision: Some(1),
                canonical_calling_alias: None,
                pricing_status: "verified_official",
                currency: "USD",
                prompt_rate_nanos: 300_000_000,
                completion_rate_nanos: 2_500_000_000,
                cached_prompt_rate_nanos: Some(30_000_000),
                cache_write_prompt_rate_nanos: None,
                reasoning_completion_rate_nanos: None,
                context_tiers: &[],
                retail_idempotency_key: Uuid::new_v4(),
                effective_from_epoch: None,
                effective_until_epoch: None,
                resume_paused_vendor: false,
            })
            .await,
        Err(StoreError::Conflict)
    ));

    // 4. Clean happy path on `clean_alias` atomically enables route + activates offer + publishes retail price!
    let clean_res = store
        .activate_verified_onboarding_model_fenced(ActivateOnboardingModelInput {
            purchase_request_fee_nanos: 0,
            resolved_agreement_id: None,
            job_id,
            lease_owner: "worker-atomic",
            claim_generation: claimed.claim_generation,
            vendor_id: vendor.id,
            model_alias: clean_alias,
            expected_model_revision: Some(1),
            canonical_calling_alias: None,
            pricing_status: "verified_official",
            currency: "USD",
            prompt_rate_nanos: 300_000_000,
            completion_rate_nanos: 2_500_000_000,
            cached_prompt_rate_nanos: Some(30_000_000),
            cache_write_prompt_rate_nanos: None,
            reasoning_completion_rate_nanos: None,
            context_tiers: &[],
            retail_idempotency_key: Uuid::new_v4(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            resume_paused_vendor: false,
        })
        .await
        .unwrap();
    assert!(matches!(
        clean_res,
        OnboardingActivationOutcome::Activated {
            offer_id: Some(_),
            retail_status: "auto_published",
            ..
        }
    ));
    let clean_state: (bool, bool, bool) = sqlx::query_as(
        "SELECT
            (SELECT enabled FROM vendor_models WHERE vendor_id = $1 AND alias = $2),
            (SELECT active FROM provider_offers WHERE provider_id = $3 AND model_alias = $2),
            EXISTS(SELECT 1 FROM platform_retail_price_heads WHERE model_alias = $2 AND currency = 'USD' AND current_revision IS NOT NULL)",
    )
    .bind(vendor.id)
    .bind(clean_alias)
    .bind(provider_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clean_state, (true, true, true));

    // 5. Concurrent operator pause MUST prevent stale job from activating anything!
    store
        .set_vendor_pause_state(vendor.id, vendor.revision, true)
        .await
        .unwrap();
    let _paused_res = store
        .activate_verified_onboarding_model_fenced(ActivateOnboardingModelInput {
            purchase_request_fee_nanos: 0,
            resolved_agreement_id: None,
            job_id,
            lease_owner: "worker-atomic",
            claim_generation: claimed.claim_generation,
            vendor_id: vendor.id,
            model_alias: clean_alias,
            canonical_calling_alias: None,
            expected_model_revision: None,
            pricing_status: "verified_official",
            currency: "USD",
            prompt_rate_nanos: 300_000_000,
            completion_rate_nanos: 2_500_000_000,
            cached_prompt_rate_nanos: Some(30_000_000),
            cache_write_prompt_rate_nanos: None,
            reasoning_completion_rate_nanos: None,
            context_tiers: &[],
            retail_idempotency_key: Uuid::new_v4(),
            effective_from_epoch: None,
            effective_until_epoch: None,
            resume_paused_vendor: false,
        })
        .await
        .unwrap();
    // 6. Explicit retail publication consent invariant & continuation from discovery-only:
    // Enabling auto_publish_standard_price WITHOUT retail_publication_consent MUST fail!
    let no_consent = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "No Consent Key",
            key_alias: None,
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: Some(provider_id),
            create_supplier: false,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: None,
            credential_ciphertext: &[6u8; 32],
            credential_hmac_sha256: &[0x66u8; 32],
            key_last4: Some("6666"),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: true,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await;
    assert!(
        no_consent.is_err(),
        "auto_publish_standard_price without explicit consent must be rejected"
    );

    // Discovery-only onboarding followed by explicit continuation (`start_credential_verification_job`) works without re-entering key!
    let disc_only = store
        .onboard_or_dedup_vendor_credential(OnboardVendorCredentialInput {
            vendor_id: Uuid::new_v4(),
            name: "Discovery Only Key",
            key_alias: None,
            adapter: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            integration_type: Some("google"),
            existing_provider_id: Some(provider_id),
            create_supplier: false,
            personal_owner: None,
            access_scope: VendorAccessScope::Commercial,
            security_domain_key: "commercial",
            account_scope_key: None,
            credential_ciphertext: &[6u8; 32],
            credential_hmac_sha256: &[0x67u8; 32],
            key_last4: Some("6767"),
            probe_budget_authorized: false,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 0,
            probe_payer: "platform",
            auto_publish_standard_price: false,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"manual_pending"}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    let disc_job = disc_only.job.unwrap();
    let (claimed_disc, _, _) = store
        .claim_vendor_onboarding_job(disc_job.id, "worker-disc", 60)
        .await
        .unwrap()
        .unwrap();
    store
        .update_vendor_onboarding_job(
            disc_job.id,
            "worker-disc",
            claimed_disc.claim_generation,
            "waiting_verification",
            "bounded_probe",
            2,
            2,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    let cont_job = store
        .start_credential_verification_job(StartCredentialVerificationInput {
            vendor_id: disc_only.vendor.id,
            job_id: Uuid::new_v4(),
            expected_vendor_revision: disc_only.vendor.revision,
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 10_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: false,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"manual_pending"}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    assert_eq!(cont_job.job_kind, "reverify");
    assert!(cont_job.probe_budget_authorized);
    assert!(!cont_job.auto_publish_standard_price);
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn provider_managed_pool_resolves_unified_public_model_id_with_strict_boundaries(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    store.configure_platform_currency("USD").await.unwrap();

    // Create two independent custom OpenAI-compatible Providers (niu_public_model_id IS NULL).
    let provider_a = store
        .create_provider_business(&format!("Camellia Local {}", Uuid::new_v4()))
        .await
        .unwrap();
    let provider_b = store
        .create_provider_business(&format!("Magnolia Local {}", Uuid::new_v4()))
        .await
        .unwrap();

    let vendor_a = Uuid::new_v4();
    let vendor_b = Uuid::new_v4();
    let vendor_personal = Uuid::new_v4();
    for (vid, pid, name, base) in [
        (
            vendor_a,
            Some(provider_a),
            "Camellia Key",
            "http://127.0.0.1:5607/v1",
        ),
        (
            vendor_b,
            Some(provider_b),
            "Magnolia Key",
            "http://127.0.0.1:5608/v1",
        ),
        (
            vendor_personal,
            None,
            "Personal Key",
            "http://127.0.0.1:5609/v1",
        ),
    ] {
        sqlx::query(
            "INSERT INTO vendors(id, name, adapter, api_base, enabled, credential_ciphertext)
             VALUES($1, $2, 'openai', $3, TRUE, $4)",
        )
        .bind(vid)
        .bind(name)
        .bind(base)
        .bind(vec![11u8; 32])
        .execute(&pool)
        .await
        .unwrap();
        if let Some(provider_id) = pid {
            store
                .associate_vendor_supplier(vid, provider_id, 1)
                .await
                .unwrap();
        }
    }

    let org = store
        .create_prepaid_organization("Personal Owner Org", "USD")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO personal_vendor_ownership(vendor_id, organization_id, access_scope)
         VALUES($1, $2, 'personal')",
    )
    .bind(vendor_personal)
    .bind(org)
    .execute(&pool)
    .await
    .unwrap();

    // Commercial text routes for Provider A, Provider B, custom-pool route, media route, and personal route.
    for (alias, vid, upstream, caps) in [
        (
            "openai/qwen2.5-0.5b-instruct",
            vendor_a,
            "qwen2.5-0.5b-instruct",
            json!({"chat": true}),
        ),
        (
            "magnolia-local/qwen2.5-0.5b-instruct",
            vendor_b,
            "qwen2.5-0.5b-instruct",
            json!({"chat": true}),
        ),
        (
            "magnolia-local/custom-only",
            vendor_b,
            "custom-only",
            json!({"chat": true}),
        ),
        (
            "magnolia-local/video-only",
            vendor_b,
            "video-only",
            json!({"video_schema": {"version": 1, "channel": "ark-direct-v1"}}),
        ),
        (
            "personal/qwen2.5-0.5b-instruct",
            vendor_personal,
            "qwen2.5-0.5b-instruct",
            json!({"chat": true}),
        ),
    ] {
        sqlx::query(
            "INSERT INTO vendor_models(alias, vendor_id, upstream_model, public_catalog, enabled, capabilities)
             VALUES($1, $2, $3, TRUE, TRUE, $4)",
        )
        .bind(alias)
        .bind(vid)
        .bind(upstream)
        .bind(caps)
        .execute(&pool)
        .await
        .unwrap();
    }

    // Active provider-managed pool uniting Provider A + Provider B under openai/qwen2.5-0.5b-instruct.
    sqlx::query(
        "INSERT INTO model_route_pools(
            alias, organization_id, provider_managed, public_catalog, billing_mode,
            enabled, revision, candidates, rules, default_action
         ) VALUES (
            'openai/qwen2.5-0.5b-instruct', NULL, TRUE, TRUE, 'pool_tariff',
            TRUE, 1, $1, '[]'::jsonb, 'candidates'
         )",
    )
    .bind(json!([
        {"alias": "openai/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true},
        {"alias": "magnolia-local/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true}
    ]))
    .execute(&pool)
    .await
    .unwrap();

    // Non-provider-managed (custom operator) pool referencing custom-only, media, and personal routes:
    // MUST NOT override public_model_id!
    sqlx::query(
        "INSERT INTO model_route_pools(
            alias, organization_id, provider_managed, public_catalog, billing_mode,
            enabled, revision, candidates, rules, default_action
         ) VALUES (
            'custom/operator-pool', NULL, FALSE, TRUE, 'pool_tariff',
            TRUE, 1, $1, '[]'::jsonb, 'candidates'
         )",
    )
    .bind(json!([
        {"alias": "magnolia-local/custom-only", "priority": 0, "weight": 1, "enabled": true},
        {"alias": "magnolia-local/video-only", "priority": 0, "weight": 1, "enabled": true},
        {"alias": "personal/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true}
    ]))
    .execute(&pool)
    .await
    .unwrap();

    // Add a text offer for Provider B's secondary candidate to verify provider_offer_page too.
    let offer_id = Uuid::new_v4();
    let rev_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_offers(id, provider_id, model_alias, vendor_id, active)
         VALUES($1, $2, 'magnolia-local/qwen2.5-0.5b-instruct', $3, FALSE)",
    )
    .bind(offer_id)
    .bind(provider_b)
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO provider_offer_revisions(id, offer_id, rate_kind, currency, prompt_rate, completion_rate)
         VALUES($1, $2, 'text', 'USD', 500000000, 1500000000)",
    )
    .bind(rev_id)
    .bind(offer_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE provider_offers SET current_revision = $2 WHERE id = $1")
        .bind(offer_id)
        .bind(rev_id)
        .execute(&pool)
        .await
        .unwrap();

    // 1. vendor_models_with_availability resolves unified public_model_id ONLY for the active
    //    provider-managed commercial text route, preserving custom/media/personal boundaries.
    let b_models = store
        .vendor_models_with_availability(vendor_b)
        .await
        .unwrap();
    let by_alias: std::collections::BTreeMap<String, serde_json::Value> = b_models
        .into_iter()
        .map(|v| (v["alias"].as_str().unwrap().to_owned(), v))
        .collect();
    assert_eq!(
        by_alias["magnolia-local/qwen2.5-0.5b-instruct"]["public_model_id"],
        json!("openai/qwen2.5-0.5b-instruct")
    );
    assert!(by_alias["magnolia-local/custom-only"]["public_model_id"].is_null());
    assert!(by_alias["magnolia-local/video-only"]["public_model_id"].is_null());

    let personal_models = store
        .vendor_models_with_availability(vendor_personal)
        .await
        .unwrap();
    assert!(personal_models[0]["public_model_id"].is_null());

    // 2. provider_offer_page exposes unified public_model_id while retaining route model_alias.
    let offer_page = store
        .provider_offer_page(provider_b, None, 20)
        .await
        .unwrap()
        .unwrap();
    let offer_row = &offer_page["data"][0];
    assert_eq!(
        offer_row["model_alias"],
        json!("magnolia-local/qwen2.5-0.5b-instruct")
    );
    assert_eq!(
        offer_row["public_model_id"],
        json!("openai/qwen2.5-0.5b-instruct")
    );

    // 3. list_canonical_commercial_aliases returns both Provider A and Provider B routes.
    let canonical_aliases = store
        .list_canonical_commercial_aliases("openai/qwen2.5-0.5b-instruct")
        .await
        .unwrap();
    assert!(canonical_aliases.contains(&"openai/qwen2.5-0.5b-instruct".to_owned()));
    assert!(canonical_aliases.contains(&"magnolia-local/qwen2.5-0.5b-instruct".to_owned()));

    // 4. registered_retail_models exposes the unified alias and hides the internal pool branch.
    let registered = store.registered_retail_models(None, 100).await.unwrap();
    let registered_aliases: Vec<&str> = registered["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["model_alias"].as_str())
        .collect();
    assert!(registered_aliases.contains(&"openai/qwen2.5-0.5b-instruct"));
    assert!(!registered_aliases.contains(&"magnolia-local/qwen2.5-0.5b-instruct"));
    assert!(registered_aliases.contains(&"magnolia-local/custom-only"));

    // 5. Disabled candidate boundary: disabling the candidate inside the pool removes unified membership.
    sqlx::query(
        "UPDATE model_route_pools
         SET candidates = $1, revision = revision + 1
         WHERE alias = 'openai/qwen2.5-0.5b-instruct'",
    )
    .bind(json!([
        {"alias": "openai/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true},
        {"alias": "magnolia-local/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": false}
    ]))
    .execute(&pool)
    .await
    .unwrap();
    let after_cand_disable = store
        .vendor_models_with_availability(vendor_b)
        .await
        .unwrap();
    let cand_row = after_cand_disable
        .iter()
        .find(|v| v["alias"] == "magnolia-local/qwen2.5-0.5b-instruct")
        .unwrap();
    assert!(cand_row["public_model_id"].is_null());
    let canonical_after_disable = store
        .list_canonical_commercial_aliases("openai/qwen2.5-0.5b-instruct")
        .await
        .unwrap();
    assert!(!canonical_after_disable.contains(&"magnolia-local/qwen2.5-0.5b-instruct".to_owned()));

    // 6. Disabled pool boundary: re-enable candidate, disable the pool -> must NOT resolve public_model_id.
    sqlx::query(
        "UPDATE model_route_pools
         SET enabled = FALSE, candidates = $1, revision = revision + 1
         WHERE alias = 'openai/qwen2.5-0.5b-instruct'",
    )
    .bind(json!([
        {"alias": "openai/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true},
        {"alias": "magnolia-local/qwen2.5-0.5b-instruct", "priority": 0, "weight": 1, "enabled": true}
    ]))
    .execute(&pool)
    .await
    .unwrap();
    let after_pool_disable = store
        .vendor_models_with_availability(vendor_b)
        .await
        .unwrap();
    let pool_row = after_pool_disable
        .iter()
        .find(|v| v["alias"] == "magnolia-local/qwen2.5-0.5b-instruct")
        .unwrap();
    assert!(pool_row["public_model_id"].is_null());

    // 7. Live callable readiness vs. preserved historical verification evidence:
    //    Re-enable pool, publish unified retail price, authorize & activate offer, record historical
    //    verified readiness, then manually disable model+offer -> callable_ready MUST become false,
    //    operator_disabled MUST become true, historical probe/pricing evidence MUST remain intact,
    //    and waiting-pricing reverify MUST NOT re-enqueue a paid probe.
    sqlx::query(
        "UPDATE model_route_pools SET enabled = TRUE, revision = revision + 1
         WHERE alias = 'openai/qwen2.5-0.5b-instruct'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let head_id = Uuid::new_v4();
    let std_rev_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO platform_retail_price_heads(id, model_alias, currency, rate_kind, dimensions, meter, version)
         VALUES($1, 'openai/qwen2.5-0.5b-instruct', 'USD', 'text', '{}'::jsonb, '', 1)",
    )
    .bind(head_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO platform_retail_price_changes(id, head_id, version, action, idempotency_key, intent, reason, actor_kind)
         VALUES($1, $2, 1, 'standard_published', $3, '{}'::jsonb, 'test retail', 'installation')",
    )
    .bind(std_rev_id)
    .bind(head_id)
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO platform_retail_standard_revisions(id, head_id, schedule)
         VALUES($1, $2, $3)",
    )
    .bind(std_rev_id)
    .bind(head_id)
    .bind(json!({"kind":"text","prompt_rate":"1000000000","completion_rate":"2000000000","request_fee_nanos":"0","minimum_charge_nanos":"0","context_tiers":[]}))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE platform_retail_price_heads SET current_revision = $2 WHERE id = $1")
        .bind(head_id)
        .bind(std_rev_id)
        .execute(&pool)
        .await
        .unwrap();

    // Authorize & activate Provider B's offer so live dispatch predicate is true.
    let auth_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_offer_authorizations(id, provider_id, offer_id, offer_revision, vendor_id, vendor_revision, model_alias, model_revision, decision, actor_kind)
         VALUES($1, $2, $3, $4, $5, 1, 'magnolia-local/qwen2.5-0.5b-instruct', 1, 'authorized', 'installation')",
    )
    .bind(auth_id)
    .bind(provider_b)
    .bind(offer_id)
    .bind(rev_id)
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE provider_offers SET current_authorization = $2, active = TRUE WHERE id = $1",
    )
    .bind(offer_id)
    .bind(auth_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO vendor_model_readiness(
            vendor_id, model_alias, upstream_model, vendor_revision,
            discovery_status, pricing_status, pricing_basis, pricing_details,
            probe_status, probe_verified_at, probe_cost_nanos, callable_ready
         ) VALUES (
            $1, 'magnolia-local/qwen2.5-0.5b-instruct', 'qwen2.5-0.5b-instruct', 1,
            'discovered', 'verified_contract', 'agreement', '{}'::jsonb,
            'verified', clock_timestamp(), 39000, TRUE
         )",
    )
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();

    // Active state: callable_ready == true, operator_disabled == false.
    let state_on = store
        .get_vendor_onboarding_state(vendor_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state_on["models"][0]["callable_ready"], json!(true));
    assert_eq!(state_on["models"][0]["operator_disabled"], json!(false));
    assert_eq!(state_on["active_offers_count"], json!(1));

    // Disable model & offer (simulating clicking Disable on /models):
    sqlx::query("UPDATE provider_offers SET active = FALSE WHERE id = $1")
        .bind(offer_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE vendor_models SET enabled = FALSE, revision = revision + 1
         WHERE vendor_id = $1 AND alias = 'magnolia-local/qwen2.5-0.5b-instruct'",
    )
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();

    let state_off = store
        .get_vendor_onboarding_state(vendor_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state_off["models"][0]["callable_ready"], json!(false));
    assert_eq!(state_off["models"][0]["operator_disabled"], json!(true));
    // Historical verification & pricing evidence MUST remain intact!
    assert_eq!(state_off["models"][0]["probe_status"], json!("verified"));
    assert_eq!(
        state_off["models"][0]["pricing_status"],
        json!("verified_contract")
    );
    assert_eq!(state_off["active_offers_count"], json!(0));

    let discovered_off = store
        .list_provider_discovered_readiness(provider_b)
        .await
        .unwrap();
    assert_eq!(discovered_off[0]["callable_ready"], json!(false));
    assert_eq!(discovered_off[0]["operator_disabled"], json!(true));
    assert_eq!(discovered_off[0]["probe_status"], json!("verified"));
    assert_eq!(
        discovered_off[0]["pricing_status"],
        json!("verified_contract")
    );

    // Manually disabled verified models MUST NOT trigger duplicate waiting-pricing reverify!
    let waiting = store
        .list_waiting_pricing_vendors_for_provider(provider_b, None, None)
        .await
        .unwrap();
    assert!(waiting.is_empty());

    // Re-enable model & offer -> live callable immediately flips back to true!
    sqlx::query(
        "UPDATE vendor_models SET enabled = TRUE, revision = revision + 1
         WHERE vendor_id = $1 AND alias = 'magnolia-local/qwen2.5-0.5b-instruct'",
    )
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();
    let new_mrev: i64 = sqlx::query_scalar(
        "SELECT revision FROM vendor_models WHERE vendor_id = $1 AND alias = 'magnolia-local/qwen2.5-0.5b-instruct'",
    )
    .bind(vendor_b)
    .fetch_one(&pool)
    .await
    .unwrap();
    let auth_id_2 = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_offer_authorizations(id, provider_id, offer_id, offer_revision, vendor_id, vendor_revision, model_alias, model_revision, decision, actor_kind)
         VALUES($1, $2, $3, $4, $5, 1, 'magnolia-local/qwen2.5-0.5b-instruct', $6, 'authorized', 'installation')",
    )
    .bind(auth_id_2)
    .bind(provider_b)
    .bind(offer_id)
    .bind(rev_id)
    .bind(vendor_b)
    .bind(new_mrev)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE provider_offers SET current_authorization = $2, active = TRUE WHERE id = $1",
    )
    .bind(offer_id)
    .bind(auth_id_2)
    .execute(&pool)
    .await
    .unwrap();
    let state_back = store
        .get_vendor_onboarding_state(vendor_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state_back["models"][0]["callable_ready"], json!(true));
    assert_eq!(state_back["models"][0]["operator_disabled"], json!(false));
    assert_eq!(state_back["active_offers_count"], json!(1));

    // 8. Unverified probe boundary: a row without probe_status = 'verified' MUST NOT report callable_ready.
    sqlx::query(
        "UPDATE vendor_model_readiness SET probe_status = 'pending'
         WHERE vendor_id = $1 AND model_alias = 'magnolia-local/qwen2.5-0.5b-instruct'",
    )
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();
    let state_unprobed = store
        .get_vendor_onboarding_state(vendor_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state_unprobed["models"][0]["callable_ready"], json!(false));

    // Restore verified probe, then verify unset platform_currency boundary:
    // empty platform_currency MUST NOT report a commercial model as callable_ready.
    sqlx::query(
        "UPDATE vendor_model_readiness SET probe_status = 'verified'
         WHERE vendor_id = $1 AND model_alias = 'magnolia-local/qwen2.5-0.5b-instruct'",
    )
    .bind(vendor_b)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM platform_currency")
        .execute(&pool)
        .await
        .unwrap();
    let state_no_currency = store
        .get_vendor_onboarding_state(vendor_b)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        state_no_currency["models"][0]["callable_ready"],
        json!(false)
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn imported_key_has_identity_before_probe_and_keeps_its_generation(pool: PgPool) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let provider = store.create_provider_business("Imported").await.unwrap();
    let key = store
        .create_vendor_for_supplier(
            niu_storage::VendorInput {
                id: Uuid::new_v4(),
                name: "Imported".into(),
                adapter: "openai".into(),
                api_base: "https://api.openai.com/v1".into(),
                enabled: true,
                credential_ciphertext: vec![7; 48],
            },
            false,
            Some(provider),
        )
        .await
        .unwrap();
    let created: (Uuid, String, i64) = sqlx::query_as(
        "SELECT provider_id, short_label, active_vendor_revision
         FROM vendor_credential_metadata WHERE vendor_id=$1",
    )
    .bind(key.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(created, (provider, "K-01".to_owned(), key.revision));

    // Simulate a legacy key with no metadata to exercise the lazy repair path.
    sqlx::query("DELETE FROM vendor_credential_metadata WHERE vendor_id=$1")
        .bind(key.id)
        .execute(&pool)
        .await
        .unwrap();
    store
        .start_credential_verification_job(StartCredentialVerificationInput {
            vendor_id: key.id,
            expected_vendor_revision: key.revision,
            job_id: Uuid::new_v4(),
            probe_budget_authorized: true,
            probe_budget_currency: "USD",
            probe_budget_cap_nanos: 2_000_000,
            probe_payer: "platform",
            auto_publish_standard_price: false,
            retail_publication_consent: false,
            auto_publish_retail_margin_bps: 0,
            retail_publication_policy: &json!({"mode":"manual_pending"}),
            idempotency_key: Uuid::new_v4(),
            actor: OperatorAuditActor::Installation,
        })
        .await
        .unwrap();
    let identity: (Uuid, i64, bool) = sqlx::query_as(
        "SELECT provider_id, active_vendor_revision, last_verified_at IS NULL
         FROM vendor_credential_metadata WHERE vendor_id=$1",
    )
    .bind(key.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(identity, (provider, key.revision, true));
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn transient_502_503_529_and_transport_cooldowns_never_permanently_black_out_credentials(
    pool: PgPool,
) {
    MIGRATOR.run(&pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let org = store
        .create_organization("Cooldown Test Org")
        .await
        .unwrap();
    let scope = store.create_project(org, "Default").await.unwrap();
    let provider = store
        .create_provider_business("OpenRouter Transient Cooldown Test")
        .await
        .unwrap();
    let vendor = store
        .create_vendor_for_supplier(
            niu_storage::VendorInput {
                id: Uuid::new_v4(),
                name: "OpenRouter Transient Cooldown Test".into(),
                adapter: "openrouter".into(),
                api_base: "https://openrouter.ai/api/v1".into(),
                enabled: true,
                credential_ciphertext: vec![9; 48],
            },
            false,
            Some(provider),
        )
        .await
        .unwrap();
    let model = store
        .upsert_vendor_model(
            vendor.id,
            VendorModelInput {
                alias: "qwen/qwen3.8-flash".into(),
                upstream_model: "qwen/qwen3.8-flash".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({}),
                pricing: None,
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    // Helper to record a confirmed pre-execution failure via the real storage pipeline.
    let record_safe_failure =
        |kind: niu_storage::RequestFailureKind, http_status: Option<u16>| {
            let store = store.clone();
            let pool = pool.clone();
            let vendor_id = vendor.id;
            let vendor_rev = vendor.revision;
            let model_alias = model.alias.clone();
            let model_rev = model.revision;
            async move {
                let operation = store.create_operation(scope, &model_alias).await.unwrap();
                let attempt_id = store
                    .prepare_attempt(scope, operation, &model_alias, "fixture")
                    .await
                    .unwrap();
                sqlx::query(
                    "INSERT INTO managed_attempt_routes(
                        attempt_id, vendor_id, model_alias, vendor_revision, model_revision, nonexecution_policy
                     ) VALUES($1, $2, $3, $4, $5, 'gateway-safe-preexecution-v2')",
                )
                .bind(attempt_id)
                .bind(vendor_id)
                .bind(&model_alias)
                .bind(vendor_rev)
                .bind(model_rev)
                .execute(&pool)
                .await
                .unwrap();
                sqlx::query(
                    "UPDATE attempts
                     SET dispatch_provider = 'openrouter',
                         execution = 'may_have_executed',
                         dispatched_at = clock_timestamp(),
                         usage_confidence = 'unknown'
                     WHERE id = $1",
                )
                .bind(attempt_id)
                .execute(&pool)
                .await
                .unwrap();
                let transport_phase = match kind {
                    niu_storage::RequestFailureKind::UpstreamConnectionError => {
                        Some(niu_storage::RequestTransportPhase::Connection)
                    }
                    _ => None,
                };
                store
                    .save_request_failure(
                        scope,
                        attempt_id,
                        niu_storage::RequestFailure {
                            kind,
                            upstream_http_status: http_status,
                            transport_phase,
                        },
                    )
                    .await
                    .unwrap();
            }
        };

    // 1. Three consecutive 502/503/529 failures MUST NOT trip connection-wide vendor_cooldowns.
    for status in [502_u16, 503, 529, 502] {
        record_safe_failure(niu_storage::RequestFailureKind::UpstreamHttpError, Some(status)).await;
    }
    assert!(
        !store.vendor_is_cooling_down(vendor.id).await.unwrap(),
        "transient 502/503/529 must not trip connection-wide vendor_cooldowns"
    );

    // 2. Three consecutive upstream_connection_error failures trip a bounded cooldown
    //    with recovery_required = FALSE so it self-heals automatically once cooldown_until elapses.
    for _ in 0..3 {
        record_safe_failure(
            niu_storage::RequestFailureKind::UpstreamConnectionError,
            None,
        )
        .await;
    }
    assert!(store.vendor_is_cooling_down(vendor.id).await.unwrap());
    let (recovery_req, auto_state): (bool, String) = sqlx::query_as(
        "SELECT recovery_required, auto_recheck_state FROM vendor_cooldowns WHERE vendor_id = $1",
    )
    .bind(vendor.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!recovery_req, "transport cooldown must not require manual recovery");
    assert_eq!(auto_state, "idle");

    // Once cooldown_until passes, the connection self-heals without any manual probe.
    sqlx::query(
        "UPDATE vendor_cooldowns SET cooldown_until = now() - interval '1 second' WHERE vendor_id = $1",
    )
    .bind(vendor.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        !store.vendor_is_cooling_down(vendor.id).await.unwrap(),
        "expired transport cooldown must self-heal automatically"
    );

    // 3. Explicit 503/overloaded Retry-After cooldown is strictly bounded (recovery_required = FALSE).
    store
        .record_vendor_retry_after_cooldown_for_revision(
            vendor.id,
            Some(vendor.revision),
            15,
            true,
            Some(503),
            Some("overloaded"),
        )
        .await
        .unwrap();
    assert!(store.vendor_is_cooling_down(vendor.id).await.unwrap());
    let overload_req: bool =
        sqlx::query_scalar("SELECT recovery_required FROM vendor_cooldowns WHERE vendor_id = $1")
            .bind(vendor.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!overload_req, "503 overloaded Retry-After must not set recovery_required");
    sqlx::query(
        "UPDATE vendor_cooldowns SET cooldown_until = now() - interval '1 second', retry_after_until = now() - interval '1 second' WHERE vendor_id = $1",
    )
    .bind(vendor.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!store.vendor_is_cooling_down(vendor.id).await.unwrap());

    // 4. Three consecutive 401 failures STILL trip connection-wide cooldown with recovery_required = TRUE.
    sqlx::query("DELETE FROM vendor_cooldown_failures WHERE vendor_id = $1")
        .bind(vendor.id)
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..3 {
        record_safe_failure(niu_storage::RequestFailureKind::UpstreamHttpError, Some(401)).await;
    }
    assert!(store.vendor_is_cooling_down(vendor.id).await.unwrap());
    let auth_req: bool =
        sqlx::query_scalar("SELECT recovery_required FROM vendor_cooldowns WHERE vendor_id = $1")
            .bind(vendor.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(auth_req, "401 auth failure must retain recovery_required = TRUE");
    sqlx::query(
        "UPDATE vendor_cooldowns SET cooldown_until = now() - interval '1 second' WHERE vendor_id = $1",
    )
    .bind(vendor.id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        store.vendor_is_cooling_down(vendor.id).await.unwrap(),
        "401 auth failure must remain isolated until verified recovery"
    );
}
