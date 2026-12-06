//! Automated performance, latency percentile (P50/P95/P99), and throughput SLO
//! test suite for the Niu backend service.
//!
//! Enforces deterministic performance gates across SSE stream sanitization,
//! multi-rule guardrail regex inspection, and end-to-end PostgreSQL-backed
//! HTTP gateway inference proxy workflows.

use super::*;
use crate::{
    customer_response::CustomerSse,
    guardrails::input::{Action, CompiledInputPolicy, Protocol, RuleConfig},
    streaming::ChatEvidence,
};
use std::time::Instant;

fn percentile_ms(samples_ms: &[f64], p: f64) -> f64 {
    assert!(
        !samples_ms.is_empty(),
        "percentile requires non-empty samples"
    );
    let mut sorted = samples_ms.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let idx = ((sorted.len() as f64 * p).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    (sorted[idx] * 1000.0).round() / 1000.0
}

#[test]
fn performance_sse_sanitization_and_evidence_throughput_slo() {
    let payload = concat!(
        "data: {\"id\":\"perf-sse-1\",\"model\":\"provider-secret\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hello \"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"perf-sse-1\",\"model\":\"provider-secret\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"from Niu gateway \"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"perf-sse-1\",\"model\":\"provider-secret\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"benchmark.\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":32,\"completion_tokens\":16,\"total_tokens\":48,\"cost\":0.012,\"cost_details\":{\"upstream_inference_cost\":0.009},\"is_byok\":false}}\n\n",
        "data: [DONE]\n\n"
    )
    .as_bytes();

    // Warmup
    for _ in 0..50 {
        let mut sse = CustomerSse::with_protocol(false, Some("fast".to_string()));
        let mut evidence = ChatEvidence::default();
        evidence.feed(payload).unwrap();
        let _ = sse.feed(payload).unwrap();
        let _ = sse.finish_terminal().unwrap();
    }

    let iterations = 1_000usize;
    let mut latencies_ms = Vec::with_capacity(iterations);
    let suite_start = Instant::now();

    for _ in 0..iterations {
        let started = Instant::now();
        let mut sse = CustomerSse::with_protocol(false, Some("fast".to_string()));
        let mut evidence = ChatEvidence::default();
        for chunk in payload.chunks(128) {
            evidence.feed(chunk).unwrap();
            let _ = sse.feed(chunk).unwrap();
        }
        let _ = sse.finish_terminal().unwrap();
        assert!(evidence.done);
        assert_eq!(evidence.usage(), Some((32, 16)));
        latencies_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }

    let elapsed_secs = suite_start.elapsed().as_secs_f64();
    let p50 = percentile_ms(&latencies_ms, 0.50);
    let p95 = percentile_ms(&latencies_ms, 0.95);
    let p99 = percentile_ms(&latencies_ms, 0.99);
    let streams_per_sec = iterations as f64 / elapsed_secs.max(1e-6);

    println!(
        "[perf:sse_sanitization] samples={iterations} p50={p50:.3}ms p95={p95:.3}ms p99={p99:.3}ms throughput={streams_per_sec:.1} streams/s"
    );

    // Deterministic SLO gate (generous enough for debug CI runners while catching O(N^2) regressions)
    assert!(
        p95 < 10.0,
        "SSE sanitization P95 ({p95:.3}ms) exceeded 10.0ms SLO"
    );
    assert!(
        streams_per_sec > 200.0,
        "SSE sanitization throughput ({streams_per_sec:.1} streams/s) fell below 200 streams/s SLO"
    );
}

#[test]
fn performance_guardrail_inspection_latency_slo() {
    let rules: Vec<RuleConfig> = (0..32)
        .map(|i| RuleConfig {
            pattern: Some(format!("BENCHMARK_ABSENT_PATTERN_{i}_[0-9]{{6}}")),
            preset: None,
            action: Action::Block,
        })
        .collect();
    let compiled = CompiledInputPolicy::compile(&rules).expect("compile 32 rules");

    for (size_bytes, max_p95_ms) in [(4_096usize, 15.0f64), (65_536usize, 80.0f64)] {
        let payload = json!({
            "messages": [{"role": "user", "content": "a".repeat(size_bytes)}]
        });

        for _ in 0..10 {
            let _ = compiled.inspect(Protocol::Chat, &payload).unwrap();
        }

        let samples = 80usize;
        let mut latencies_ms = Vec::with_capacity(samples);
        for _ in 0..samples {
            let started = Instant::now();
            let out = compiled.inspect(Protocol::Chat, &payload).unwrap();
            assert_eq!(
                out["messages"][0]["content"].as_str().unwrap().len(),
                size_bytes
            );
            latencies_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        }

        let p50 = percentile_ms(&latencies_ms, 0.50);
        let p95 = percentile_ms(&latencies_ms, 0.95);
        let p99 = percentile_ms(&latencies_ms, 0.99);
        println!(
            "[perf:guardrail_inspect] bytes={size_bytes} rules=32 samples={samples} p50={p50:.3}ms p95={p95:.3}ms p99={p99:.3}ms"
        );
        assert!(
            p95 < max_p95_ms,
            "Guardrail inspection ({size_bytes}B, 32 rules) P95 ({p95:.3}ms) exceeded {max_p95_ms:.1}ms SLO"
        );
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn performance_end_to_end_gateway_proxy_latency_and_throughput_slo(pool: sqlx::PgPool) {
    use axum::response::{IntoResponse, Response};

    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            if body.get("stream") == Some(&json!(true)) {
                let sse_payload = concat!(
                    "data: {\"id\":\"perf-stream\",\"model\":\"provider-secret-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"fast \"},\"finish_reason\":null}]}\n\n",
                    "data: {\"id\":\"perf-stream\",\"model\":\"provider-secret-model\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"stream\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":8,\"completion_tokens\":4,\"total_tokens\":12,\"cost\":0.01,\"cost_details\":{\"upstream_inference_cost\":0.008}}}\n\n",
                    "data: [DONE]\n\n"
                );
                return Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(axum::body::Body::from(sse_payload))
                    .unwrap();
            }
            Json(json!({
                "id": "perf-sync",
                "object": "chat.completion",
                "created": 1750000000,
                "model": "provider-secret-model",
                "cost": 0.01,
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": "ok"},
                    "finish_reason": "stop"
                }],
                "usage": {"prompt_tokens": 8, "completion_tokens": 2, "total_tokens": 10, "cost": 0.01}
            }))
            .into_response()
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    let org = state
        .store
        .create_organization("Performance Benchmark Org")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "Performance Workspace")
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(scope, "Benchmark Key", &["fast".into()], 3600)
        .await
        .unwrap();
    let app = router(state.clone());

    // 1. Warmup phase (12 requests)
    for _ in 0..12 {
        let resp = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        json!({
                            "model": "fast",
                            "messages": [{"role": "user", "content": "warmup"}]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "warmup failed: {}",
            String::from_utf8_lossy(&bytes)
        );
    }

    // 2. Concurrent JSON Chat Proxy Benchmark (96 requests across 12 workers)
    let workers = 12usize;
    let requests_per_worker = 8usize;
    let total_json_requests = workers * requests_per_worker;
    let json_start = Instant::now();
    let mut json_handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let app_clone = app.clone();
        let token = key.token.clone();
        json_handles.push(tokio::spawn(async move {
            let mut worker_samples = Vec::with_capacity(requests_per_worker);
            for _ in 0..requests_per_worker {
                let req_start = Instant::now();
                let resp = app_clone
                    .clone()
                    .oneshot(
                        Request::post("/v1/chat/completions")
                            .header("authorization", format!("Bearer {token}"))
                            .header("content-type", "application/json")
                            .body(axum::body::Body::from(
                                json!({
                                    "model": "fast",
                                    "messages": [{"role": "user", "content": "benchmark sync"}]
                                })
                                .to_string(),
                            ))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(resp.status(), StatusCode::OK);
                let bytes = resp.into_body().collect().await.unwrap().to_bytes();
                let parsed: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(parsed["model"], "fast");
                assert!(parsed.get("cost").is_none());
                worker_samples.push(req_start.elapsed().as_secs_f64() * 1000.0);
            }
            worker_samples
        }));
    }

    let mut json_latencies = Vec::with_capacity(total_json_requests);
    for handle in json_handles {
        json_latencies.extend(handle.await.unwrap());
    }
    let json_elapsed = json_start.elapsed().as_secs_f64();
    let json_rps = total_json_requests as f64 / json_elapsed.max(1e-6);
    let json_p50 = percentile_ms(&json_latencies, 0.50);
    let json_p95 = percentile_ms(&json_latencies, 0.95);
    let json_p99 = percentile_ms(&json_latencies, 0.99);

    // 3. Concurrent SSE Streaming Chat Proxy Benchmark (48 streams across 12 workers)
    let streams_per_worker = 4usize;
    let total_sse_requests = workers * streams_per_worker;
    let sse_start = Instant::now();
    let mut sse_handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let app_clone = app.clone();
        let token = key.token.clone();
        sse_handles.push(tokio::spawn(async move {
            let mut worker_samples = Vec::with_capacity(streams_per_worker);
            for _ in 0..streams_per_worker {
                let req_start = Instant::now();
                let resp = app_clone
                    .clone()
                    .oneshot(
                        Request::post("/v1/chat/completions")
                            .header("authorization", format!("Bearer {token}"))
                            .header("content-type", "application/json")
                            .body(axum::body::Body::from(
                                json!({
                                    "model": "fast",
                                    "stream": true,
                                    "messages": [{"role": "user", "content": "benchmark stream"}]
                                })
                                .to_string(),
                            ))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(resp.status(), StatusCode::OK);
                let bytes = resp.into_body().collect().await.unwrap().to_bytes();
                let text = std::str::from_utf8(&bytes).unwrap();
                assert!(text.contains("data: [DONE]"));
                assert!(!text.contains("upstream_inference_cost"));
                worker_samples.push(req_start.elapsed().as_secs_f64() * 1000.0);
            }
            worker_samples
        }));
    }

    let mut sse_latencies = Vec::with_capacity(total_sse_requests);
    for handle in sse_handles {
        sse_latencies.extend(handle.await.unwrap());
    }
    let sse_elapsed = sse_start.elapsed().as_secs_f64();
    let sse_rps = total_sse_requests as f64 / sse_elapsed.max(1e-6);
    let sse_p50 = percentile_ms(&sse_latencies, 0.50);
    let sse_p95 = percentile_ms(&sse_latencies, 0.95);
    let sse_p99 = percentile_ms(&sse_latencies, 0.99);

    state.gateway_writes.shutdown().await;

    println!(
        "[perf:e2e_chat_json] requests={total_json_requests} workers={workers} p50={json_p50:.3}ms p95={json_p95:.3}ms p99={json_p99:.3}ms rps={json_rps:.1}"
    );
    println!(
        "[perf:e2e_chat_sse] requests={total_sse_requests} workers={workers} p50={sse_p50:.3}ms p95={sse_p95:.3}ms p99={sse_p99:.3}ms rps={sse_rps:.1}"
    );

    if let Ok(summary_path) = std::env::var("GITHUB_STEP_SUMMARY") {
        let markdown = format!(
            "\n### Backend Gateway Performance & SLO Qualification\n\n\
             | Workload | Requests | Workers | P50 (ms) | P95 (ms) | P99 (ms) | Throughput (req/s) |\n\
             | --- | ---: | ---: | ---: | ---: | ---: | ---: |\n\
             | `/v1/chat/completions` (JSON) | {total_json_requests} | {workers} | {json_p50:.2} | {json_p95:.2} | {json_p99:.2} | {json_rps:.1} |\n\
             | `/v1/chat/completions` (SSE Stream) | {total_sse_requests} | {workers} | {sse_p50:.2} | {sse_p95:.2} | {sse_p99:.2} | {sse_rps:.1} |\n"
        );
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(summary_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, markdown.as_bytes()));
    }

    assert!(
        json_p95 < 250.0,
        "E2E JSON chat proxy P95 ({json_p95:.2}ms) exceeded 250ms SLO"
    );
    assert!(
        sse_p95 < 250.0,
        "E2E SSE chat proxy P95 ({sse_p95:.2}ms) exceeded 250ms SLO"
    );
    assert!(
        json_rps > 25.0,
        "E2E JSON chat proxy throughput ({json_rps:.1} req/s) fell below 25 req/s SLO"
    );

    server.abort();
}

/// Regression gate for niu-e8z1.43: exercises the full production commercial
/// prepaid admission path (published route registry, commercial Provider offer,
/// Standard Platform Retail Price, prepaid customer balance hold, guardrails,
/// and settlement) and enforces the local `dispatch_ms` latency SLO alongside
/// complete accounting durability.
#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn performance_commercial_prepaid_dispatch_latency_slo(pool: sqlx::PgPool) {
    use axum::{
        body::{Body, to_bytes},
        http::Method,
    };
    use niu_storage::{
        CustomerBalanceGrantPublication, OperatorAuditActor, ProviderOfferInput, RetailSchedule,
        RetailStandardPublication, TextRetailSchedule,
    };

    const ADMIN_TOKEN: &str = "niu-test-admin-token-that-is-long-1234";

    let upstream = Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            Json(json!({
                "id": "chatcmpl-perf-commercial",
                "object": "chat.completion",
                "created": 1750000000,
                "model": "qwen/qwen3.8-flash",
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": "ok"},
                    "finish_reason": "stop"
                }],
                "usage": {"prompt_tokens": 20, "completion_tokens": 5, "total_tokens": 25}
            }))
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });

    let mut state = test_state(None, pool.clone());
    let compiler = crate::vendors::publication::Compiler::new(
        state.config.models.clone(),
        std::iter::once("PROVIDER_KEY".to_owned()).collect(),
    )
    .expect("compile static catalog");
    state.store = state.store.clone().with_route_compiler(Arc::new(compiler));
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state
        .store
        .configure_platform_currency("CNY")
        .await
        .unwrap();
    state.vendor_cipher = Some(Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "commercial-dispatch-latency-test-secret-32-chars",
        )
        .unwrap(),
    ));
    let app = router(state.clone());

    let admin_call = |method: Method, path: String, body: Value| {
        let app = app.clone();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .header("authorization", format!("Bearer {ADMIN_TOKEN}"))
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), 256 * 1024).await.unwrap();
            let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, parsed)
        }
    };

    let (status, vendor) = admin_call(
        Method::POST,
        "/api/v1/admin/providers/connections".into(),
        json!({
            "name": "Perf OpenRouter",
            "adapter": "openrouter",
            "api_base": format!("http://{address}/v1"),
            "api_key": "perf-secret-key"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{vendor}");
    let vendor_id: Uuid = vendor["data"]["id"].as_str().unwrap().parse().unwrap();

    // Register commercial model WITHOUT inline vendor_models.pricing so resolution
    // exercises the production offer/platform-retail pricing path.
    let (status, model_resp) = admin_call(
        Method::POST,
        format!("/api/v1/admin/providers/connections/{vendor_id}/models"),
        json!({
            "alias": "qwen/qwen3.8-flash",
            "upstream_model": "qwen/qwen3.8-flash",
            "enabled": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{model_resp}");

    let supplier = state
        .store
        .create_provider_business("Perf supplier")
        .await
        .unwrap();
    let vendor_rev: i64 = sqlx::query_scalar("SELECT revision FROM vendors WHERE id=$1")
        .bind(vendor_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    state
        .store
        .associate_vendor_supplier(vendor_id, supplier, vendor_rev)
        .await
        .unwrap();
    let offer_rev = state
        .store
        .publish_provider_offer(
            supplier,
            &ProviderOfferInput {
                model_alias: "qwen/qwen3.8-flash".into(),
                currency: "CNY".into(),
                prompt_rate: "500000000".into(),
                completion_rate: "1500000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='qwen/qwen3.8-flash'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, auth_resp) = admin_call(
        Method::PUT,
        format!("/api/v1/admin/providers/{supplier}/offers/{offer_id}/authorization"),
        json!({"rate_revision": offer_rev}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{auth_resp}");

    // Publish a Standard Platform Retail Price in CNY (1 CNY/M prompt, 3 CNY/M completion).
    state
        .store
        .publish_retail_standard(
            RetailStandardPublication {
                model_alias: "qwen/qwen3.8-flash".into(),
                currency: "CNY".into(),
                schedule: RetailSchedule::Text(TextRetailSchedule {
                    prompt_rate: "1000000000".into(),
                    completion_rate: "3000000000".into(),
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: Vec::new(),
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Performance fixture price".into(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let org = state
        .store
        .create_organization("perf-prepaid-org")
        .await
        .unwrap();
    let scope = state
        .store
        .create_project(org, "perf-prepaid-ws")
        .await
        .unwrap();
    state
        .store
        .create_budget(scope, "CNY", 100_000_000_000)
        .await
        .unwrap();
    state
        .store
        .publish_customer_balance_grant(
            org,
            CustomerBalanceGrantPublication {
                currency: "CNY",
                amount_nanos: 50_000_000_000,
                reason: "Perf prepaid funding",
                idempotency_key: Uuid::new_v4(),
            },
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let key = state
        .store
        .issue_key(
            scope,
            "Commercial Latency Key",
            &["qwen/qwen3.8-flash".into()],
            3600,
        )
        .await
        .unwrap();

    // Ensure published registry snapshot is active before measuring.
    assert!(
        crate::vendors::publication::snapshot(&state)
            .await
            .unwrap()
            .is_some(),
        "commercial latency fixture must use published route registry"
    );

    let payload = json!({
        "model": "qwen/qwen3.8-flash",
        "messages": [{"role": "user", "content": "Say ok."}]
    })
    .to_string();

    // Warmup (includes one-time materialization and price revision publication).
    for _ in 0..5 {
        let resp = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            status,
            StatusCode::OK,
            "warmup failed: {}",
            String::from_utf8_lossy(&bytes)
        );
    }

    let measured = 30usize;
    let mut attempt_ids = Vec::with_capacity(measured);
    let mut wall_ms = Vec::with_capacity(measured);
    for _ in 0..measured {
        let started = Instant::now();
        let resp = app
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .header("authorization", format!("Bearer {}", key.token))
                    .header("content-type", "application/json")
                    .body(Body::from(payload.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let attempt_id: Uuid = resp
            .headers()
            .get("x-niu-attempt-id")
            .unwrap()
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let _ = resp.into_body().collect().await.unwrap();
        wall_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        attempt_ids.push(attempt_id);
    }

    // Flush async timing persistence and inspect recorded dispatch_ms + accounting rows.
    state.gateway_writes.shutdown().await;
    state.diagnostic_writes.close();
    state.diagnostic_writes.wait().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let dispatch_samples: Vec<i64> = sqlx::query_scalar(
        "SELECT dispatch_ms FROM request_timings WHERE attempt_id = ANY($1) AND dispatch_ms IS NOT NULL",
    )
    .bind(&attempt_ids)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        dispatch_samples.len(),
        measured,
        "every measured attempt must record dispatch_ms"
    );
    let dispatch_f64: Vec<f64> = dispatch_samples.iter().map(|&v| v as f64).collect();
    let dispatch_p50 = percentile_ms(&dispatch_f64, 0.50);
    let dispatch_p95 = percentile_ms(&dispatch_f64, 0.95);
    let wall_p50 = percentile_ms(&wall_ms, 0.50);
    let wall_p95 = percentile_ms(&wall_ms, 0.95);
    println!(
        "[perf:commercial_prepaid_dispatch] samples={measured} dispatch_p50={dispatch_p50:.2}ms dispatch_p95={dispatch_p95:.2}ms wall_p50={wall_p50:.2}ms wall_p95={wall_p95:.2}ms"
    );

    // Verify full commercial durability on every measured attempt.
    let (charged_count, offer_count, provenance_count, guardrail_count): (i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT \
                (SELECT count(*) FROM customer_activity_charges WHERE attempt_id = ANY($1) AND currency = 'CNY' AND amount_nanos = 35000), \
                (SELECT count(*) FROM provider_attempt_offers WHERE attempt_id = ANY($1)), \
                (SELECT count(*) FROM retail_text_operation_prices p JOIN attempts a ON a.operation_id = p.operation_id WHERE a.id = ANY($1)), \
                (SELECT count(*) FROM inspected_guardrail_bindings WHERE attempt_id = ANY($1))",
        )
        .bind(&attempt_ids)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(charged_count, measured as i64);
    assert_eq!(offer_count, measured as i64);
    assert_eq!(provenance_count, measured as i64);
    assert_eq!(guardrail_count, measured as i64);

    // Verify hot-path caches invalidate immediately on guardrail activation and key revocation.
    state
        .store
        .activate_workspace_guardrail(
            scope,
            0,
            &json!({
                "schema_version": 1,
                "name": "Deny all after perf check",
                "models": { "mode": "deny_all" },
                "providers": { "mode": "inherit" }
            }),
        )
        .await
        .unwrap();
    let blocked_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        blocked_resp.status(),
        StatusCode::FORBIDDEN,
        "workspace guardrail activation must invalidate cached snapshot immediately"
    );

    state.store.revoke_key(scope, key.id).await.unwrap();
    let revoked_resp = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("authorization", format!("Bearer {}", key.token))
                .header("content-type", "application/json")
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        revoked_resp.status(),
        StatusCode::UNAUTHORIZED,
        "key revocation must invalidate cached authentication immediately"
    );

    // Debug-build SLO gate: locally idle debug measures ~2-4ms P50 / ~5ms P95;
    // keep generous headroom so shared debug CI runners do not flake while
    // still catching accidental pre-dispatch round-trip regressions.
    assert!(
        dispatch_p50 < 40.0,
        "Commercial prepaid dispatch_ms P50 ({dispatch_p50:.2}ms) exceeded 40ms debug SLO"
    );
    assert!(
        dispatch_p95 < 80.0,
        "Commercial prepaid dispatch_ms P95 ({dispatch_p95:.2}ms) exceeded 80ms debug SLO"
    );

    upstream_task.abort();
}
