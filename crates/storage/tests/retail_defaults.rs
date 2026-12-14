//! Refs #102: published platform prices do not require workspace enrollment.
use niu_metered_cost::{Dimensions, Quantity, Rounding};
use niu_storage::{
    CustomerPricingItemInput, MIGRATOR, MediaRetailSchedule, OperatorAuditActor,
    RetailMediaEnrollmentPublication, RetailPromotionPublication, RetailSchedule,
    RetailStandardPublication, RetailTextEnrollmentPublication, Store, StoreError,
    TextRetailSchedule,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture(pool: &PgPool) -> Store {
    MIGRATOR.run(pool).await.unwrap();
    let store = Store::from_pool(pool.clone());
    let vendor = Uuid::new_v4();
    sqlx::query("INSERT INTO vendors(id,name,adapter,api_base,credential_ciphertext) VALUES($1,'Default price fixture','openai','https://example.invalid/v1',$2)")
        .bind(vendor).bind(vec![1u8;48]).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO vendor_models(alias,vendor_id,upstream_model,capabilities) VALUES('default-price',$1,'fixture',$2)")
        .bind(vendor).bind(json!({})).execute(pool).await.unwrap();
    store
}

async fn publish(store: &Store, currency: &str, version: &str, schedule: RetailSchedule) -> Value {
    store
        .publish_retail_standard(
            RetailStandardPublication {
                model_alias: "default-price".into(),
                currency: currency.into(),
                schedule,
                expected_version: version.into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Default pricing regression".into(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
}
fn text(rate: &str) -> RetailSchedule {
    RetailSchedule::Text(TextRetailSchedule {
        prompt_rate: rate.into(),
        completion_rate: rate.into(),
        cached_prompt_rate: None,
        cache_write_prompt_rate: None,
        reasoning_completion_rate: None,
        minimum_charge_nanos: "0".into(),
        request_fee_nanos: "0".into(),
        context_tiers: vec![],
    })
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn standard_price_can_be_published_without_a_note_and_retried(pool: PgPool) {
    let store = fixture(&pool).await;
    let key = Uuid::new_v4();
    let input = RetailStandardPublication {
        model_alias: "default-price".into(),
        currency: "USD".into(),
        schedule: text("1000000000"),
        expected_version: "0".into(),
        idempotency_key: key,
        reason: String::new(),
    };
    let mut body = serde_json::to_value(&input).unwrap();
    body.as_object_mut().unwrap().remove("reason");
    let omitted: RetailStandardPublication = serde_json::from_value(body).unwrap();
    assert_eq!(omitted.reason, "");
    let first = store
        .publish_retail_standard(omitted, OperatorAuditActor::Installation)
        .await
        .unwrap();
    let retry = store
        .publish_retail_standard(input, OperatorAuditActor::Installation)
        .await
        .unwrap();
    assert_eq!(first, retry);
    let (action, note, count): (String, String, i64) = sqlx::query_as("SELECT action,reason,(SELECT count(*) FROM platform_retail_price_changes WHERE idempotency_key=$1) FROM platform_retail_price_changes WHERE idempotency_key=$1")
        .bind(key).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (action.as_str(), note.as_str(), count),
        ("standard_published", "", 1)
    );
    let promotion = RetailPromotionPublication {
        baseline_revision: Uuid::new_v4(),
        customer_organization_id: None,
        schedule: text("1000000000"),
        effective_from: "1".into(),
        effective_until: "2".into(),
        expected_version: "1".into(),
        idempotency_key: Uuid::new_v4(),
        reason: String::new(),
    };
    assert!(matches!(
        store
            .publish_retail_promotion(Uuid::new_v4(), promotion, OperatorAuditActor::Installation)
            .await,
        Err(StoreError::InvalidPrice)
    ));
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn platform_text_defaults_apply_without_enrollment_and_pin_existing_operations(pool: PgPool) {
    let store = fixture(&pool).await;
    let scope = store.default_workspace().await.unwrap();
    publish(&store, "CNY", "0", text("99000000000")).await;
    store.configure_platform_currency("USD").await.unwrap();
    assert!(store.customer_model_prices(scope).await.unwrap().is_empty());
    let price = publish(&store, "USD", "0", text("1000000000")).await;
    let prices = store.customer_model_prices(scope).await.unwrap();
    assert_eq!(prices["default-price"]["currency"], "USD");
    assert_eq!(prices["default-price"]["prompt_rate"], "1000000000");
    let configuration = store
        .retail_text_enrollment(scope, "default-price")
        .await
        .unwrap();
    assert_eq!(configuration["price_id"], price["price_id"]);
    assert_eq!(configuration["version"], "0");
    assert_eq!(configuration["pricing_source"], "platform");
    let operation = store
        .create_operation(scope, "default-price")
        .await
        .unwrap();
    let first = store
        .prepare_attempt(scope, operation, "default-price", "test")
        .await
        .unwrap();
    store
        .bind_customer_tariff(scope, first, "default-price")
        .await
        .unwrap();
    publish(&store, "USD", "1", text("2000000000")).await;
    let retry = store
        .prepare_attempt(scope, operation, "default-price", "test")
        .await
        .unwrap();
    store
        .bind_customer_tariff(scope, retry, "default-price")
        .await
        .unwrap();
    let pinned: Vec<String> = sqlx::query_scalar("SELECT r.prompt_rate::text FROM customer_attempt_tariffs a JOIN customer_tariff_revisions r ON r.id=a.revision_id WHERE a.attempt_id=ANY($1)")
        .bind(vec![first,retry]).fetch_all(&pool).await.unwrap();
    assert_eq!(pinned, vec!["1000000000", "1000000000"]);
    assert_eq!(
        store.customer_model_prices(scope).await.unwrap()["default-price"]["prompt_rate"],
        "2000000000"
    );
    let legacy = niu_storage::ProviderOfferInput {
        model_alias: "default-price".into(),
        currency: "USD".into(),
        prompt_rate: "3000000000".into(),
        completion_rate: "3000000000".into(),
        expected_revision: None,
    };
    assert!(matches!(
        store.publish_customer_tariff(scope, &legacy).await,
        Err(niu_storage::StoreError::Conflict)
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM retail_text_enrollments")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    // A deliberate compatibility selection still wins over the new default.
    store
        .publish_retail_text_enrollment(
            scope,
            &RetailTextEnrollmentPublication {
                model_alias: "default-price".into(),
                price_id: None,
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Keep explicit legacy contract".into(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert!(store.customer_model_prices(scope).await.unwrap().is_empty());
    assert!(
        store
            .retail_text_enrollment(scope, "default-price")
            .await
            .unwrap()["effective_price"]
            .is_null()
    );
    store.publish_customer_tariff(scope, &legacy).await.unwrap();
    assert_eq!(
        store.customer_model_prices(scope).await.unwrap()["default-price"]["prompt_rate"],
        "3000000000"
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn platform_media_defaults_require_exact_dimensions_and_preserve_explicit_legacy(
    pool: PgPool,
) {
    let store = fixture(&pool).await;
    let scope = store.default_workspace().await.unwrap();
    let dimensions = Dimensions {
        model: "default-price".into(),
        channel: "fixture".into(),
        resolution: "720p".into(),
        reference_video: false,
    };
    let schedule = RetailSchedule::Media(MediaRetailSchedule {
        dimensions: dimensions.clone(),
        meter: "video_tokens".into(),
        decimal_places: 9,
        amount_units: "100".into(),
        per_quantity: Quantity::integer(1),
        minimum_quantity: Quantity::integer(0),
        rounding: Rounding::Up,
    });
    publish(&store, "CNY", "0", schedule.clone()).await;
    store.configure_platform_currency("USD").await.unwrap();
    assert!(
        store
            .retail_media_enrollment_preview(scope, &dimensions, "video_tokens")
            .await
            .unwrap()
            .is_none()
    );
    let price = publish(&store, "USD", "0", schedule).await;
    let selected = store
        .retail_media_enrollment_preview(scope, &dimensions, "video_tokens")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(json!(selected.price_id), price["price_id"]);
    assert_eq!(selected.currency, "USD");
    let configuration = store
        .retail_media_enrollment(scope, &dimensions, "video_tokens")
        .await
        .unwrap();
    assert_eq!(configuration["price_id"], price["price_id"]);
    assert_eq!(configuration["version"], "0");
    let other = Dimensions {
        resolution: "1080p".into(),
        ..dimensions.clone()
    };
    assert!(
        store
            .retail_media_enrollment_preview(scope, &other, "video_tokens")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .retail_media_enrollment_preview(scope, &dimensions, "seconds")
            .await
            .unwrap()
            .is_none()
    );
    store
        .publish_retail_media_enrollment(
            scope,
            &RetailMediaEnrollmentPublication {
                dimensions: dimensions.clone(),
                meter: "video_tokens".into(),
                price_id: None,
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Keep explicit legacy contract".into(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    assert!(
        store
            .retail_media_enrollment_preview(scope, &dimensions, "video_tokens")
            .await
            .unwrap()
            .is_none()
    );
}

// Refs #102: price preparation consumes validated configuration, not live supply.
#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn retail_media_choices_validate_schema_and_hide_internal_configuration(pool: PgPool) {
    let store = fixture(&pool).await;
    let mut schema = json!({
        "version": 1,
        "revision": "ark-output-v1",
        "model_alias": "seedance-2.0",
        "upstream_model": "doubao-seedance-2-0",
        "channel": "ark-direct-v1",
        "maximum_body_bytes": 16384,
        "maximum_content_items": 8,
        "inputs": {
            "text": {
                "maximum_items": 2,
                "maximum_bytes": 1024,
                "https": false,
                "data_mime_types": [],
                "roles": [],
                "role_required": false
            },
            "image_url": {
                "maximum_items": 4,
                "maximum_bytes": 512,
                "https": true,
                "data_mime_types": ["image/png"],
                "roles": ["first_frame", "reference_image"],
                "role_required": false
            },
            "video_url": {
                "maximum_items": 2,
                "maximum_bytes": 512,
                "https": true,
                "data_mime_types": [],
                "roles": ["reference_video"],
                "role_required": false
            },
            "audio_url": {
                "maximum_items": 2,
                "maximum_bytes": 512,
                "https": true,
                "data_mime_types": [],
                "roles": ["reference_audio"],
                "role_required": false
            }
        },
        "controls": {
            "resolution": {"kind": "choice", "values": ["720p"], "default": "720p"},
            "ratio": {"kind": "choice", "values": ["16:9"], "default": "16:9"},
            "duration": {"kind": "integer", "minimum": 1, "maximum": 10, "default": 5},
            "frames_per_second": {"kind": "integer", "minimum": 24, "maximum": 60, "default": 24}
        },
        "required_controls": [],
        "exclusive_controls": [],
        "callbacks_qualified": false,
        "output": {
            "specifications": [{"resolution": "720p", "ratio": "16:9", "width": 1280, "height": 720}],
            "estimator": "SeedancePixelsV1",
            "estimator_revision": "pixels-v1"
        }
    });
    schema["model_alias"] = json!("default-price");
    schema["upstream_model"] = json!("fixture");
    sqlx::query("UPDATE vendor_models SET capabilities=$1 WHERE alias='default-price'")
        .bind(json!({"video_schema":schema}))
        .execute(&pool)
        .await
        .unwrap();
    let page = store.registered_retail_models(None, 100).await.unwrap();
    assert_eq!(
        page["data"],
        json!([{ "model_alias":"default-price", "text":false, "media":{
            "channel":"ark-direct-v1", "resolutions":["720p"], "reference_video":true, "meter":"video_tokens"
        }}])
    );
    assert!(!page.to_string().contains("upstream_model"));
    assert!(!page.to_string().contains("maximum_body_bytes"));
    schema["upstream_model"] = json!("stale-mapping");
    sqlx::query("UPDATE vendor_models SET capabilities=$1 WHERE alias='default-price'")
        .bind(json!({"video_schema":schema}))
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.registered_retail_models(None, 100).await.unwrap()["data"][0]["media"].is_null());
    sqlx::query("UPDATE vendor_models SET capabilities=$1 WHERE alias='default-price'")
        .bind(json!({"video_schema":{"version":99}}))
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.registered_retail_models(None, 100).await.unwrap()["data"][0]["media"].is_null());
    sqlx::query("UPDATE vendor_models SET capabilities='{}', upstream_model='doubao-seedance-2-0' WHERE alias='default-price'")
        .execute(&pool)
        .await
        .unwrap();
    let choice = &store.registered_retail_models(None, 100).await.unwrap()["data"][0];
    assert!(choice["media"].is_null());
    assert_eq!(choice["text"], false);
    assert!(
        store
            .registered_retail_models(Some("missing-cursor"), 100)
            .await
            .is_err()
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn customer_account_and_pricing_endpoints_apply_replace_and_reset_atomically(pool: PgPool) {
    let store = fixture(&pool).await;
    store.configure_platform_currency("USD").await.unwrap();
    let scope = store.default_workspace().await.unwrap();
    let org_id = scope.organization_id;

    // Single-customer account lookup returns the organization summary; missing org returns None.
    let missing = store
        .platform_customer_account(Uuid::new_v4())
        .await
        .unwrap();
    assert!(missing.is_none());
    let summary = store
        .platform_customer_account(org_id)
        .await
        .unwrap()
        .expect("customer exists");
    assert_eq!(summary["organization_id"], json!(org_id));
    assert!(summary["workspace_count"].as_u64().unwrap() >= 1);
    assert!(summary["workspaces"].is_array());
    assert!(summary["members"].is_array());
    assert!(summary["recent_transactions"].is_array());
    assert_eq!(summary["custom_price_count"], json!(0));

    // Publish a standard price of $2.00 / $2.00 per 1M tokens.
    let published = publish(&store, "USD", "0", text("2000000000")).await;
    let price_id: Uuid = serde_json::from_value(published["price_id"].clone()).unwrap();

    // Initially no customer-specific discount.
    let initial = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(initial["items"].as_array().unwrap().len(), 1);
    assert!(initial["items"][0]["active_promotion"].is_null());

    // AU1 .123: Reject setting a customer discount without an explicit validity bound
    // (never silently default to 5 years).
    assert!(matches!(
        store
            .set_platform_customer_pricing(
                org_id,
                vec![CustomerPricingItemInput {
                    price_id,
                    schedule: Some(text("1700000000")),
                    valid_seconds: None,
                    effective_from: None,
                    effective_until: None,
                    expected_version: None,
                    cancel_promotion_id: None,
                    require_scheduled: false,
                    replace_agreement_id: None,
                    reason: Some("Missing duration".into()),
                }],
                OperatorAuditActor::Installation,
            )
            .await,
        Err(StoreError::InvalidPrice)
    ));

    // Set explicit customer price ($1.70 / $1.70) atomically.
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1700000000")),
                valid_seconds: Some(86_400 * 365),
                effective_from: None,
                effective_until: None,
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: Some("VIP 85%".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_first = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    let first_promo = &after_first["items"][0]["active_promotion"];
    assert_eq!(first_promo["schedule"]["prompt_rate"], "1700000000");
    assert_eq!(first_promo["state"], "within_period");
    let first_promo_id: Uuid = first_promo["revision"].as_str().unwrap().parse().unwrap();
    let first_version: i64 = after_first["items"][0]["version"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // AU1 .124: Reject stale expected_version on update or reset.
    assert!(matches!(
        store
            .reset_platform_customer_model_pricing(
                org_id,
                price_id,
                Some(first_version - 1),
                None,
                false,
                OperatorAuditActor::Installation,
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // BA1 .136: Reject cancelling an ALREADY-ACTIVE promotion when `require_scheduled = true`!
    assert!(matches!(
        store
            .reset_platform_customer_model_pricing(
                org_id,
                price_id,
                Some(first_version),
                Some(first_promo_id),
                true,
                OperatorAuditActor::Installation,
            )
            .await,
        Err(StoreError::Conflict)
    ));

    // Effective customer price reflects the customer schedule immediately.
    let customer_prices = store.customer_model_prices(scope).await.unwrap();
    assert_eq!(
        customer_prices["default-price"]["prompt_rate"],
        "1700000000"
    );

    // Replace with $1.50 / $1.50 atomically using exact `effective_until` & `expected_version`.
    let exact_until = 4_102_444_799i64;
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1500000000")),
                valid_seconds: None,
                effective_from: None,
                effective_until: Some(exact_until),
                expected_version: Some(first_version),
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: None,
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_second = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_second["items"][0]["active_promotion"]["schedule"]["prompt_rate"],
        "1500000000"
    );
    assert_eq!(
        after_second["items"][0]["active_promotion"]["effective_until"],
        exact_until.to_string()
    );
    let second_version: i64 = after_second["items"][0]["version"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // Reject schedules above standard price.
    assert!(matches!(
        store
            .set_platform_customer_pricing(
                org_id,
                vec![CustomerPricingItemInput {
                    price_id,
                    schedule: Some(text("2500000000")),
                    valid_seconds: Some(86_400),
                    effective_from: None,
                    effective_until: None,
                    expected_version: None,
                    cancel_promotion_id: None,
                    require_scheduled: false,
                    replace_agreement_id: None,
                    reason: None,
                }],
                OperatorAuditActor::Installation,
            )
            .await,
        Err(StoreError::InvalidPrice)
    ));

    // Reset back to platform standard pricing via single-model reset with matching expected_version.
    store
        .reset_platform_customer_model_pricing(
            org_id,
            price_id,
            Some(second_version),
            None,
            false,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_reset = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert!(after_reset["items"][0]["active_promotion"].is_null());
    let third_version: i64 = after_reset["items"][0]["version"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // AY1 .134 (363) & BA1 .136 (366–368): Future-scheduled customer pricing (`effective_from` in future)
    // preserves current standard pricing until the start boundary, surfaces `upcoming_promotion`, and
    // cancels cleanly by exact `promotion_id` with `require_scheduled = true`.
    let future_start = 4_000_000_000i64;
    let future_end = 4_002_678_399i64;
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1600000000")),
                valid_seconds: None,
                effective_from: Some(future_start),
                effective_until: Some(future_end),
                expected_version: Some(third_version),
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: Some("下月八折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_future = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_future["items"][0]["upcoming_promotion"]["state"],
        "scheduled"
    );
    let future_promo_id: Uuid = after_future["items"][0]["upcoming_promotion"]["revision"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let fourth_version: i64 = after_future["items"][0]["version"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let current_prices_before_start = store.customer_model_prices(scope).await.unwrap();
    assert_eq!(
        current_prices_before_start["default-price"]["prompt_rate"],
        "2000000000",
        "AY1 363: current billing must stay at standard price until future start boundary"
    );

    // Cancel ONLY that exact future scheduled promotion revision (BA1 367–368).
    store
        .reset_platform_customer_model_pricing(
            org_id,
            price_id,
            Some(fourth_version),
            Some(future_promo_id),
            true,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_cancel_future = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert!(after_cancel_future["items"][0]["upcoming_promotion"].is_null());
    assert!(after_cancel_future["items"][0]["active_promotion"].is_null());
    let customer_prices_after = store.customer_model_prices(scope).await.unwrap();
    assert_eq!(
        customer_prices_after["default-price"]["prompt_rate"],
        "2000000000"
    );

    // BB1 .137 (370–373): Full interval-intersection semantics — editing this month MUST NOT
    // cancel or shorten an adjacent future month, cancelling next month MUST NOT touch this month,
    // and editing a bounded sub-window inside a longer term MUST preserve unmodified prefix & tail!
    let now_epoch: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&pool)
            .await
            .unwrap();
    let this_month_end = now_epoch + 15 * 86_400;
    let next_month_start = this_month_end + 1;
    let next_month_end = next_month_start + 30 * 86_400;

    // 1. Set current month 90% (1800000000) and adjacent next month 80% (1600000000).
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1800000000")),
                valid_seconds: None,
                effective_from: None,
                effective_until: Some(this_month_end),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: Some("本月九折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1600000000")),
                valid_seconds: None,
                effective_from: Some(next_month_start),
                effective_until: Some(next_month_end),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: Some("下月八折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();

    let both_periods = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        both_periods["items"][0]["active_promotion"]["schedule"]["prompt_rate"],
        "1800000000"
    );
    assert_eq!(
        both_periods["items"][0]["upcoming_promotion"]["schedule"]["prompt_rate"],
        "1600000000"
    );
    let jan_promo_id: Uuid = both_periods["items"][0]["upcoming_promotion"]["revision"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // 2. Edit ONLY current month to 70% (1400000000) -> next month's 80% MUST remain untouched!
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1400000000")),
                valid_seconds: None,
                effective_from: None,
                effective_until: Some(this_month_end),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                    replace_agreement_id: None,
                reason: Some("本月七折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();

    let after_edit_current = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_edit_current["items"][0]["active_promotion"]["schedule"]["prompt_rate"],
        "1400000000"
    );
    assert_eq!(
        after_edit_current["items"][0]["upcoming_promotion"]["revision"],
        jan_promo_id.to_string(),
        "BB1 .137: editing this month must leave next month's promotion revision completely untouched"
    );
    assert_eq!(
        after_edit_current["items"][0]["upcoming_promotion"]["schedule"]["prompt_rate"],
        "1600000000"
    );
    let jan_retired_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM platform_retail_promotion_retirements WHERE promotion_id = $1",
    )
    .bind(jan_promo_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        jan_retired_count, 0,
        "BB1 .137: next month's promotion must have zero retirement rows when only this month was edited"
    );
    let live_prices_dec = store.customer_model_prices(scope).await.unwrap();
    assert_eq!(live_prices_dec["default-price"]["prompt_rate"], "1400000000");

    // 3. Cancel ONLY next month -> current month 70% stays intact!
    store
        .reset_platform_customer_model_pricing(
            org_id,
            price_id,
            None,
            Some(jan_promo_id),
            true,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_cancel_next = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_cancel_next["items"][0]["active_promotion"]["schedule"]["prompt_rate"],
        "1400000000"
    );
    assert!(after_cancel_next["items"][0]["upcoming_promotion"].is_null());
    assert_eq!(
        after_cancel_next["items"][0]["scheduled_promotions"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // 4. BD1 .139 (380–383): Temporary override inside a continuing long-term agreement preserves
    // the underlying agreement as ONE persisted contract (never presented as a split tail slice),
    // materializes gap-free billing slices (`90% -> 80% -> 90%`), allows editing the underlying
    // agreement independently (`90% -> 85%`), and cancelling the temporary override atomically
    // restores the underlying rate across the override interval (never 100% standard price)!
    let ongoing_until = 253_402_300_799i64;
    let jan_start = now_epoch + 15 * 86_400;
    let feb_start_exclusive = jan_start + 31 * 86_400;
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1800000000")),
                valid_seconds: None,
                effective_from: None,
                effective_until: Some(ongoing_until),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                replace_agreement_id: None,
                reason: Some("长期九折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_ongoing = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    let ongoing_agreement_id: Uuid = after_ongoing["items"][0]["active_promotion"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // Layer temporary January 80% override with exact Feb 1 midnight exclusive end.
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1600000000")),
                valid_seconds: None,
                effective_from: Some(jan_start),
                effective_until: Some(feb_start_exclusive),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                replace_agreement_id: None,
                reason: Some("下月八折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();

    let after_overlay = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    let agreements = after_overlay["items"][0]["agreements"].as_array().unwrap();
    assert_eq!(agreements.len(), 2);
    assert_eq!(
        after_overlay["items"][0]["active_promotion"]["effective_until"],
        ongoing_until.to_string(),
        "Underlying ongoing agreement must remain intact with its original ongoing end"
    );
    let scheduled = after_overlay["items"][0]["scheduled_promotions"]
        .as_array()
        .unwrap();
    assert_eq!(
        scheduled.len(),
        1,
        "Only the genuine temporary override appears as scheduled, not a synthetic continuation tail"
    );
    assert_eq!(scheduled[0]["schedule"]["prompt_rate"], "1600000000");
    assert_eq!(scheduled[0]["is_temporary_override"], json!(true));
    assert_eq!(
        scheduled[0]["fallback_schedule"]["prompt_rate"], "1800000000",
        "Fallback preview must show underlying 90%, NOT 100% standard price"
    );
    assert_eq!(scheduled[0]["fallback_reason"], "长期九折");
    let temp_override_id: Uuid = scheduled[0]["revision"].as_str().unwrap().parse().unwrap();

    // Verify materialized billing slices in `platform_retail_promotions` have ZERO gaps:
    // `[now, jan_start) @ 90%`, `[jan_start, feb_start) @ 80%`, `[feb_start, 9999) @ 90%`.
    let live_slices: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT p.effective_from, p.effective_until, p.schedule->>'prompt_rate'
         FROM platform_retail_promotions p
         LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
         WHERE p.head_id = $1
           AND p.customer_organization_id = $2
           AND r.promotion_id IS NULL
           AND p.effective_until > $3
         ORDER BY p.effective_from ASC",
    )
    .bind(price_id)
    .bind(org_id)
    .bind(now_epoch)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(live_slices.len(), 3);
    assert_eq!(live_slices[0].1, jan_start);
    assert_eq!(live_slices[0].2, "1800000000");
    assert_eq!(live_slices[1].0, jan_start);
    assert_eq!(live_slices[1].1, feb_start_exclusive);
    assert_eq!(live_slices[1].2, "1600000000");
    assert_eq!(live_slices[2].0, feb_start_exclusive);
    assert_eq!(live_slices[2].1, ongoing_until);
    assert_eq!(live_slices[2].2, "1800000000");

    // 5. Independently revise underlying ongoing agreement from 90% -> 85% (`replace_agreement_id`)
    // while temporary January 80% stays layered on top!
    store
        .set_platform_customer_pricing(
            org_id,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: Some(text("1700000000")),
                valid_seconds: None,
                effective_from: None,
                effective_until: Some(ongoing_until),
                expected_version: None,
                cancel_promotion_id: None,
                require_scheduled: false,
                replace_agreement_id: Some(ongoing_agreement_id),
                reason: Some("长期八五折".into()),
            }],
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_underlying_edit = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_underlying_edit["items"][0]["scheduled_promotions"][0]["fallback_schedule"]
            ["prompt_rate"],
        "1700000000",
        "Temporary override fallback must immediately reflect revised underlying 85% agreement"
    );

    // 6. Cancel the temporary January 80% override -> January restores atomically to 85% (NEVER 100%)!
    store
        .reset_platform_customer_model_pricing(
            org_id,
            price_id,
            None,
            Some(temp_override_id),
            true,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap()
        .unwrap();
    let after_cancel_override = store
        .platform_customer_pricing(org_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_cancel_override["items"][0]["agreements"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        after_cancel_override["items"][0]["active_promotion"]["schedule"]["prompt_rate"],
        "1700000000"
    );
    assert_eq!(
        after_cancel_override["items"][0]["active_promotion"]["effective_until"],
        ongoing_until.to_string()
    );
    assert!(after_cancel_override["items"][0]["upcoming_promotion"].is_null());

    // Confirm billing table now has ONE continuous 85% slice covering January and onward with ZERO hole!
    let restored_slices: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT p.effective_from, p.effective_until, p.schedule->>'prompt_rate'
         FROM platform_retail_promotions p
         LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
         WHERE p.head_id = $1
           AND p.customer_organization_id = $2
           AND r.promotion_id IS NULL
           AND p.effective_until > $3
         ORDER BY p.effective_from ASC",
    )
    .bind(price_id)
    .bind(org_id)
    .bind(now_epoch)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(restored_slices.len(), 1);
    assert!(restored_slices[0].0 <= jan_start);
    assert_eq!(restored_slices[0].1, ongoing_until);
    assert_eq!(
        restored_slices[0].2, "1700000000",
        "BD1 .139: cancelling temporary Jan override must restore underlying 85% across January"
    );
}

#[sqlx::test]
#[ignore = "requires PostgreSQL"]
async fn bd1_legacy_a494727d_upgrade_reconstructs_and_refuses_false_merges(pool: PgPool) {
    let store = fixture(&pool).await;
    store.configure_platform_currency("USD").await.unwrap();

    let org_a = Uuid::new_v4();
    let org_b = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations(id, name) VALUES($1, 'Legacy Split Org'), ($2, 'Unrelated Equal Rate Org')")
        .bind(org_a)
        .bind(org_b)
        .execute(&pool)
        .await
        .unwrap();

    let published = publish(&store, "USD", "0", text("2000000000")).await;
    let price_id: Uuid = serde_json::from_value(published["price_id"].clone()).unwrap();
    let std_rev: Uuid = sqlx::query_scalar(
        "SELECT current_revision FROM platform_retail_price_heads WHERE id = $1",
    )
    .bind(price_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let now_epoch: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&pool)
            .await
            .unwrap();
    let t0 = now_epoch - 3600;
    let t1 = now_epoch - 1800;
    let jan_start = now_epoch + 15 * 86_400;
    let jan_end_legacy = jan_start + 31 * 86_400 - 1;
    let ongoing_until = 253_402_300_799i64;
    let sched_90 = serde_json::to_value(text("1800000000")).unwrap();
    let sched_80 = serde_json::to_value(text("1600000000")).unwrap();

    // Helper to insert legacy a494727d changes directly with controlled transaction timestamps.
    #[allow(clippy::too_many_arguments)]
    async fn insert_legacy_promo(
        pool: &PgPool,
        head_id: Uuid,
        std_rev: Uuid,
        org: Uuid,
        version: i64,
        from: i64,
        until: i64,
        sched: &Value,
        reason: &str,
        tx_offset_secs: i64,
    ) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id,created_at)
             VALUES($1,$2,$3,'promotion_published',$4,$5,$6,'installation',NULL, now() + ($7 * interval '1 second'))",
        )
        .bind(id)
        .bind(head_id)
        .bind(version)
        .bind(Uuid::new_v4())
        .bind(json!({"action":"promotion_published"}))
        .bind(reason)
        .bind(tx_offset_secs as f64)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(head_id)
        .bind(std_rev)
        .bind(org)
        .bind(from)
        .bind(until)
        .bind(sched)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE platform_retail_price_heads SET version = $2 WHERE id = $1")
            .bind(head_id)
            .bind(version)
            .execute(pool)
            .await
            .unwrap();
        id
    }

    async fn insert_legacy_retire(
        pool: &PgPool,
        head_id: Uuid,
        promo_id: Uuid,
        version: i64,
        cutoff: i64,
        reason: &str,
        tx_offset_secs: i64,
    ) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id,created_at)
             VALUES($1,$2,$3,'promotion_retired',$4,$5,$6,'installation',NULL, now() + ($7 * interval '1 second'))",
        )
        .bind(id)
        .bind(head_id)
        .bind(version)
        .bind(Uuid::new_v4())
        .bind(json!({"action":"promotion_retired","promotion_id":promo_id}))
        .bind(reason)
        .bind(tx_offset_secs as f64)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO platform_retail_promotion_retirements(id,head_id,promotion_id,effective_until)
             VALUES($1,$2,$3,$4)",
        )
        .bind(id)
        .bind(head_id)
        .bind(promo_id)
        .bind(cutoff)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("UPDATE platform_retail_price_heads SET version = $2 WHERE id = $1")
            .bind(head_id)
            .bind(version)
            .execute(pool)
            .await
            .unwrap();
        id
    }

    // Org A: exact a494727d v2 (长期九折) -> v3..6 (same tx timestamp -1800s: retire v2, prefix, tail, override) -> v7 (cancel override)
    let p_orig = insert_legacy_promo(&pool, price_id, std_rev, org_a, 2, t0, ongoing_until, &sched_90, "长期九折", -3600).await;
    // Use an exact shared timestamptz via single transaction for v3..v6!
    let mut tx = pool.begin().await.unwrap();
    let v3_ret = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id)
         VALUES($1,$2,3,'promotion_retired',$3,$4,'Replaced: 下月八折','installation',NULL)",
    )
    .bind(v3_ret).bind(price_id).bind(Uuid::new_v4()).bind(json!({"action":"promotion_retired","promotion_id":p_orig}))
    .execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO platform_retail_promotion_retirements(id,head_id,promotion_id,effective_until) VALUES($1,$2,$3,$4)")
        .bind(v3_ret).bind(price_id).bind(p_orig).bind(t1).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE platform_retail_price_heads SET version=3 WHERE id=$1").bind(price_id).execute(&mut *tx).await.unwrap();

    let p_pref = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id)
         VALUES($1,$2,4,'promotion_published',$3,$4,'长期九折','installation',NULL)",
    ).bind(p_pref).bind(price_id).bind(Uuid::new_v4()).bind(json!({"action":"promotion_published"})).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    ).bind(p_pref).bind(price_id).bind(std_rev).bind(org_a).bind(t1).bind(jan_start).bind(&sched_90).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE platform_retail_price_heads SET version=4 WHERE id=$1").bind(price_id).execute(&mut *tx).await.unwrap();

    let p_tail = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id)
         VALUES($1,$2,5,'promotion_published',$3,$4,'长期九折','installation',NULL)",
    ).bind(p_tail).bind(price_id).bind(Uuid::new_v4()).bind(json!({"action":"promotion_published"})).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    ).bind(p_tail).bind(price_id).bind(std_rev).bind(org_a).bind(jan_end_legacy).bind(ongoing_until).bind(&sched_90).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE platform_retail_price_heads SET version=5 WHERE id=$1").bind(price_id).execute(&mut *tx).await.unwrap();

    let p_ov = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id)
         VALUES($1,$2,6,'promotion_published',$3,$4,'下月八折','installation',NULL)",
    ).bind(p_ov).bind(price_id).bind(Uuid::new_v4()).bind(json!({"action":"promotion_published"})).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    ).bind(p_ov).bind(price_id).bind(std_rev).bind(org_a).bind(jan_start).bind(jan_end_legacy).bind(&sched_80).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE platform_retail_price_heads SET version=6 WHERE id=$1").bind(price_id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    // v7: explicit cancellation of the January override only
    let _v7_cancel = insert_legacy_retire(&pool, price_id, p_ov, 7, jan_start, "Cancelled upcoming promotion", -600).await;

    // Org B: two UNRELATED promotions with IDENTICAL 90% schedule and IDENTICAL text in separate txs
    let _b_first = insert_legacy_promo(&pool, price_id, std_rev, org_b, 8, t0, jan_start, &sched_90, "长期九折", -500).await;
    let _b_second = insert_legacy_promo(&pool, price_id, std_rev, org_b, 9, jan_end_legacy, ongoing_until, &sched_90, "长期九折", -400).await;

    // Run ONLY the DO $$ ... $$ reconstruction block from 0488 against this exact legacy state!
    sqlx::query("DELETE FROM platform_customer_pricing_agreements WHERE head_id = $1")
        .bind(price_id)
        .execute(&pool)
        .await
        .unwrap();
    let migration_sql = include_str!("../migrations/0488_customer_pricing_agreements.sql");
    let do_start = migration_sql.find("DO $$").expect("0488 DO block");
    sqlx::raw_sql(&migration_sql[do_start..])
        .execute(&pool)
        .await
        .unwrap();

    // Org A: single reconstructed 长期九折 agreement + gap-free continuous 90% slice across January!
    let org_a_pricing = store.platform_customer_pricing(org_a).await.unwrap().unwrap();
    let org_a_item = org_a_pricing["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["price_id"] == price_id.to_string())
        .unwrap();
    assert_eq!(org_a_item["agreements"].as_array().unwrap().len(), 1);
    assert_eq!(org_a_item["active_promotion"]["schedule"]["prompt_rate"], "1800000000");
    assert_eq!(org_a_item["active_promotion"]["effective_until"], ongoing_until.to_string());
    assert!(org_a_item["upcoming_promotion"].is_null());
    let org_a_live: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT p.effective_from, p.effective_until, p.schedule->>'prompt_rate'
         FROM platform_retail_promotions p
         LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
         WHERE p.head_id = $1 AND p.customer_organization_id = $2
           AND r.promotion_id IS NULL AND p.effective_until > $3
         ORDER BY p.effective_from ASC",
    )
    .bind(price_id).bind(org_a).bind(now_epoch)
    .fetch_all(&pool).await.unwrap();
    assert_eq!(org_a_live.len(), 1);
    assert!(org_a_live[0].0 <= jan_start && org_a_live[0].1 == ongoing_until);
    assert_eq!(org_a_live[0].2, "1800000000");

    // Org B: NEVER merged merely by matching text/rate/dates!
    let org_b_pricing = store.platform_customer_pricing(org_b).await.unwrap().unwrap();
    let org_b_item = org_b_pricing["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["price_id"] == price_id.to_string())
        .unwrap();
    assert_eq!(
        org_b_item["agreements"].as_array().unwrap().len(),
        2,
        "Unrelated equal-rate promotions must NEVER be merged without transactional provenance"
    );
    assert_eq!(org_b_item["scheduled_promotions"].as_array().unwrap().len(), 1);
}
