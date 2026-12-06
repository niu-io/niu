use super::*;
use crate::guardrails::input::Protocol;
use crate::web::inference::{estimate_completion_tokens, estimate_prompt_tokens};
use niu_storage::{
    ContextPriceTier, CustomerCategoryRates, CustomerTariffPublication, OperatorAuditActor,
    ProviderOfferInput, VendorInput, VendorModelInput,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn lightweight_token_estimation_avoids_full_context_and_base64_bloat() {
    let hi_chat = json!({
        "model": "flagship-1m",
        "messages": [{"role": "user", "content": "Hi"}]
    });
    let prompt = estimate_prompt_tokens(&hi_chat, Protocol::Chat, Some(1_000_000));
    assert!(
        (1..=64).contains(&prompt),
        "short Hi prompt should estimate tiny prompt tokens, got {prompt}"
    );
    let default_completion =
        estimate_completion_tokens(&hi_chat, Protocol::Chat, None, Some(128_000));
    assert_eq!(default_completion, 4_096);

    let explicit_completion =
        estimate_completion_tokens(&hi_chat, Protocol::Chat, Some(100), Some(128_000));
    assert_eq!(explicit_completion, 100);

    // A 300KB base64 PNG should use the bounded media allowance (~2000 tokens),
    // never 300_000 / 3 = 100_000 text tokens.
    let huge_b64 = "A".repeat(300_000);
    let vision_chat = json!({
        "model": "flagship-1m",
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": "What is this?"},
                {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{huge_b64}")}}
            ]
        }]
    });
    let vision_prompt = estimate_prompt_tokens(&vision_chat, Protocol::Chat, Some(1_000_000));
    assert!(
        (2_000..=2_100).contains(&vision_prompt),
        "vision prompt with 1 base64 image should estimate ~2025 tokens, got {vision_prompt}"
    );

    let embeddings = json!({"model": "embed", "input": "hello world"});
    assert_eq!(
        estimate_completion_tokens(&embeddings, Protocol::Embeddings, None, Some(128_000)),
        0
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn flagship_1m_context_hi_reserves_pennies_and_stream_cancels_never_lock_account(
    pool: PgPool,
) {
    let cancel_hits = Arc::new(AtomicUsize::new(0));
    let cancel_hits_route = cancel_hits.clone();
    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let cancel_hits = cancel_hits_route.clone();
            async move {
                let prompt = body
                    .pointer("/messages/0/content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if body.get("stream") == Some(&json!(true)) && prompt == "cancel-no-usage" {
                    cancel_hits.fetch_add(1, Ordering::Relaxed);
                    let stream = futures_util::stream::unfold(0u8, |step| async move {
                        if step == 0 {
                            Some((
                                Ok::<_, std::io::Error>(axum::body::Bytes::from_static(
                                    b"data: {\"id\":\"c1\",\"model\":\"flagship\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hello\"},\"finish_reason\":null}]}\n\n",
                                )),
                                1,
                            ))
                        } else {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            None
                        }
                    });
                    return (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        axum::body::Body::from_stream(stream),
                    );
                }
                if body.get("stream") == Some(&json!(true)) && prompt == "cancel-after-usage" {
                    let stream = futures_util::stream::unfold(0u8, |step| async move {
                        if step == 0 {
                            Some((
                                Ok::<_, std::io::Error>(axum::body::Bytes::from_static(
                                    b"data: {\"id\":\"c2\",\"model\":\"flagship\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":8,\"total_tokens\":20}}\n\n",
                                )),
                                1,
                            ))
                        } else {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            None
                        }
                    });
                    return (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        axum::body::Body::from_stream(stream),
                    );
                }
                let json_body = serde_json::to_vec(&json!({
                    "id": "chatcmpl-flagship-1",
                    "model": "flagship-upstream",
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": "Hello!"},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 5, "completion_tokens": 4, "total_tokens": 9}
                }))
                .unwrap();
                (
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    axum::body::Body::from(json_body),
                )
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let model = Arc::make_mut(&mut state.config)
        .models
        .get_mut("fast")
        .unwrap();
    // 1M context flagship model with 128k max output.
    model.catalog.input_modalities = vec!["text".into(), "image".into()];
    model.pricing = Some(crate::config::RoutePricing {
        currency: "USD".into(),
        api_prompt_rate: 5_000_000_000,
        api_completion_rate: 25_000_000_000,
        cash_prompt_rate: 5_000_000_000,
        cash_completion_rate: 25_000_000_000,
        max_input_tokens: 1_000_000,
        max_output_tokens: Some(128_000),
    });

    // Zero-balance customer account must still be rejected with HTTP 402.
    let zero_org = state
        .store
        .create_prepaid_organization("Zero Balance Co", "USD")
        .await
        .unwrap();
    let zero_scope = state.store.create_project(zero_org, "main").await.unwrap();
    state
        .store
        .create_budget(zero_scope, "USD", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff_revision(
            zero_scope,
            &ProviderOfferInput {
                model_alias: "fast".into(),
                currency: "USD".into(),
                prompt_rate: "5000000000".into(),      // $5 / 1M
                completion_rate: "25000000000".into(), // $25 / 1M
                expected_revision: None,
            },
            CustomerTariffPublication {
                categories: CustomerCategoryRates::default(),
                minimum_charge_nanos: None,
                request_fee_nanos: None,
                context_tiers: Some(&[ContextPriceTier {
                    minimum_input_tokens: "200000".into(),
                    prompt_rate: "10000000000".into(), // $10 / 1M
                    completion_rate: "37500000000".into(), // $37.50 / 1M
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                }]),
                discount_baseline_revision: None,
            },
        )
        .await
        .unwrap();
    let zero_key = state
        .store
        .issue_key(zero_scope, "zero-key", &["*".into()], 3600)
        .await
        .unwrap();
    let app = router(state.clone());
    let zero_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", zero_key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model": "fast", "messages": [{"role": "user", "content": "Hi"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(zero_res.status(), StatusCode::PAYMENT_REQUIRED);

    // $10.00 customer account succeeds immediately on "Hi" without max_tokens!
    // Previously, reserving 1M input + 128k output at the >200k tier froze $14.80-$30+ and failed with 402.
    let org = state
        .store
        .create_prepaid_organization("Ten Dollar Co", "USD")
        .await
        .unwrap();
    let scope = state.store.create_project(org, "main").await.unwrap();
    state
        .store
        .create_budget(scope, "USD", 100_000_000_000)
        .await
        .unwrap();
    // $10.00 = 10_000_000_000 nanounits
    state
        .store
        .record_settled_customer_funding(org, "USD", 10_000_000_000, "test", "fund-10-usd")
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff_revision(
            scope,
            &ProviderOfferInput {
                model_alias: "fast".into(),
                currency: "USD".into(),
                prompt_rate: "5000000000".into(),      // $5 / 1M
                completion_rate: "25000000000".into(), // $25 / 1M
                expected_revision: None,
            },
            CustomerTariffPublication {
                categories: CustomerCategoryRates::default(),
                minimum_charge_nanos: None,
                request_fee_nanos: None,
                context_tiers: Some(&[ContextPriceTier {
                    minimum_input_tokens: "200000".into(),
                    prompt_rate: "10000000000".into(), // $10 / 1M
                    completion_rate: "37500000000".into(), // $37.50 / 1M
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                }]),
                discount_baseline_revision: None,
            },
        )
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(scope, "ten-dollar-key", &["*".into()], 3600)
        .await
        .unwrap();

    let ok_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model": "fast", "messages": [{"role": "user", "content": "Hi"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let first_attempt: Uuid = ok_res.headers()["x-niu-attempt-id"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let _ = ok_res.into_body().collect().await.unwrap();
    wait_for_settled_attempt(&state, scope, first_attempt).await;

    // Verify the actual reservation for "Hi" was pennies (< $0.15 = 150_000_000 nanos), not $30+!
    let reserved_nanos: i64 = sqlx::query_scalar(
        "SELECT amount_nanos FROM customer_balance_reservations WHERE attempt_id=$1",
    )
    .bind(first_attempt)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        reserved_nanos > 0 && reserved_nanos < 150_000_000,
        "expected pennies reservation (<$0.15) for 'Hi', got {reserved_nanos} nanos"
    );

    // Cancel 5 streaming requests without usage — all 5 reservations must release promptly!
    for _ in 0..5 {
        let mut resp = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "fast",
                            "stream": true,
                            "messages": [{"role": "user", "content": "cancel-no-usage"}]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let first_frame = resp.body_mut().frame().await;
        assert!(first_frame.is_some());
        drop(resp);
    }

    // Wait for diagnostic_writes cancellation tasks to persist & release holds.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let summary = state.store.customer_balance_summary(org).await.unwrap();
            if summary[0]["reserved_nanos"] == "0" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("cancelled stream reservations must release promptly");

    // Cancel a stream AFTER partial usage was observed — observed tokens must settle!
    let mut partial_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": "fast",
                        "stream": true,
                        "messages": [{"role": "user", "content": "cancel-after-usage"}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(partial_resp.status(), StatusCode::OK);
    let partial_attempt: Uuid = partial_resp.headers()["x-niu-attempt-id"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let frame = partial_resp.body_mut().frame().await;
    assert!(frame.is_some());
    drop(partial_resp);

    let settled_partial = wait_for_settled_attempt(&state, scope, partial_attempt).await;
    assert_eq!(settled_partial.prompt_tokens, Some(12));
    assert_eq!(settled_partial.completion_tokens, Some(8));

    // Request after 5+ cancellations still succeeds cleanly!
    let final_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model": "fast", "messages": [{"role": "user", "content": "Hi again"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(final_res.status(), StatusCode::OK);
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn tpm_key_accepts_chat_and_vision_without_max_tokens(pool: PgPool) {
    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(|Json(_body): Json<Value>| async {
            Json(json!({
                "id": "chatcmpl-tpm-1",
                "model": "vision-model",
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": "A tiny PNG."},
                    "finish_reason": "stop"
                }],
                "usage": {"prompt_tokens": 30, "completion_tokens": 5, "total_tokens": 35}
            }))
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let model = Arc::make_mut(&mut state.config)
        .models
        .get_mut("fast")
        .unwrap();
    model.catalog.input_modalities = vec!["text".into(), "image".into()];
    model.pricing = Some(crate::config::RoutePricing {
        currency: "USD".into(),
        api_prompt_rate: 1_000_000,
        api_completion_rate: 2_000_000,
        cash_prompt_rate: 1_000_000,
        cash_completion_rate: 2_000_000,
        max_input_tokens: 1_000_000,
        max_output_tokens: Some(128_000),
    });
    let org = state
        .store
        .create_organization("TPM Vision Co")
        .await
        .unwrap();
    let scope = state.store.create_project(org, "main").await.unwrap();
    state
        .store
        .create_budget(scope, "USD", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff(
            scope,
            &ProviderOfferInput {
                model_alias: "fast".into(),
                currency: "USD".into(),
                prompt_rate: "1000000".into(),
                completion_rate: "2000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(scope, "tpm-key", &["*".into()], 3600)
        .await
        .unwrap();
    // 50,000 TPM limit: previously rejected omitted max_tokens with 422 and vision with 1M-token 429!
    state
        .store
        .set_key_token_rate_policy(
            scope,
            key.id,
            Some(50_000),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());

    // 1. Standard chat omitting max_tokens succeeds (HTTP 200, NOT HTTP 422).
    let chat_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({"model": "fast", "messages": [{"role": "user", "content": "Hello"}]})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(chat_res.status(), StatusCode::OK);
    let _ = chat_res.into_body().collect().await.unwrap();

    // 2. Multimodal vision chat omitting max_tokens succeeds (HTTP 200, NOT HTTP 422 or 429).
    let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let vision_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": "fast",
                        "messages": [{
                            "role": "user",
                            "content": [
                                {"type": "text", "text": "Describe this image"},
                                {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{tiny_png_b64}")}}
                            ]
                        }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vision_res.status(), StatusCode::OK);
    let _ = vision_res.into_body().collect().await.unwrap();
    server.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn qiniu_repeated_429_400_503_leaves_zero_committed_and_full_remaining_limit(pool: PgPool) {
    let call_count = Arc::new(AtomicUsize::new(0));
    let call_count_route = call_count.clone();
    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let call_count = call_count_route.clone();
            async move {
                let n = call_count.fetch_add(1, Ordering::Relaxed);
                match n {
                    0 => (
                        StatusCode::TOO_MANY_REQUESTS,
                        Json(json!({"error": {"message": "rate limited"}})),
                    ),
                    1 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error": {"message": "bad param"}})),
                    ),
                    2 => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({"error": {"message": "overloaded"}})),
                    ),
                    _ => (
                        StatusCode::OK,
                        Json(json!({
                            "id": "qiniu-ok-1",
                            "model": "deepseek-v3",
                            "choices": [{
                                "index": 0,
                                "message": {"role": "assistant", "content": "ok"},
                                "finish_reason": "stop"
                            }],
                            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
                        })),
                    ),
                }
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    let cipher = Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "qiniu-failure-test-cipher-secret-32-chars-minimum",
        )
        .unwrap(),
    );
    state.vendor_cipher = Some(cipher.clone());

    let vendor_id = Uuid::new_v4();
    state
        .store
        .create_vendor(VendorInput {
            id: vendor_id,
            name: "Qiniu Main".into(),
            adapter: "openai".into(),
            api_base: format!("http://{address}/v1"),
            enabled: true,
            credential_ciphertext: cipher.seal(vendor_id, "sk-qiniu-test").unwrap(),
        })
        .await
        .unwrap();
    state
        .store
        .upsert_vendor_model(
            vendor_id,
            VendorModelInput {
                alias: "qiniu/deepseek-v3".into(),
                upstream_model: "deepseek-v3".into(),
                public_catalog: true,
                enabled: true,
                capabilities: json!({}),
                pricing: Some(json!({
                    "currency": "USD",
                    "api_prompt_rate": 2_000_000_000_i64,
                    "api_completion_rate": 4_000_000_000_i64,
                    "cash_prompt_rate": 2_000_000_000_i64,
                    "cash_completion_rate": 4_000_000_000_i64,
                    "max_input_tokens": 128_000,
                    "max_output_tokens": 8_192
                })),
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    let org = state
        .store
        .create_prepaid_organization("Qiniu Customer Co", "USD")
        .await
        .unwrap();
    let scope = state.store.create_project(org, "main").await.unwrap();
    state
        .store
        .create_budget(scope, "USD", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .record_settled_customer_funding(org, "USD", 10_000_000_000, "test", "qiniu-fund-1")
        .await
        .unwrap();
    state
        .store
        .publish_customer_tariff(
            scope,
            &ProviderOfferInput {
                model_alias: "qiniu/deepseek-v3".into(),
                currency: "USD".into(),
                prompt_rate: "2000000000".into(),
                completion_rate: "4000000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();

    let key = state
        .store
        .issue_key(scope, "qiniu-customer-key", &["*".into()], 3600)
        .await
        .unwrap();
    let limit_nanos = 5_000_000_000_i64;
    state
        .store
        .set_customer_key_spending_limit(
            scope,
            key.id,
            "USD",
            Some(limit_nanos),
            0,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let app = router(state.clone());
    for expected in [
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::BAD_REQUEST,
        StatusCode::SERVICE_UNAVAILABLE,
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "qiniu/deepseek-v3",
                            "messages": [{"role": "user", "content": "Hello"}]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let body = String::from_utf8_lossy(&res.into_body().collect().await.unwrap().to_bytes())
            .into_owned();
        assert_eq!(status, expected, "unexpected status for qiniu test: {body}");
    }

    let summary = state.store.customer_balance_summary(org).await.unwrap();
    assert_eq!(summary[0]["reserved_nanos"], "0");
    assert_eq!(summary[0]["available_nanos"], "10000000000");

    let key_detail = state
        .store
        .key_detail(scope, key.id)
        .await
        .unwrap()
        .unwrap();
    let usd = &key_detail["spending_limits"][0];
    assert_eq!(usd["committed_nanos"], "0");
    assert_eq!(usd["remaining_nanos"], limit_nanos.to_string());

    // Follow-up request succeeds on the same key.
    let ok_res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    json!({
                        "model": "qiniu/deepseek-v3",
                        "messages": [{"role": "user", "content": "Hello"}]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    server.abort();
}
