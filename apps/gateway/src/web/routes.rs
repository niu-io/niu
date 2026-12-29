use std::{sync::atomic::Ordering, time::Duration};

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header::CACHE_CONTROL},
    middleware::{self, Next},
    response::Response,
    routing::{any, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use tower_http::{
    compression::{CompressionLayer, Predicate},
    cors::{Any, CorsLayer},
    decompression::{DecompressionBody, RequestDecompressionLayer},
};

use crate::{error::ApiError, state::AppState};

use super::inference::{
    chat, embeddings, generate_content, images, messages, messages_count_tokens, responses,
    systemone,
};

use crate::customer_response::INFERENCE_BODY_BYTES;

#[derive(Clone, Copy, Default)]
struct CompressNonStreaming;

impl Predicate for CompressNonStreaming {
    fn should_compress<B>(&self, response: &axum::http::Response<B>) -> bool
    where
        B: axum::body::HttpBody,
    {
        if response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"))
        {
            return false;
        }
        if response
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(',')
                    .any(|directive| directive.trim().eq_ignore_ascii_case("no-transform"))
            })
        {
            return false;
        }
        true
    }
}

async fn password_response_headers(request: axum::http::Request<Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", HeaderValue::from_static("60"));
    }
    response
}

#[derive(Clone, Debug)]
pub(crate) struct RequestId(#[allow(dead_code)] pub String);

pub(crate) fn resolve_or_generate_request_id(headers: &HeaderMap) -> String {
    let mut values = headers.get_all("x-request-id").iter();
    if let Some(first) = values.next()
        && values.next().is_none()
        && let Ok(raw) = first.to_str()
    {
        let trimmed = raw.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 128
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return trimmed.to_owned();
        }
    }
    uuid::Uuid::new_v4().to_string()
}

async fn request_id_correlation(mut request: axum::http::Request<Body>, next: Next) -> Response {
    let id = resolve_or_generate_request_id(request.headers());
    if let Ok(header_value) = HeaderValue::from_str(&id) {
        request
            .headers_mut()
            .insert("x-request-id", header_value.clone());
        request.extensions_mut().insert(RequestId(id));
        let mut response = next.run(request).await;
        response.headers_mut().insert("x-request-id", header_value);
        response
    } else {
        next.run(request).await
    }
}

fn workspace_and_generation_routes(app: Router<AppState>) -> Router<AppState> {
    app.route(
        "/api/v1/workspaces/{workspace}/assets",
        get(super::workspace_assets::list)
            .post(super::workspace_assets::upload)
            .layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/assets/{asset}",
        get(super::workspace_assets::get)
            .patch(super::workspace_assets::rename)
            .delete(super::workspace_assets::delete)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/assets/{asset}/content",
        get(super::workspace_assets::content),
    )
    .route(
        "/api/v1/workspaces/{workspace}/video/intents",
        get(super::inference::video_intents::list),
    )
    .route(
        "/api/v1/workspaces/{workspace}/video/intents/{intent}",
        get(super::inference::video_intents::get)
            .put(super::inference::video_intents::save)
            .delete(super::inference::video_intents::delete)
            .layer(DefaultBodyLimit::max(64 * 1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/video/intents/{intent}/submit",
        post(super::inference::video_intents::submit),
    )
    .route(
        "/api/v1/workspaces/{workspace}/asset-group-intents",
        get(crate::admin::asset_requests::list),
    )
    .route(
        "/api/v1/workspaces/{workspace}/asset-group-intents/{intent}/request",
        get(crate::admin::asset_requests::get).delete(crate::admin::asset_requests::delete),
    )
    .route(
        "/api/v1/workspaces/{workspace}/video/draft",
        get(crate::admin::video_composer_drafts::draft)
            .put(crate::admin::video_composer_drafts::save_draft)
            .layer(DefaultBodyLimit::max(64 * 1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/chats/draft",
        get(crate::admin::chat_sessions::draft)
            .put(crate::admin::chat_sessions::save_draft)
            .layer(DefaultBodyLimit::max(24 * 1024 * 1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/chats",
        get(crate::admin::chat_sessions::list),
    )
    .route(
        "/api/v1/workspaces/{workspace}/chats/{id}/archive",
        axum::routing::put(crate::admin::chat_sessions::archive).layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/chats/{id}/export",
        get(crate::admin::chat_sessions::export),
    )
    .route(
        "/api/v1/workspaces/{workspace}/chats/{id}",
        get(crate::admin::chat_sessions::get)
            .put(crate::admin::chat_sessions::save)
            .delete(crate::admin::chat_sessions::delete)
            .layer(DefaultBodyLimit::max(24 * 1024 * 1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/tasks/{task}/refresh",
        axum::routing::post(super::inference::generations_task_actions::refresh)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/tasks/{task}/results/{kind}/refresh",
        axum::routing::post(super::inference::generations_task_actions::fresh_result)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/artifacts/{task}/{kind}/capture",
        get(super::inference::generations_artifact_captures::retrieve)
            .post(super::inference::generations_artifact_captures::capture)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/tasks",
        get(super::inference::generations_inventory::tasks),
    )
    .route(
        "/api/v1/workspaces/{workspace}/tasks/{task}",
        get(super::inference::generations_inventory::task),
    )
    .route(
        "/api/v1/workspaces/{workspace}/tasks/{task}/diagnostics",
        get(super::inference::generations_task_diagnostics::retrieve),
    )
    .route(
        "/api/v1/workspaces/{workspace}/artifacts",
        get(super::inference::generations_inventory::artifacts),
    )
    .route(
        "/api/v1/workspaces/{workspace}/artifacts/{task}/{kind}",
        get(super::inference::generations_inventory::artifact),
    )
    .route(
        "/api/v1/workspaces/{workspace}/artifacts/{task}/{kind}/content",
        get(super::inference::generations_inventory::content),
    )
    .route(
        "/api/v1/workspaces/{workspace}/sessions",
        get(super::inference::generations_sessions::list)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/sessions/{session}",
        get(super::inference::generations_sessions::get)
            .put(super::inference::generations_sessions::create)
            .patch(super::inference::generations_sessions::update)
            .layer(DefaultBodyLimit::max(65536))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/sessions/{session}/turns/{turn}",
        axum::routing::put(super::inference::generations_sessions::append)
            .delete(super::inference::generations_sessions::delete_instruction)
            .layer(DefaultBodyLimit::max(65536))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/sessions/{session}/turns/{turn}/task",
        axum::routing::put(super::inference::generations_sessions::attach)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/sessions/{session}/turns/{turn}/intent",
        axum::routing::put(super::inference::generations_sessions::bind_intent)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
}

fn guardrail_and_codex_routes(app: Router<AppState>) -> Router<AppState> {
    app.route("/auth/callback", get(crate::codex::callback))
        .route(
            "/api/v1/workspaces/{workspace}/codex-connections",
            get(crate::codex::list),
        )
        .route(
            "/api/v1/workspaces/{workspace}/codex-connections/sign-in",
            axum::routing::post(crate::codex::start),
        )
        .route(
            "/api/v1/workspaces/{workspace}/codex-connections/{id}",
            axum::routing::patch(crate::codex::set_enabled),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/detectors",
            get(crate::admin::guardrails::workspace_detectors),
        )
        .route(
            "/api/v1/admin/filters",
            get(crate::admin::filters::list_admin)
                .post(crate::admin::filters::upsert_admin)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/filters/basic",
            axum::routing::put(crate::admin::filters::set_basic_admin)
                .layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/api/v1/admin/filters/observations",
            get(crate::admin::filters::observations_admin),
        )
        .route(
            "/api/v1/admin/filters/{filter}",
            axum::routing::delete(crate::admin::filters::delete_admin),
        )
        .route(
            "/api/v1/workspaces/{workspace}/filters",
            get(crate::admin::filters::list_workspace),
        )
        .route(
            "/api/v1/workspaces/{workspace}/filters/basic",
            axum::routing::put(crate::admin::filters::set_basic_workspace)
                .layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/filters/{filter}",
            axum::routing::put(crate::admin::filters::bind_workspace)
                .delete(crate::admin::filters::unbind_workspace)
                .layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/media-detectors",
            get(crate::admin::media_detectors::list),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/image-detectors",
            get(crate::admin::guardrails::workspace_image_detectors),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/image-detectors/{detector}/preview",
            axum::routing::post(crate::admin::guardrails::image_detector_preview)
                .layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/detector-decisions",
            get(crate::admin::guardrails::detector_decisions),
        )
        .route(
            "/api/v1/guardrails/detectors/{detector}",
            get(crate::admin::guardrails::detector_description),
        )
        .route(
            "/api/v1/guardrails/detectors/{detector}/preview",
            axum::routing::post(crate::admin::guardrails::detector_preview),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/output-preview",
            axum::routing::post(crate::admin::guardrails::output_preview),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/revisions/{revision}",
            get(crate::admin::guardrails::read_revision),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/history",
            get(crate::admin::guardrails::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/guardrail/history",
            get(crate::admin::guardrails::key_history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/guardrail",
            get(crate::admin::guardrails::read_key_assignment)
                .put(crate::admin::guardrails::assign_key),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails",
            get(crate::admin::guardrails::read).put(crate::admin::guardrails::activate),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests/{attempt}/guardrails",
            get(crate::admin::guardrails::dispatch_decision),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/denials",
            get(crate::admin::guardrails::preparation_denials),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/dispatch-denials",
            get(crate::admin::guardrails::dispatch_denials),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/input-preview",
            axum::routing::post(crate::admin::guardrails::input_preview),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/preview",
            axum::routing::post(crate::admin::guardrails::preview),
        )
        .route(
            "/api/v1/workspaces/{workspace}/guardrails/rollback",
            axum::routing::post(crate::admin::guardrails::rollback),
        )
}

fn billing_and_pricing_routes(app: Router<AppState>) -> Router<AppState> {
    app.route(
        "/api/plugins/v1/mock-payments/{*path}",
        axum::routing::get(crate::payments::mock_runtime::checkout_proxy)
            .post(crate::payments::mock_runtime::checkout_proxy)
            .layer(DefaultBodyLimit::max(16384)),
    )
    .route(
        "/payments/zhifux/notify",
        axum::routing::post(crate::payments::notify).layer(DefaultBodyLimit::max(8192)),
    )
    .route(
        "/payments/epay/notify",
        get(crate::payments::epay_notify_get)
            .post(crate::payments::epay_notify_post)
            .layer(DefaultBodyLimit::max(8192)),
    )
    .route(
        "/payments/stripe/notify",
        axum::routing::post(crate::payments::stripe_notify).layer(DefaultBodyLimit::max(262144)),
    )
    .route("/api/v1/organizations/{organization}/billing/transactions",
        get(crate::billing::balance_transactions),
    )
    .route("/api/v1/organizations/{organization}/billing/topups/{order}/reconcile",
        axum::routing::post(crate::payments::reconcile),
    )
    .route("/api/v1/organizations/{organization}/billing/topups",
        get(crate::payments::topup_history).post(crate::payments::create_topup),
    )
    .route("/api/v1/organizations/{organization}/billing/payment-methods",
        get(crate::payments::payment_methods),
    )
    .route("/api/v1/organizations/{organization}/billing/topups/{order}",
        get(crate::payments::topup_status),
    )
    .route("/api/v1/organizations/{organization}/billing/entries/{entry}/reversal",
        axum::routing::post(crate::billing::balance_reversal),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/warning-threshold",
        axum::routing::put(crate::billing::balance_warning),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/policy/history",
        get(crate::billing::balance_policy_history::history),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/policy",
        axum::routing::put(crate::billing::balance_policy),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants",
        axum::routing::post(crate::billing::noncash_grants::issue)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/issued",
        get(crate::billing::noncash_grants::issued),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/{grant}",
        get(crate::billing::noncash_grants::issued_detail),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/{grant}/correction",
        axum::routing::post(crate::billing::noncash_grants::correct_unused)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/conversions",
        get(crate::billing::conversions::list)
            .post(crate::billing::conversions::convert)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/organizations/{organization}/billing/balance",
        get(crate::billing::account_balance),
    )
    .route("/api/v1/organizations/{organization}/billing/charge-reconciliation",
        get(crate::billing::charge_reconciliation),
    )
    .route("/api/v1/organizations/{organization}/billing/reservations",
        get(crate::billing::reservations::list),
    )
    .route("/api/v1/organizations/{organization}/billing/media-rates/{revision}/retire",
        axum::routing::post(crate::billing::retire_media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(1024)),
    )
    .route("/api/v1/organizations/{organization}/billing/media-rate-models",
        get(crate::billing::media_rate_models),
    )
    .route("/api/v1/organizations/{organization}/billing/media-rates/replace",
        axum::routing::post(crate::billing::replace_media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
    )
    .route("/api/v1/organizations/{organization}/billing/media-rates",
        get(crate::billing::media_rates)
            .post(crate::billing::media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
    )
    .route("/api/v1/organizations/{organization}/billing/funding/settled",
        axum::routing::post(crate::billing::settled_funding),
    )
    .route("/api/v1/admin/pricing/models",
        get(crate::billing::platform_pricing::models),
    )
    .route("/api/v1/admin/finance/position",
        get(crate::billing::commercial_position::read),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/prepare",
        axum::routing::post(crate::billing::noncash_grants::prepare)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/prepared",
        get(crate::billing::noncash_grants::prepared),
    )
    .route("/api/v1/organizations/{organization}/billing/accounts/{currency}/grants/prepared/{key}",
        get(crate::billing::noncash_grants::prepared_by_key),
    )
    .route("/api/v1/admin/customers",
        get(crate::billing::platform_accounts::list)
            .post(crate::billing::platform_accounts::onboard_customer)
            .layer(DefaultBodyLimit::max(8192)),
    )
    .route("/api/v1/admin/customers/availability",
        get(crate::billing::platform_accounts::check_customer_email_availability),
    )
    .route("/api/v1/admin/customers/{customer}",
        get(crate::billing::platform_accounts::get_customer),
    )
    .route("/api/v1/admin/customers/{customer}/status",
        axum::routing::put(crate::billing::platform_accounts::set_customer_status)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/admin/customers/{customer}/pricing",
        get(crate::billing::platform_accounts::get_customer_pricing)
            .put(crate::billing::platform_accounts::set_customer_pricing)
            .layer(axum::extract::DefaultBodyLimit::max(131072)),
    )
    .route("/api/v1/admin/customers/{customer}/pricing/{price}",
        axum::routing::delete(crate::billing::platform_accounts::reset_customer_model_pricing),
    )
    .route("/api/v1/admin/finance/summary",
        get(crate::billing::financial_summary::read),
    )
    .route("/api/v1/workspaces/{workspace}/billing/media-retail-price-enrollment",
        get(crate::billing::media_retail_enrollment::read)
            .post(crate::billing::media_retail_enrollment::publish)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/admin/providers/{supplier}/offers/{offer}/media-liability-bounds",
        get(crate::billing::media_liability::list)
            .post(crate::billing::media_liability::publish)
            .layer(axum::extract::DefaultBodyLimit::max(16384)),
    )
    .route("/api/v1/admin/providers/{supplier}/offers/{offer}/media-liability-bounds/{revision}/retire",
        axum::routing::post(crate::billing::media_liability::retire)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/workspaces/{workspace}/billing/retail-price-enrollment",
        get(crate::billing::retail_pricing::enrollment)
            .post(crate::billing::retail_pricing::enroll_text)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/admin/pricing/customers",
        get(crate::billing::retail_pricing::customers),
    )
    .route("/api/v1/admin/pricing/standard-prices/models",
        get(crate::billing::retail_pricing::registered_models),
    )
    .route("/api/v1/admin/pricing/standard-prices",
        get(crate::billing::retail_pricing::list)
            .post(crate::billing::retail_pricing::publish_standard)
            .layer(axum::extract::DefaultBodyLimit::max(65536)),
    )
    .route("/api/v1/admin/pricing/standard-prices/{price}/promotions",
        get(crate::billing::retail_pricing::promotions)
            .post(crate::billing::retail_pricing::publish_promotion)
            .layer(axum::extract::DefaultBodyLimit::max(65536)),
    )
    .route("/api/v1/admin/pricing/standard-prices/{price}/promotions/{promotion}/retire",
        axum::routing::post(crate::billing::retail_pricing::retire_promotion)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/admin/pricing/standard-prices/{price}/history",
        get(crate::billing::retail_pricing::history),
    )
    .route("/api/v1/admin/pricing/standard-prices/{price}/preview",
        get(crate::billing::retail_pricing::preview),
    )
    .route("/api/v1/admin/pricing/targets",
        get(crate::billing::platform_pricing::targets),
    )
    .route("/api/v1/admin/pricing/organizations/{organization}/workspaces/{project}/tariffs",
        get(crate::billing::platform_pricing::tariffs),
    )
    .route(
        "/api/v1/workspaces/{workspace}/billing",
        get(crate::billing::overview),
    )
    .route("/api/v1/workspaces/{workspace}/billing/tariffs/{model}/history",
        get(crate::billing::tariff_history),
    )
    .route("/api/v1/admin/pricing/organizations/{organization}/workspaces/{project}/tariffs/{model}/history",
        get(crate::billing::platform_tariff_history),
    )
    .route("/api/v1/workspaces/{workspace}/billing/tariffs",
        axum::routing::post(crate::billing::tariff),
    )
    .route("/api/v1/workspaces/{workspace}/billing/invoices",
        get(crate::billing::invoice_history::list).post(crate::billing::issue),
    )
    .route("/api/v1/workspaces/{workspace}/billing/invoices/{invoice}",
        get(crate::billing::lines),
    )
    .route("/api/v1/workspaces/{workspace}/billing/invoices/{invoice}/payment",
        axum::routing::post(crate::billing::payment),
    )
}

fn provider_and_platform_routes(app: Router<AppState>) -> Router<AppState> {
    app.route(
        "/api/v1/admin/providers/{provider}/media-rates/{revision}/retire",
        axum::routing::post(crate::providers::retire_media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/admin/providers/{provider}/media-offer-models",
        get(crate::providers::media_offer_models),
    )
    .route(
        "/api/v1/admin/providers/{provider}/media-offers",
        axum::routing::post(crate::providers::publish_media_offer)
            .layer(axum::extract::DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/providers/{provider}/media-rate-models",
        get(crate::providers::media_rate_models),
    )
    .route(
        "/api/v1/admin/providers/{provider}/media-rates/replace",
        axum::routing::post(crate::providers::replace_media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
    )
    .route(
        "/api/v1/admin/providers/{provider}/media-rates",
        get(crate::providers::media_rates)
            .post(crate::providers::media_rate)
            .layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
    )
    .route(
        "/api/v1/admin/providers/memberships",
        get(crate::providers::memberships),
    )
    .route("/api/v1/public/currency", get(crate::currency::read))
    .route(
        "/api/v1/admin/currency",
        get(crate::currency::read).put(crate::currency::save),
    )
    .route("/api/v1/public/policies", get(crate::policies::public))
    .route(
        "/api/v1/admin/policies",
        get(crate::policies::read)
            .put(crate::policies::save)
            .layer(DefaultBodyLimit::max(48 * 1024)),
    )
    .route("/api/v1/public/branding", get(crate::branding::public))
    .route(
        "/api/v1/admin/branding",
        get(crate::branding::read)
            .put(crate::branding::save)
            .layer(DefaultBodyLimit::max(450000)),
    )
    .route(
        "/api/v1/admin/payments/bank",
        get(crate::payments::bank::read)
            .put(crate::payments::bank::save)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/bank",
        get(crate::payments::bank::customer),
    )
    .route(
        "/api/v1/admin/payments/integrations",
        get(crate::payments::integrations),
    )
    .route(
        "/api/v1/payments/readiness",
        get(crate::payments::readiness::read),
    )
    .route(
        "/api/v1/admin/payments/stripe/verification",
        get(crate::payments::readiness::stripe_verification)
            .post(crate::payments::readiness::verify_stripe_account),
    )
    .route(
        "/api/v1/payments/environment",
        get(crate::payments::mock_runtime::environment),
    )
    .route(
        "/api/v1/admin/payments/mock",
        get(crate::payments::mock_runtime::read)
            .put(crate::payments::mock_runtime::save)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/admin/payments/epay",
        get(crate::payments::read_configuration_api)
            .put(crate::payments::save_configuration_api)
            .layer(DefaultBodyLimit::max(16384)),
    )
    .route(
        "/api/v1/admin/finance/recovery",
        get(crate::financial_recovery::diagnostics),
    )
    .route(
        "/api/v1/admin/configuration",
        get(crate::providers::platform_configuration),
    )
    .route("/api/v1/admin/units", get(crate::customer_units::read))
    .route(
        "/api/v1/admin/units/mode",
        get(crate::customer_units::mode_preview)
            .put(crate::customer_units::publish_mode)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/units/mode/previews",
        post(crate::customer_units::prepare_mode).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/units/mode/previews/{preview}",
        get(crate::customer_units::read_mode_preview),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/quotes",
        post(crate::customer_units::prepare_quote).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units",
        get(crate::customer_units::balance),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units/grants",
        post(crate::customer_units::issue_grant).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units/charges/{attempt}/refunds",
        post(crate::customer_units::refund_charge).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals",
        get(crate::customer_units::preview_purchase_reversal)
            .post(crate::customer_units::reverse_purchase)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/receipt",
        post(crate::customer_units::record_purchase_refund_receipt)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/unfreeze",
        post(crate::customer_units::unfreeze_failed_purchase_refund)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/organizations/{organization}/billing/quotes/{quote}",
        get(crate::customer_units::read_quote),
    )
    .route(
        "/api/v1/admin/units/tariffs",
        get(crate::customer_units::read_text_tariff)
            .post(crate::customer_units::publish_text_tariff)
            .layer(DefaultBodyLimit::max(32768)),
    )
    .route(
        "/api/v1/admin/units/media/tariffs",
        get(crate::customer_units::list_media_tariffs)
            .post(crate::customer_units::publish_media_tariff)
            .layer(DefaultBodyLimit::max(16384)),
    )
    .route(
        "/api/v1/admin/units/definitions",
        post(crate::customer_units::publish_definition).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/units/rules",
        post(crate::customer_units::publish_rule).layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/providers/{provider}/configuration-usage",
        get(crate::supplier_configuration_usage::read),
    )
    .route(
        "/api/v1/admin/providers/{provider}/integration",
        get(crate::provider_integrations::read_provider)
            .put(crate::provider_integrations::save_provider)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/providers/connections/{id}/integration",
        get(crate::provider_integrations::read_vendor)
            .put(crate::provider_integrations::save_vendor)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/providers/{provider}",
        get(crate::providers::profile)
            .patch(crate::providers::rename)
            .delete(crate::providers::delete)
            .layer(DefaultBodyLimit::max(16384)),
    )
    .route(
        "/api/v1/admin/providers/presets",
        get(crate::providers::presets),
    )
    .route(
        "/api/v1/admin/providers/{provider}/metadata",
        get(crate::providers::adapter_metadata),
    )
    .route(
        "/api/v1/admin/providers/{provider}/prices",
        get(crate::vendors::price_sources::get).post(crate::vendors::price_sources::save),
    )
    .route(
        "/api/v1/admin/providers/{provider}/pricing",
        get(crate::providers::adapter_pricing).post(crate::providers::capture_adapter_pricing),
    )
    .route(
        "/api/v1/admin/providers/{provider}/pricing/history",
        get(crate::providers::price_history),
    )
    .route(
        "/api/v1/admin/providers/{provider}/pricing/{revision}",
        get(crate::providers::price_evidence),
    )
    .route(
        "/api/v1/admin/providers/{provider}/estimate",
        post(crate::providers::estimate_pricing).layer(DefaultBodyLimit::max(16384)),
    )
    .route(
        "/api/v1/admin/providers",
        get(crate::providers::list).post(crate::providers::create),
    )
    .route(
        "/api/v1/admin/providers/{provider}/members",
        get(crate::providers::members),
    )
    .route(
        "/api/v1/admin/providers/{provider}/members/{operator}",
        axum::routing::put(crate::providers::set_member),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers",
        get(crate::providers::offers).post(crate::providers::publish_offer),
    )
    .route(
        "/api/v1/admin/providers/{provider}/earnings",
        get(crate::providers::earning_history),
    )
    .route(
        "/api/v1/admin/providers/{provider}/settlements",
        get(crate::providers::settlement_history).post(crate::providers::record_settlement),
    )
    .route(
        "/api/v1/admin/providers/{provider}/settlements/preview",
        get(crate::providers::preview_settlement),
    )
    .route(
        "/api/v1/admin/providers/{provider}/administration",
        get(crate::providers::administration_dashboard),
    )
    .route(
        "/api/v1/admin/providers/{provider}/dashboard",
        get(crate::providers::dashboard),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers/{offer}",
        axum::routing::patch(crate::providers::set_offer),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers/{offer}/revisions",
        get(crate::providers::offer_history),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers/{offer}/revisions/{revision}",
        get(crate::providers::offer_revision),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers/{offer}/authorization",
        axum::routing::put(crate::providers::authorize_offer),
    )
    .route(
        "/api/v1/admin/providers/{provider}/offers/{offer}/authorization/{authorization}",
        axum::routing::delete(crate::providers::revoke_offer_authorization),
    )
}

fn auth_and_operator_routes(app: Router<AppState>) -> Router<AppState> {
    app.route(
        "/api/v1/admin/administrators",
        get(crate::admin::administrators::list_administrators)
            .post(crate::admin::administrators::grant_administrator)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/administrators/{operator}",
        axum::routing::put(crate::admin::administrators::update_administrator)
            .delete(crate::admin::administrators::revoke_administrator)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/members/{operator}/role",
        get(crate::admin::member_administration)
            .put(crate::admin::set_member_administration)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/session/role",
        axum::routing::put(crate::admin::update_session_role)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/session/organization",
        axum::routing::put(crate::admin::switch_session_organization)
            .layer(DefaultBodyLimit::max(1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/session/memberships",
        axum::routing::post(crate::admin::claim_session_membership)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/session/invitations",
        axum::routing::post(super::invitations::accept_invitation)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/organizations/{organization}/invitations",
        get(super::invitations::list_invitations)
            .post(super::invitations::create_invitation)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/invitations/preview",
        axum::routing::post(super::invitations::preview_invitation)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/invitations/{invitation}",
        axum::routing::delete(super::invitations::cancel_invitation)
            .layer(DefaultBodyLimit::max(1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/session",
        get(crate::admin::current_session)
            .patch(crate::admin::patch_session)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/profile",
        get(crate::admin::profile::profile)
            .put(crate::admin::profile::update_profile)
            .layer(DefaultBodyLimit::max(180000))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/preferences",
        get(crate::admin::preferences::preferences)
            .put(crate::admin::preferences::update_preferences)
            .layer(DefaultBodyLimit::max(1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/password",
        axum::routing::put(crate::admin::passwords::change_password)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/public/config",
        get(crate::admin::passwords::public_config)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/config",
        get(crate::admin::passwords::configuration)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/oauth/{provider}/start",
        get(crate::admin::oauth::start).layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/oauth/{provider}/callback",
        get(crate::admin::oauth::callback).layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/setup",
        axum::routing::post(crate::admin::passwords::complete_installation_setup)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/browser/demo",
        axum::routing::post(crate::admin::passwords::browser_demo_login)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/browser/login",
        axum::routing::post(crate::admin::passwords::browser_login)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/browser/token",
        axum::routing::post(crate::admin::browser_tokens::exchange)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/browser/logout",
        axum::routing::post(crate::admin::passwords::browser_logout)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/logout",
        axum::routing::post(crate::admin::passwords::logout)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/login",
        axum::routing::post(crate::admin::passwords::login)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/registrations",
        axum::routing::post(crate::admin::registrations::submit)
            .layer(DefaultBodyLimit::max(8192))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/registration",
        get(crate::admin::registrations::read_policy)
            .put(crate::admin::registrations::save_policy)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/registrations",
        get(crate::admin::registrations::list)
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/registrations/{registration}/approve",
        axum::routing::post(crate::admin::registrations::approve)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/admin/registrations/{registration}/reject",
        axum::routing::post(crate::admin::registrations::reject)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/members/{operator}/password",
        get(crate::admin::passwords::password_configuration)
            .put(crate::admin::passwords::set_password)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/members/{operator}/password/reset",
        axum::routing::post(crate::admin::passwords::issue_password_reset)
            .layer(DefaultBodyLimit::max(1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/password/forgot",
        axum::routing::post(crate::admin::passwords::forgot_password)
            .layer(DefaultBodyLimit::max(1024))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/auth/password/reset",
        axum::routing::post(crate::admin::passwords::reset_password)
            .layer(DefaultBodyLimit::max(4096))
            .layer(middleware::from_fn(password_response_headers)),
    )
    .route(
        "/api/v1/setup/default-workspace",
        axum::routing::post(crate::admin::default_workspace),
    )
    .route(
        "/api/v1/organizations/{organization}",
        get(crate::admin::organization_route)
            .patch(crate::admin::rename_organization)
            .layer(DefaultBodyLimit::max(1024)),
    )
    .route(
        "/api/v1/organizations",
        get(crate::admin::organizations).post(crate::admin::organization),
    )
    .route(
        "/api/v1/workspaces/{workspace}",
        get(crate::admin::workspace_route)
            .patch(crate::admin::workspace_aliases::rename)
            .delete(crate::admin::workspace_aliases::delete),
    )
    .route(
        "/api/v1/workspaces/{workspace}/status",
        axum::routing::put(crate::admin::set_workspace_status).layer(DefaultBodyLimit::max(4096)),
    )
    .route("/api/v1/credits", get(admin_credits))
    .route(
        "/api/v1/workspaces",
        get(crate::admin::workspaces).post(crate::admin::create_workspace),
    )
    .route(
        "/api/v1/workspaces/{workspace}/incidents",
        get(crate::admin::connection_incidents::workspace_list),
    )
    .route(
        "/api/v1/workspaces/{workspace}/keys",
        get(crate::admin::workspace_aliases::list_keys)
            .post(crate::admin::workspace_aliases::create_key)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/keys/{key}",
        get(crate::admin::workspace_aliases::get_key)
            .patch(crate::admin::workspace_aliases::update_key)
            .delete(crate::admin::workspace_aliases::revoke_key)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/api/v1/workspaces/{workspace}/keys/lookup/{reference}",
        get(crate::admin::workspace_aliases::lookup_key),
    )
    .route(
        "/api/v1/workspaces/{workspace}/keys/requests/{request}",
        get(crate::admin::workspace_aliases::key_request_status),
    )
    .route(
        "/api/v1/workspaces/{workspace}/keys/{key}/rotate",
        axum::routing::post(crate::admin::workspace_aliases::rotate_key)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/admin/audit",
        get(crate::admin::platform_audit::events),
    )
    .route(
        "/api/v1/members",
        get(crate::admin::operators).post(crate::admin::create_operator),
    )
    .route(
        "/api/v1/members/{operator}",
        axum::routing::delete(crate::admin::revoke_operator)
            .patch(super::operator_roles::update_operator_role)
            .layer(DefaultBodyLimit::max(4096)),
    )
    .route(
        "/api/v1/members/{operator}/sessions",
        get(crate::admin::operator_sessions).post(crate::admin::create_operator_session),
    )
    .route(
        "/api/v1/members/{operator}/events",
        get(crate::admin::operator_events),
    )
    .route(
        "/api/v1/members/{operator}/sessions/{session}",
        axum::routing::delete(crate::admin::revoke_operator_session),
    )
}

fn api_cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
            Method::HEAD,
        ])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::header::CONTENT_ENCODING,
            axum::http::header::ACCEPT,
            HeaderName::from_static("x-niu-api-key"),
            HeaderName::from_static("x-api-key"),
            HeaderName::from_static("x-goog-api-key"),
            HeaderName::from_static("anthropic-version"),
            HeaderName::from_static("anthropic-beta"),
            HeaderName::from_static("x-niu-task-id"),
            HeaderName::from_static("x-niu-log-payloads"),
            HeaderName::from_static("x-niu-evaluation"),
            HeaderName::from_static("x-niu-routing-context"),
            HeaderName::from_static("x-niu-request-id"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("http-referer"),
            HeaderName::from_static("x-title"),
            HeaderName::from_static("mcp-protocol-version"),
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("x-niu-mcp-toolsets"),
        ])
        .expose_headers([
            axum::http::header::RETRY_AFTER,
            axum::http::header::WWW_AUTHENTICATE,
            HeaderName::from_static("mcp-protocol-version"),
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("x-niu-request-id"),
            HeaderName::from_static("x-niu-operation-id"),
            HeaderName::from_static("x-niu-attempt-id"),
            HeaderName::from_static("x-niu-generation-id"),
            HeaderName::from_static("x-niu-billing-currency"),
            HeaderName::from_static("x-niu-cost-currency"),
            HeaderName::from_static("x-niu-cost-nanos"),
            HeaderName::from_static("x-niu-model"),
            HeaderName::from_static("x-niu-error-code"),
            HeaderName::from_static("x-ratelimit-limit-requests"),
            HeaderName::from_static("x-ratelimit-remaining-requests"),
            HeaderName::from_static("x-ratelimit-reset-requests"),
            HeaderName::from_static("x-ratelimit-limit-tokens"),
            HeaderName::from_static("x-ratelimit-remaining-tokens"),
            HeaderName::from_static("x-ratelimit-reset-tokens"),
            HeaderName::from_static("x-ratelimit-limit-concurrency"),
            HeaderName::from_static("x-ratelimit-remaining-concurrency"),
        ])
        .max_age(Duration::from_secs(3600))
}

fn media_and_inference_routes(app: Router<AppState>) -> Router<AppState> {
    app.route(
        "/v1/media/image-ingestions",
        get(super::image_ingestions::list),
    )
    .route(
        "/v1/media/image-ingestions/{id}/readiness/{read_id}",
        get(super::image_readiness::status).post(super::image_readiness::refresh),
    )
    .route(
        "/v1/media/image-sources",
        axum::routing::post(super::image_source_uploads::prepare)
            .layer(DefaultBodyLimit::max(12 * 1024 * 1024 + 1024)),
    )
    .route(
        "/v1/media/image-sources/{id}",
        axum::routing::delete(super::image_source_uploads::erase),
    )
    .route(
        "/v1/media/image-ingestions/{id}/dispatch",
        axum::routing::post(super::image_ingestions::dispatch),
    )
    .route(
        "/v1/media/image-ingestions/{id}",
        get(super::image_ingestions::read)
            .put(super::image_ingestions::prepare)
            .delete(super::image_ingestions::revoke),
    )
    .route(
        "/v1/media/sources/{token}",
        get(super::image_sources::read).head(super::image_sources::reject_head),
    )
    .route("/catalog/v1/models", get(catalog_models))
    .route("/v1/models", get(public_models))
    .route("/v1/models/{*id}", get(public_model_by_id))
    .route("/v1/key", get(inspect_key))
    .route("/v1/auth/key", get(inspect_auth_key))
    .route("/v1/credits", get(key_credits))
    .route("/v1/generations", get(list_generations))
    .route("/v1/generations/{id}", get(get_generation))
    .route("/v1/generation", get(get_generation_by_query))
    .route(
        "/v1/media/capabilities",
        get(super::provider_capabilities::discover),
    )
    .route(
        "/v1/media/verifications",
        get(super::provider_verification::list)
            .post(super::provider_verification::create)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/verifications/{id}",
        get(super::provider_verification::get).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/verifications/{id}/refresh",
        post(super::provider_verification::refresh).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/verifications/{id}/link",
        get(super::provider_verification::link).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/groups",
        get(super::provider_assets::list_groups)
            .post(super::provider_assets::create_group)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/groups/{id}",
        get(super::provider_assets::get_group)
            .patch(super::provider_assets::update_group)
            .delete(super::provider_assets::delete_group)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/groups/{id}/refresh",
        post(super::provider_assets::refresh_group).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/assets",
        get(super::provider_assets::list_assets)
            .post(super::provider_assets::create_asset)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/assets/{id}",
        get(super::provider_assets::get_asset)
            .patch(super::provider_assets::rename_asset)
            .delete(super::provider_assets::delete_asset)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/assets/{id}/refresh",
        post(super::provider_assets::refresh_asset).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations",
        get(super::provider_assets::list_operations).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations/prepare",
        post(super::provider_assets::prepare_operation).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations/{id}/dispatch",
        post(super::provider_assets::dispatch_operation).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations/{id}/cancel",
        post(super::provider_assets::cancel_operation).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations/by-idempotency/{id}",
        get(super::provider_assets::get_operation_by_idempotency)
            .layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/media/operations/{id}",
        get(super::provider_assets::get_operation).layer(DefaultBodyLimit::max(16 * 1024)),
    )
    .route(
        "/v1/video/models",
        get(super::inference::video_models::models),
    )
    .route(
        "/v1/video/estimate",
        axum::routing::post(super::inference::video::estimate)
            .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
    )
    .route(
        "/v1/video/jobs",
        get(super::inference::video::history)
            .post(super::inference::video::create)
            .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
    )
    .route(
        "/v1/video/jobs/{id}/timings",
        get(super::inference::video::timings),
    )
    .route(
        "/v1/video/jobs/{id}/billing",
        get(super::inference::video::billing),
    )
    .route(
        "/v1/video/jobs/{id}/observations",
        get(super::inference::video_observations::observations),
    )
    .route(
        "/v1/video/jobs/{id}/refresh",
        axum::routing::post(super::inference::video::refresh),
    )
    .route(
        "/v1/video/jobs/{id}/results/{kind}/refresh",
        post(super::inference::video_results::retrieve_fresh),
    )
    .route(
        "/v1/video/jobs/{id}/results/{kind}",
        get(super::inference::video_results::retrieve),
    )
    .route(
        "/v1/video/jobs/{id}/results",
        get(super::inference::video_results::availability)
            .delete(super::inference::video_results::delete),
    )
    .route("/v1/video/jobs/{id}", get(super::inference::video::status))
    .route("/v1beta/models", get(gemini_models))
    .route(
        "/v1beta/models/{*model_action}",
        get(gemini_model_by_id)
            .post(generate_content)
            .layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/messages",
        post(messages).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/messages/count_tokens",
        post(messages_count_tokens).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/chat/completions",
        axum::routing::post(chat).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/responses",
        axum::routing::post(responses).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/embeddings",
        axum::routing::post(embeddings).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/systemone",
        axum::routing::post(systemone).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/images/generations",
        post(images).layer(DefaultBodyLimit::max(INFERENCE_BODY_BYTES)),
    )
    .route(
        "/v1/decisions",
        post(super::decisions::create).layer(DefaultBodyLimit::max(64 * 1024)),
    )
}

fn vendor_and_observability_routes(app: Router<AppState>) -> Router<AppState> {
    app.route("/api/v1/models", get(admin_models))
        .route(
            "/api/v1/workspaces/{workspace}/media/asset-operation-models",
            get(super::provider_assets::historical_models),
        )
        .route(
            "/api/v1/workspaces/{workspace}/media/operations",
            get(super::provider_assets::list_historical_operations)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/media/operations/{id}",
            get(super::provider_assets::get_historical_operation)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/media/operations/by-idempotency/{id}",
            get(super::provider_assets::get_historical_operation_by_idempotency)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/media/operations/{id}/cancel",
            post(super::provider_assets::cancel_historical_operation)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{vendor}/cooldown",
            get(crate::admin::vendor_cooldown::read).delete(crate::admin::vendor_cooldown::clear),
        )
        .route(
            "/api/v1/admin/providers/connections/{vendor}/incidents",
            get(crate::admin::connection_incidents::list),
        )
        .route(
            "/api/v1/admin/incidents",
            get(crate::admin::connection_incidents::platform_list),
        )
        .route(
            "/api/v1/admin/incidents/{incident}/connection",
            get(crate::admin::connection_incidents::resolve_connection),
        )
        .route(
            "/api/v1/admin/providers/connections/{vendor}/request-rate-limit",
            get(crate::admin::vendor_request_rate::read)
                .put(crate::admin::vendor_request_rate::write),
        )
        .route(
            "/api/v1/admin/providers/connections/{vendor}/request-rate-limit/history",
            get(crate::admin::vendor_request_rate::history),
        )
        .route(
            "/api/v1/admin/overview",
            get(crate::admin::overview::get),
        )
        .route(
            "/api/v1/admin/requests",
            get(crate::admin::overview::list_requests),
        )
        .route(
            "/api/v1/admin/requests/{reference}",
            get(crate::admin::overview::request_evidence),
        )
        .route(
            "/api/v1/admin/workspaces/{workspace}/limits",
            get(crate::admin::workspace_spending::admin_list),
        )
        .route(
            "/api/v1/admin/workspaces/{workspace}/limits/{currency}",
            axum::routing::put(crate::admin::workspace_spending::admin_write)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/admin/providers/connections",
            get(crate::vendors::list).post(crate::vendors::create),
        )
        .route(
            "/api/v1/admin/providers/connections/onboard",
            post(crate::vendors::onboard),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/onboarding",
            get(crate::vendors::onboarding_state),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/verify",
            post(crate::vendors::start_verify_credential),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/rotate",
            post(crate::vendors::start_rotate_candidate),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/rotate/{job_id}/confirm",
            post(crate::vendors::confirm_rotate_candidate),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/rotate/{job_id}/cancel",
            post(crate::vendors::cancel_rotate_candidate),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/impact",
            get(crate::vendors::pause_impact),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/pause",
            post(crate::vendors::pause_credential),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/resume",
            post(crate::vendors::resume_credential),
        )
        .route(
            "/api/v1/admin/routing",
            axum::routing::get(crate::vendors::route_pools::collection)
                .put(crate::vendors::route_pools::put),
        )
        .route(
            "/api/v1/admin/routing/index",
            axum::routing::get(crate::vendors::route_pools::index),
        )
        .route(
            "/api/v1/admin/routing/{reference}",
            axum::routing::get(crate::vendors::route_pools::member),
        )
        .route(
            "/api/v1/admin/routing/{reference}/history",
            axum::routing::get(crate::vendors::route_pools::member_history),
        )
        .route(
            "/api/v1/admin/routing/{reference}/preview",
            axum::routing::post(crate::vendors::route_pools::member_preview),
        )
        .route(
            "/api/v1/admin/routing/{reference}/audit",
            axum::routing::get(crate::vendors::route_pools::member_audit),
        )
        .route(
            "/api/v1/admin/routing/history",
            axum::routing::get(crate::vendors::route_pools::history),
        )
        .route(
            "/api/v1/admin/routing/registry",
            get(crate::vendors::publication::status),
        )
        .route(
            "/api/v1/admin/providers/agreements/parse",
            axum::routing::post(crate::vendors::agreements::parse_expression)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/{id}/agreements",
            get(crate::vendors::agreements::list)
                .post(crate::vendors::agreements::upsert)
                .layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/{id}/agreements/{agreement_id}/cancel",
            axum::routing::post(crate::vendors::agreements::cancel)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/admin/providers/{id}/breakdowns",
            get(crate::vendors::agreements::settlement_breakdowns),
        )
        .route(
            "/api/v1/admin/providers/attempts/{attempt_id}/reconcile",
            axum::routing::post(crate::vendors::agreements::reconcile_attempt)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/admin/providers/openrouter/endpoints",
            get(crate::vendors::agreements::openrouter_endpoints),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}",
            axum::routing::put(crate::vendors::update)
                .patch(crate::vendors::rename_connection_alias),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/retire",
            axum::routing::post(crate::vendors::retire),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/supplier",
            get(crate::vendors::supplier).put(crate::vendors::associate_supplier),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management",
            get(crate::vendors::asset_management_configuration)
                .put(crate::vendors::configure_asset_management)
                .delete(crate::vendors::revoke_asset_management)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/authorizations",
            get(crate::vendors::asset_authorizations::list)
                .post(crate::vendors::asset_authorizations::create)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/authorizations/{authorization}",
            axum::routing::delete(crate::vendors::asset_authorizations::revoke),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/lookups/{lookup}",
            get(crate::vendors::asset_lookups::get_result)
                .delete(crate::vendors::asset_lookups::delete_result),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/lookups",
            get(crate::vendors::asset_lookups::history)
                .post(crate::vendors::asset_lookups::lookup)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/listings",
            get(crate::vendors::asset_listings::history)
                .post(crate::vendors::asset_listings::list)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/listings/{listing}",
            get(crate::vendors::asset_listings::get_result)
                .delete(crate::vendors::asset_listings::delete_result),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-reads/{read}",
            get(crate::vendors::asset_reads::get_result)
                .delete(crate::vendors::asset_reads::delete_result),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-reads",
            get(crate::vendors::asset_reads::history)
                .post(crate::vendors::asset_reads::read)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-updates/{update}",
            axum::routing::delete(crate::vendors::asset_updates::delete_patch),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-updates/{update}/reconcile",
            axum::routing::post(crate::vendors::asset_updates::reconcile)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-updates/{update}/dispatch",
            axum::routing::post(crate::vendors::asset_updates::dispatch)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-deletion-consents/{consent}/dispatch",
            axum::routing::post(crate::vendors::asset_deletions::dispatch)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-deletion-consents",
            axum::routing::post(crate::vendors::asset_deletions::prepare)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-deletion-consents/{consent}",
            get(crate::vendors::asset_deletions::read)
                .delete(crate::vendors::asset_deletions::revoke),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/group-updates",
            get(crate::vendors::asset_updates::history)
                .post(crate::vendors::asset_updates::prepare)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/asset-management/groups",
            axum::routing::post(crate::vendors::asset_groups::create)
                .layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/personal-owner",
            axum::routing::put(crate::vendors::assign_personal_owner),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/models",
            get(crate::vendors::list_models).post(crate::vendors::upsert_model),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/import",
            post(crate::vendors::import_models),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/catalog",
            get(crate::vendors::catalog).post(crate::vendors::refresh_catalog),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/check",
            axum::routing::post(crate::vendors::check_model),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/recovery",
            axum::routing::put(crate::vendors::set_rate_recovery),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/health",
            get(crate::vendors::list_model_health)
                .post(crate::vendors::probe_model_health)
                .delete(crate::vendors::clear_model_health),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/expenses",
            get(crate::vendors::probe_receipts::list),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile",
            axum::routing::post(crate::vendors::probe_receipts::reconcile)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/admin/providers/connections/{id}/protocols",
            axum::routing::post(crate::vendors::qualify_model_protocols),
        )
        .route(
            "/api/v1/workspaces/{workspace}/spending-limit",
            get(crate::admin::workspace_spending::list),
        )
        .route(
            "/api/v1/workspaces/{workspace}/spending-limit/{currency}",
            get(crate::admin::workspace_spending::read)
                .put(crate::admin::workspace_spending::write),
        )
        .route(
            "/api/v1/workspaces/{workspace}/spending-limit/{currency}/history",
            get(crate::admin::workspace_spending::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/units/limit",
            get(crate::customer_units::read_workspace_limit)
                .put(crate::customer_units::write_workspace_limit)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/units/limit/history",
            get(crate::customer_units::workspace_limit_history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/units/limit",
            get(crate::customer_units::read_key_limit)
                .put(crate::customer_units::write_key_limit)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/units/limit/history",
            get(crate::customer_units::key_limit_history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests/{attempt}/usage-reconciliation",
            get(crate::billing::usage_reconciliation::get)
                .post(crate::billing::usage_reconciliation::reconcile),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests/{attempt}/payloads",
            get(crate::admin::request_payloads::get).delete(crate::admin::request_payloads::delete),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests/{attempt}",
            get(crate::admin::gateway_request),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests",
            get(crate::admin::gateway_activity),
        )
        .route(
            "/api/v1/workspaces/{workspace}/requests/export",
            get(crate::admin::request_exports::csv),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/spending-limit",
            get(crate::admin::key_spending::list),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/spending-limit/{currency}",
            axum::routing::put(crate::admin::key_spending::write)
                .layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/spending-limit/{currency}/history",
            get(crate::admin::key_spending::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/ip-policy",
            get(crate::admin::key_ip::read)
                .put(crate::admin::key_ip::write)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/ip-policy/history",
            get(crate::admin::key_ip::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/request-rate-limit",
            get(crate::admin::key_request_rate::read)
                .put(crate::admin::key_request_rate::write)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/request-rate-limit/history",
            get(crate::admin::key_request_rate::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/token-usage-window",
            get(crate::admin::key_request_rate::usage),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/concurrency-limit",
            get(crate::admin::key_concurrency::read)
                .put(crate::admin::key_concurrency::write)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/concurrency-limit/history",
            get(crate::admin::key_concurrency::history),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/capacity",
            get(crate::admin::key_concurrency::capacity),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/token-rate-limit",
            get(crate::admin::key_token_rate::read)
                .put(crate::admin::key_token_rate::write)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/api/v1/workspaces/{workspace}/keys/{key}/token-rate-limit/history",
            get(crate::admin::key_token_rate::history),
        )
        .route("/api/v1/admin/metrics", get(admin_metrics))
        .route(
            "/api/v1/admin/plugins/outbox/deliver",
            axum::routing::post(crate::enterprise::deliver_outbox),
        )
}

pub(crate) fn router(state: AppState) -> Router {
    let enterprise_enabled = state.enterprise.is_some();
    let app = Router::new();
    let app = workspace_and_generation_routes(app);
    let app = guardrail_and_codex_routes(app);
    let app = billing_and_pricing_routes(app);
    let app = provider_and_platform_routes(app);
    let app = auth_and_operator_routes(app);
    let app = app.merge(
        Router::new()
            .route(
                "/api/v1/workspaces/{workspace}/routing",
                get(super::workspace_review::pools),
            )
            .route(
                "/api/v1/workspaces/{workspace}/routing/preview",
                post(super::workspace_review::preview_pool),
            )
            .route(
                "/api/v1/workspaces/{workspace}/routing/{slug}",
                get(super::workspace_review::pool)
                    .put(super::workspace_review::put_pool)
                    .delete(super::workspace_review::delete_pool),
            )
            .route(
                "/api/v1/workspaces/{workspace}/routing/{slug}/history",
                get(super::workspace_review::pool_history),
            )
            .route(
                "/api/v1/workspaces/{workspace}/routing/{slug}/selections",
                get(super::workspace_review::pool_selections),
            )
            .route(
                "/api/v1/workspaces/{workspace}/events",
                get(super::workspace_review::subscriptions),
            )
            .route(
                "/api/v1/workspaces/{workspace}/events/{slug}",
                get(super::workspace_review::subscription)
                    .delete(super::workspace_review::delete_subscription),
            )
            .route(
                "/api/v1/workspaces/{workspace}/events/{slug}/deliveries",
                get(super::workspace_review::deliveries),
            )
            .route(
                "/api/v1/workspaces/{workspace}/evaluations",
                get(super::workspace_review::evaluations),
            )
            .route(
                "/api/v1/workspaces/{workspace}/evaluations/{slug}",
                get(super::workspace_review::evaluation)
                    .put(super::workspace_review::put_evaluation)
                    .delete(super::workspace_review::delete_evaluation),
            )
            .route(
                "/api/v1/workspaces/{workspace}/evaluations/{slug}/runs",
                get(super::workspace_review::runs),
            )
            .route(
                "/api/v1/workspaces/{workspace}/evaluations/{slug}/runs/{run}",
                get(super::workspace_review::run),
            )
            .route(
                "/api/v1/workspaces/{workspace}/evaluations/{slug}/compare",
                get(super::workspace_review::compare),
            )
            .layer(DefaultBodyLimit::max(65536))
            .layer(middleware::from_fn(password_response_headers)),
    );

    let api_key_management_routes = Router::new()
        .route("/v1/evaluations", get(super::workspace_evaluations::list))
        .route(
            "/v1/evaluations/fingerprint",
            post(super::workspace_evaluations::fingerprint),
        )
        .route(
            "/v1/evaluations/{slug}",
            get(super::workspace_evaluations::get)
                .put(super::workspace_evaluations::put)
                .delete(super::workspace_evaluations::remove),
        )
        .route(
            "/v1/evaluations/{slug}/attempts",
            get(super::workspace_evaluations::attempts),
        )
        .route(
            "/v1/evaluations/{slug}/runs",
            get(super::workspace_evaluations::runs).post(super::workspace_evaluations::record),
        )
        .route(
            "/v1/evaluations/{slug}/runs/{run}",
            get(super::workspace_evaluations::run),
        )
        .route(
            "/v1/evaluations/{slug}/compare",
            get(super::workspace_evaluations::compare),
        )
        .route("/v1/events", get(super::workspace_events::list))
        .route("/v1/events/log", get(super::workspace_events::log))
        .route(
            "/v1/incidents/{reference}",
            get(super::workspace_events::incident),
        )
        .route(
            "/v1/events/{slug}",
            get(super::workspace_events::get)
                .put(super::workspace_events::put)
                .delete(super::workspace_events::remove),
        )
        .route(
            "/v1/events/{slug}/history",
            get(super::workspace_events::history),
        )
        .route(
            "/v1/events/{slug}/deliveries",
            get(super::workspace_events::deliveries),
        )
        .route(
            "/v1/events/{slug}/test",
            post(super::workspace_events::test),
        )
        .route("/v1/routing", get(super::workspace_pools::list))
        .route("/v1/routing/preview", post(super::workspace_pools::preview))
        .route(
            "/v1/routing/{slug}",
            get(super::workspace_pools::get)
                .put(super::workspace_pools::put)
                .delete(super::workspace_pools::remove),
        )
        .route(
            "/v1/routing/{slug}/selections",
            get(super::workspace_pools::selections),
        )
        .route(
            "/v1/routing/{slug}/history",
            get(super::workspace_pools::history),
        )
        .layer(DefaultBodyLimit::max(65536))
        .layer(middleware::from_fn(password_response_headers));

    let app = app.merge(
        Router::new()
            .route(
                "/api/v1/auth/agents",
                post(crate::admin::agent_authorizations::create),
            )
            .route(
                "/api/v1/auth/agents/token",
                post(crate::admin::agent_authorizations::exchange),
            )
            .route(
                "/api/v1/auth/agents/{code}",
                get(crate::admin::agent_authorizations::view)
                    .post(crate::admin::agent_authorizations::decide),
            )
            .layer(DefaultBodyLimit::max(16384))
            .layer(middleware::from_fn(password_response_headers)),
    );
    let app = app
        .merge(super::static_site::router())
        .route("/healthz", get(health))
        .route("/readyz", get(ready))
        .route("/openapi.json", get(openapi_json))
        .route("/openapi.yaml", get(openapi_yaml))
        .route("/enterprise/readyz", get(enterprise_ready))
        .route("/plugins/readyz", get(enterprise_ready));

    // Mount CORS strictly on API-key, MCP, and public catalog subtrees (/v1/*, /v1beta/*, /catalog/v1/*, /mcp)
    // while keeping cookie-authenticated /api/v1/* console/admin endpoints strictly same-origin.
    let api_public_routes = media_and_inference_routes(Router::new())
        .merge(api_key_management_routes)
        .route(
            "/mcp",
            post(super::mcp::handle_post)
                .delete(super::mcp::handle_delete)
                .get(super::mcp::handle_get)
                .layer(DefaultBodyLimit::max(
                    crate::customer_response::MAX_ENVELOPED_BYTES,
                )),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(super::mcp_oauth::protected_resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(super::mcp_oauth::protected_resource_metadata_mcp),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(super::mcp_oauth::authorization_server_metadata),
        )
        .route(
            "/oauth/register",
            post(super::mcp_oauth::register_client).layer(DefaultBodyLimit::max(16384)),
        )
        .route("/oauth/authorize", get(super::mcp_oauth::authorize))
        .route(
            "/oauth/token",
            post(super::mcp_oauth::token).layer(DefaultBodyLimit::max(16384)),
        )
        .route("/v1", any(api_not_found))
        .route("/v1/{*path}", any(api_not_found))
        .route("/v1beta", any(api_not_found))
        .route("/v1beta/{*path}", any(api_not_found))
        .route("/catalog/v1", any(api_not_found))
        .route("/catalog/v1/{*path}", any(api_not_found))
        .layer(api_cors_layer());

    let app = app.merge(api_public_routes);
    let app = vendor_and_observability_routes(app)
        .route("/api/v1", any(api_not_found))
        .route("/api/v1/{*path}", any(api_not_found));
    let app = if enterprise_enabled {
        app.route("/enterprise/api/v1", any(crate::enterprise::handle))
            .route("/enterprise/api/v1/{*path}", any(crate::enterprise::handle))
            .route("/api/plugins/v1", any(crate::enterprise::handle))
            .route("/api/plugins/v1/{*path}", any(crate::enterprise::handle))
    } else {
        app
    };
    app.layer(middleware::from_fn_with_state(
        state.clone(),
        crate::payments::readiness::gate,
    ))
    .layer(DefaultBodyLimit::max(1_048_576))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        crate::request_timings::collect,
    ))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        crate::request_payloads::capture,
    ))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        crate::request_body::limit,
    ))
    .layer(
        tower::ServiceBuilder::new()
            .layer(RequestDecompressionLayer::new())
            .map_request(|request: axum::http::Request<DecompressionBody<Body>>| {
                request.map(Body::new)
            }),
    )
    .layer(middleware::from_fn(private_api_cache_control))
    .layer(middleware::from_fn_with_state(
        state.clone(),
        crate::request_source::capture,
    ))
    .layer(middleware::from_fn(request_id_correlation))
    .layer(CompressionLayer::new().compress_when(CompressNonStreaming))
    .with_state(state)
}

async fn private_api_cache_control(request: axum::http::Request<Body>, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let streaming_json_path =
        path.starts_with("/v1beta/models/") && path.ends_with(":streamGenerateContent");
    let private = path == "/auth/callback"
        || path == "/api/v1"
        || path.starts_with("/api/v1/")
        || path == "/enterprise/api/v1"
        || path.starts_with("/enterprise/api/v1/")
        || path == "/api/plugins/v1"
        || path.starts_with("/api/plugins/v1/")
        || path == "/v1"
        || path.starts_with("/v1/")
        || path == "/v1beta"
        || path.starts_with("/v1beta/");
    let mut response = next.run(request).await;
    if private {
        let preserve_no_transform = streaming_json_path
            || response
                .headers()
                .get(CACHE_CONTROL)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(',')
                        .any(|directive| directive.trim().eq_ignore_ascii_case("no-transform"))
                });
        response.headers_mut().insert(
            CACHE_CONTROL,
            HeaderValue::from_static(if preserve_no_transform {
                "no-store, no-transform"
            } else {
                "no-store"
            }),
        );
        response
            .headers_mut()
            .insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    }
    response
}

async fn api_not_found() -> ApiError {
    ApiError::not_found()
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "niu"
    }))
}

/// ```openapi
/// {
///   "path": "/openapi.json",
///   "method": "get",
///   "operation": {
///     "operationId": "getOpenApiJson",
///     "summary": "Download the public OpenAPI 3.1 JSON specification",
///     "description": "Public, bundled OpenAPI 3.1 JSON document covering Niu's model runtime, console, and customer management APIs with x-niu-authority metadata. Excludes confidential platform/provider procurement schemas.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Bundled OpenAPI 3.1 JSON specification.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["openapi", "info", "paths"],
///               "properties": {
///                 "openapi": { "type": "string" },
///                 "info": { "type": "object" },
///                 "paths": { "type": "object" }
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
async fn openapi_json() -> ([(axum::http::HeaderName, &'static str); 2], &'static str) {
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8",
            ),
            (CACHE_CONTROL, "public, max-age=300"),
        ],
        include_str!("../../../../contracts/generated/public-openapi.json"),
    )
}

/// ```openapi
/// {
///   "path": "/openapi.yaml",
///   "method": "get",
///   "operation": {
///     "operationId": "getOpenApiYaml",
///     "summary": "Download the public OpenAPI 3.1 YAML specification",
///     "description": "Public, bundled OpenAPI 3.1 YAML document covering Niu's model runtime, console, and customer management APIs with x-niu-authority metadata. Excludes confidential platform/provider procurement schemas.",
///     "security": [],
///     "x-niu-implementation": "implemented",
///     "responses": {
///       "200": {
///         "description": "Bundled OpenAPI 3.1 YAML specification.",
///         "content": {
///           "application/yaml": {
///             "schema": {
///               "type": "string"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
async fn openapi_yaml() -> ([(axum::http::HeaderName, &'static str); 2], &'static str) {
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/yaml; charset=utf-8",
            ),
            (CACHE_CONTROL, "public, max-age=300"),
        ],
        include_str!("../../../../contracts/generated/public-openapi.yaml"),
    )
}

async fn ready(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let check = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        state
            .store
            .ready()
            .await
            .map_err(|_| ApiError::storage_unavailable())?;
        state
            .store
            .require_current_inspection_schema()
            .await
            .map_err(|_| ApiError::storage_unavailable())?;
        crate::vendors::publication::snapshot(&state)
            .await
            .map_err(|_| ApiError::storage_unavailable())?;
        crate::vendors::verify_encryption_readiness(&state.store, state.vendor_cipher.as_deref())
            .await
            .map_err(|_| ApiError::storage_unavailable())?;
        Ok::<(), ApiError>(())
    })
    .await
    .map_err(|_| ApiError::storage_unavailable())?;
    check?;
    Ok(Json(json!({"status": "ok"})))
}

async fn enterprise_ready(
    State(state): State<AppState>,
) -> (
    StatusCode,
    [(axum::http::HeaderName, &'static str); 1],
    Json<Value>,
) {
    let no_store = [(CACHE_CONTROL, "no-store")];
    let Some(enterprise) = state.enterprise.as_deref() else {
        return (StatusCode::OK, no_store, Json(json!({"status":"disabled"})));
    };
    let ready = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let (core, modules) = tokio::join!(state.store.ready(), enterprise.ready());
        core.is_ok() && modules
    })
    .await
    .unwrap_or(false);
    if ready {
        (StatusCode::OK, no_store, Json(json!({"status":"ok"})))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            no_store,
            Json(json!({"status":"unavailable"})),
        )
    }
}

/// ```openapi
/// {
///   "path": "/v1/models",
///   "method": "get",
///   "operation": {
///     "operationId": "listModels",
///     "summary": "List key-accessible model aliases and workspace customer prices",
///     "description": "Requires a current workspace API key (via Authorization: Bearer, X-Niu-API-Key, Anthropic x-api-key, or Google x-goog-api-key) and filters aliases by its model grants and organization access. Tool capability flags reflect the configured route, not a guarantee of admission or live upstream availability. customer_pricing is the current workspace selling tariff or null; personal credential routes omit customer prices. Token rates use currency nanounits per million tokens. request_fee_nanos and minimum_charge_nanos use currency nanounits per known completed request. Amounts are exact strings. Static routes appear after a successful live request with the current route and credential. A later upstream availability failure hides the alias until a successful retry. Listing does not guarantee admission, balance or continued upstream availability. No Provider procurement rates, internal revision identifiers, upstream credentials, endpoints or private model mappings are exposed. Enrolled text models resolve the own-customer promotion, then global promotion, then standard price at server time; this is advisory until admission pins a concrete revision. No other-customer rules are exposed.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current key-visible aliases and customer-only prices.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "object",
///                 "data"
///               ],
///               "properties": {
///                 "object": {
///                   "type": "string",
///                   "const": "list"
///                 },
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "id",
///                       "object",
///                       "owned_by",
///                       "customer_pricing"
///                     ],
///                     "properties": {
///                       "id": {
///                         "type": "string",
///                         "description": "Public model alias."
///                       },
///                       "object": {
///                         "type": "string",
///                         "const": "model"
///                       },
///                       "created": {
///                         "type": "integer",
///                         "format": "int64"
///                       },
///                       "owned_by": {
///                         "type": "string",
///                         "const": "niu"
///                       },
///                       "name": {
///                         "type": "string",
///                         "description": "Human-readable display name."
///                       },
///                       "description": {
///                         "type": [
///                           "string",
///                           "null"
///                         ]
///                       },
///                       "callable": {
///                         "type": "boolean"
///                       },
///                       "context_length": {
///                         "type": [
///                           "integer",
///                           "null"
///                         ],
///                         "minimum": 1
///                       },
///                       "max_output_tokens": {
///                         "type": [
///                           "integer",
///                           "null"
///                         ],
///                         "minimum": 1,
///                         "description": "Effective maximum output tokens for text/chat routes, or null for video-only and embedding-only models."
///                       },
///                       "catalog": {
///                         "type": "object",
///                         "description": "Customer-safe catalog metadata (display name, description, modalities, and advertised parameters)."
///                       },
///                       "architecture": {
///                         "type": "object",
///                         "description": "OpenRouter-compatible modality summary (modality, input_modalities, output_modalities).",
///                         "required": [
///                           "modality",
///                           "input_modalities",
///                           "output_modalities"
///                         ],
///                         "properties": {
///                           "modality": { "type": "string" },
///                           "input_modalities": {
///                             "type": "array",
///                             "items": { "type": "string" }
///                           },
///                           "output_modalities": {
///                             "type": "array",
///                             "items": { "type": "string" }
///                           }
///                         }
///                       },
///                       "pricing": {
///                         "type": [
///                           "object",
///                           "null"
///                         ],
///                         "description": "OpenRouter-compatible per-token decimal string pricing derived from customer_pricing, always tagged with currency."
///                       },
///                       "candidate_pricing": {
///                         "type": ["object", "null"],
///                         "description": "Distinct selling schedules of eligible candidate-priced routes. The first schedule belongs to the displayed representative. The selected candidate determines the actual price at admission.",
///                         "properties": {
///                           "basis": { "const": "selected_candidate" },
///                           "billing_mode": { "type": "string" },
///                           "schedules": { "type": "array", "items": { "type": "object" } }
///                         }
///                       },
///                       "customer_pricing": {
///                         "anyOf": [
///                           {
///                             "$ref": "#/components/schemas/WorkspaceCustomerModelPrice"
///                           },
///                           {
///                             "type": "null"
///                           }
///                         ]
///                       },
///                       "customer_unit_pricing": {
///                         "type": [
///                           "object",
///                           "null"
///                         ]
///                       },
///                       "generation_capabilities": {
///                         "type": "object",
///                         "description": "Resolved interactive generation workflows (chat, video, image) for this model."
///                       },
///                       "capabilities": {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "chat_completions",
///                           "streaming",
///                           "tool_calls",
///                           "streaming_tool_calls",
///                           "structured_output",
///                           "image_generation",
///                           "embeddings",
///                           "messages",
///                           "messages_streaming",
///                           "messages_tools",
///                           "messages_streaming_tools",
///                           "responses",
///                           "generate_content",
///                           "generate_content_streaming",
///                           "video",
///                           "reasoning",
///                           "input_modalities",
///                           "output_modalities"
///                         ],
///                         "properties": {
///                           "chat_completions": {"type": "boolean"},
///                           "streaming": {"type": "boolean"},
///                           "tool_calls": {"type": "boolean"},
///                           "streaming_tool_calls": {"type": "boolean"},
///                           "structured_output": {"type": "boolean"},
///                           "image_generation": {"type": "boolean"},
///                           "embeddings": {"type": "boolean"},
///                           "messages": {"type": "boolean"},
///                           "messages_streaming": {"type": "boolean"},
///                           "messages_tools": {"type": "boolean"},
///                           "messages_streaming_tools": {"type": "boolean"},
///                           "responses": {"type": "boolean"},
///                           "generate_content": {"type": "boolean"},
///                           "generate_content_streaming": {"type": "boolean"},
///                           "video": {"type": "boolean"},
///                           "reasoning": {"type": "boolean"},
///                           "input_modalities": {
///                             "type": "array",
///                             "items": {"type": "string"}
///                           },
///                           "output_modalities": {
///                             "type": "array",
///                             "items": {"type": "string"}
///                           }
///                         }
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, revoked, expired or invalid key."
///       },
///       "403": {
///         "description": "Current credential access policy denies the request."
///       },
///       "503": {
///         "description": "Storage or route configuration unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "WorkspaceCustomerModelPrice": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "currency",
///         "unit",
///         "prompt_rate",
///         "completion_rate",
///         "cached_prompt_rate",
///         "minimum_charge_nanos",
///         "request_fee_nanos",
///         "reasoning_completion_rate",
///         "cache_write_prompt_rate",
///         "context_tiers"
///       ],
///       "properties": {
///         "currency": {
///           "type": "string",
///           "pattern": "^[A-Z]{3}$"
///         },
///         "unit": {
///           "type": "string",
///           "const": "nanounits_per_million_tokens",
///           "description": "Unit for token rate fields only. Minimum and request fee are currency nanounits per known completed request."
///         },
///         "prompt_rate": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "completion_rate": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "minimum_charge_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "request_fee_nanos": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "prompt_per_million": {
///           "type": "string",
///           "description": "Human-readable decimal price per million input tokens."
///         },
///         "completion_per_million": {
///           "type": "string",
///           "description": "Human-readable decimal price per million output tokens."
///         },
///         "cached_prompt_rate": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Raw stored rate in nanounits per million cached input tokens; null means no separate cached-input override is configured and settlement falls back to prompt_rate."
///         },
///         "cached_prompt_per_million": {
///           "type": "string",
///           "description": "Effective decimal price per million cached input tokens: explicit cached_prompt_rate when configured (including 0), or fallback prompt_rate when cached_prompt_rate is null."
///         },
///         "cached_prompt_rate_source": {
///           "type": "string",
///           "enum": [
///             "explicit",
///             "inherits_prompt"
///           ],
///           "description": "Whether cached_prompt_per_million comes from an explicit cached_prompt_rate or inherits ordinary prompt_rate during settlement."
///         },
///         "reasoning_completion_rate": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Reported reasoning output is a subset of total completion tokens. A configured rate prices that subset separately; null falls back to ordinary completion_rate."
///         },
///         "reasoning_completion_per_million": {
///           "type": "string",
///           "description": "Effective decimal price per million reasoning output tokens: explicit reasoning_completion_rate when configured (including 0), or fallback completion_rate when null."
///         },
///         "reasoning_completion_rate_source": {
///           "type": "string",
///           "enum": [
///             "explicit",
///             "inherits_completion"
///           ],
///           "description": "Whether reasoning_completion_per_million comes from an explicit reasoning_completion_rate or inherits ordinary completion_rate during settlement."
///         },
///         "cache_write_prompt_rate": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$",
///           "description": "Reported cache-write input is a disjoint subset of aggregate input. A configured rate prices it separately; null falls back to ordinary prompt_rate."
///         },
///         "cache_write_prompt_per_million": {
///           "type": "string",
///           "description": "Effective decimal price per million cache-write input tokens: explicit cache_write_prompt_rate when configured (including 0), or fallback prompt_rate when null."
///         },
///         "cache_write_prompt_rate_source": {
///           "type": "string",
///           "enum": [
///             "explicit",
///             "inherits_prompt"
///           ],
///           "description": "Whether cache_write_prompt_per_million comes from an explicit cache_write_prompt_rate or inherits ordinary prompt_rate during settlement."
///         },
///         "minimum_charge": {
///           "type": "string",
///           "description": "Human-readable decimal minimum charge per completed request."
///         },
///         "request_fee": {
///           "type": "string",
///           "description": "Human-readable decimal fixed fee per completed request."
///         },
///         "context_tiers": {
///           "type": "array",
///           "maxItems": 32,
///           "items": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "minimum_input_tokens",
///               "prompt_rate",
///               "completion_rate"
///             ],
///             "properties": {
///               "minimum_input_tokens": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$",
///                 "description": "Positive inclusive aggregate input threshold, at most 9223372036854775807."
///               },
///               "prompt_rate": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$",
///                 "description": "Integer currency nanounits per million tokens, at most 1000000000000000."
///               },
///               "completion_rate": {
///                 "type": "string",
///                 "pattern": "^[0-9]+$",
///                 "description": "Integer currency nanounits per million tokens, at most 1000000000000000."
///               },
///               "cached_prompt_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$",
///                 "description": "Integer currency nanounits per million tokens, at most 1000000000000000."
///               },
///               "cache_write_prompt_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$",
///                 "description": "Integer currency nanounits per million tokens, at most 1000000000000000."
///               },
///               "reasoning_completion_rate": {
///                 "type": [
///                   "string",
///                   "null"
///                 ],
///                 "pattern": "^[0-9]+$",
///                 "description": "Integer currency nanounits per million tokens, at most 1000000000000000."
///               },
///               "prompt_per_million": {
///                 "type": "string"
///               },
///               "completion_per_million": {
///                 "type": "string"
///               },
///               "cached_prompt_per_million": {
///                 "type": "string"
///               },
///               "cached_prompt_rate_source": {
///                 "type": "string",
///                 "enum": [
///                   "explicit",
///                   "inherits_prompt"
///                 ]
///               },
///               "cache_write_prompt_per_million": {
///                 "type": "string"
///               },
///               "cache_write_prompt_rate_source": {
///                 "type": "string",
///                 "enum": [
///                   "explicit",
///                   "inherits_prompt"
///                 ]
///               },
///               "reasoning_completion_per_million": {
///                 "type": "string"
///               },
///               "reasoning_completion_rate_source": {
///                 "type": "string",
///                 "enum": [
///                   "explicit",
///                   "inherits_completion"
///                 ]
///               }
///             }
///           },
///           "description": "Complete whole-request schedules; highest inclusive input threshold wins. Null category rates do not inherit the base schedule; instead they fall back to this tier's own prompt_rate or completion_rate during settlement. Empty array clears tiers; omitting existing tiers conflicts."
///         },
///         "pricing_source": {
///           "type": "string",
///           "enum": [
///             "workspace",
///             "platform"
///           ]
///         },
///         "promotion_scope": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "enum": [
///             "global",
///             "customer",
///             null
///           ]
///         },
///         "selected_at": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "price_version": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         }
///       }
///     }
///   }
/// }
/// ```
const DEFAULT_MODEL_CREATED_UNIX: i64 = 1_704_067_200;

fn parse_rate_i64(obj: &serde_json::Map<String, Value>, key: &str) -> Option<i64> {
    obj.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    })
}

fn enrich_tier_decimals(obj: &mut serde_json::Map<String, Value>) {
    let prompt_nanos = parse_rate_i64(obj, "prompt_rate");
    let completion_nanos = parse_rate_i64(obj, "completion_rate");
    if let Some(nanos) = prompt_nanos {
        obj.insert(
            "prompt_per_million".to_owned(),
            Value::String(crate::customer_response::format_nanos_decimal(nanos)),
        );
    }
    if let Some(nanos) = completion_nanos {
        obj.insert(
            "completion_per_million".to_owned(),
            Value::String(crate::customer_response::format_nanos_decimal(nanos)),
        );
    }
    // Preserve raw nullable stored category rates untouched (`null` stays `null`,
    // explicit `"0"` stays `"0"`). Expose effective per-million decimals and explicit
    // inheritance semantics matching actual settlement (`TokenRates::charge_with_cache_write`),
    // where an unspecified category falls back to this schedule/tier's own ordinary
    // prompt or completion rate. Never invent rates when the base rate itself is unknown.
    for (src, dst, source_key, fallback_base, inherited_label) in [
        (
            "cached_prompt_rate",
            "cached_prompt_per_million",
            "cached_prompt_rate_source",
            prompt_nanos,
            "inherits_prompt",
        ),
        (
            "cache_write_prompt_rate",
            "cache_write_prompt_per_million",
            "cache_write_prompt_rate_source",
            prompt_nanos,
            "inherits_prompt",
        ),
        (
            "reasoning_completion_rate",
            "reasoning_completion_per_million",
            "reasoning_completion_rate_source",
            completion_nanos,
            "inherits_completion",
        ),
    ] {
        if let Some(explicit_nanos) = parse_rate_i64(obj, src) {
            obj.insert(
                dst.to_owned(),
                Value::String(crate::customer_response::format_nanos_decimal(
                    explicit_nanos,
                )),
            );
            obj.insert(source_key.to_owned(), Value::String("explicit".to_owned()));
        } else if let Some(base_nanos) = fallback_base {
            obj.insert(
                dst.to_owned(),
                Value::String(crate::customer_response::format_nanos_decimal(base_nanos)),
            );
            obj.insert(
                source_key.to_owned(),
                Value::String(inherited_label.to_owned()),
            );
        }
    }
}

fn enrich_customer_pricing_decimals(value: &mut Value) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    enrich_tier_decimals(obj);
    for (src, dst) in [
        ("minimum_charge_nanos", "minimum_charge"),
        ("minimum_charge_atoms", "minimum_charge"),
        ("request_fee_nanos", "request_fee"),
        ("request_fee_atoms", "request_fee"),
    ] {
        if let Some(nanos) = parse_rate_i64(obj, src) {
            obj.insert(
                dst.to_owned(),
                Value::String(crate::customer_response::format_nanos_decimal(nanos)),
            );
        }
    }
    if let Some(tiers) = obj.get_mut("context_tiers").and_then(Value::as_array_mut) {
        for tier in tiers {
            if let Some(tier_obj) = tier.as_object_mut() {
                enrich_tier_decimals(tier_obj);
            }
        }
    }
}

fn percent_decode_model_id(raw: &str) -> String {
    let trimmed = raw.trim_start_matches('/');
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(decoded) = u8::from_str_radix(hex, 16)
        {
            out.push(decoded);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| trimmed.to_owned())
}

async fn build_public_model_list(
    state: &AppState,
    principal: &niu_storage::Principal,
) -> Result<Vec<Value>, ApiError> {
    let mut prices = state
        .store
        .customer_model_prices(principal.scope())
        .await
        .map_err(ApiError::from_store)?;
    let media_priced_models = state
        .store
        .workspace_media_priced_models(principal.scope())
        .await
        .map_err(ApiError::from_store)?;
    let (billing_mode, mut unit_prices) = state
        .store
        .customer_unit_model_prices()
        .await
        .map_err(ApiError::from_store)?;
    let provider_offer_models = state
        .store
        .active_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let paid_procurement_models = state
        .store
        .active_paid_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let mut own_api_key_models = std::collections::BTreeSet::new();
    for route in state
        .store
        .accessible_vendor_routes(
            principal.scope().organization_id,
            state.operating_mode == crate::state::OperatingMode::Internal,
        )
        .await
        .map_err(ApiError::from_store)?
    {
        prices.remove(&route.model.alias);
        unit_prices.remove(&route.model.alias);
        own_api_key_models.insert(route.model.alias);
    }
    let mut catalog = crate::vendors::generation_catalog_with_pools(
        state,
        Some(principal.scope().organization_id),
        Some(principal.scope().project_id),
        Some(if billing_mode == "credits" {
            &unit_prices
        } else {
            &prices
        }),
    )
    .await?;
    let codex_models = crate::codex::private_models(state, principal.scope()).await?;
    catalog.models.extend(codex_models);
    let data: Vec<_> = catalog
        .models
        .iter()
        .filter(|(name, _)| principal.allows_model(name))
        .filter_map(|(model, route)| {
            let video_configuration = catalog
                .routes
                .get(model)
                .filter(|r| r.model.capabilities.get("video_schema").is_some())
                .map(super::inference::video_models::configured_preview);
            let is_video = video_configuration.is_some();
            let is_own_api_key = own_api_key_models.contains(model)
                || model.starts_with("codex/")
                || catalog
                    .routes
                    .get(model)
                    .is_some_and(niu_storage::VendorCatalogRoute::is_internal_shared);
            let readiness_ctx = CommercialReadinessContext {
                operating_mode: state.operating_mode,
                billing_mode: &billing_mode,
                text_prices: &prices,
                media_priced_models: &media_priced_models,
                unit_prices: &unit_prices,
                provider_offer_models: &provider_offer_models,
                paid_procurement_models: &paid_procurement_models,
                cooling_down_models: &catalog.cooling_down_models,
                unhealthy_models: &catalog.unhealthy_models,
                static_route_issues: &catalog.static_route_issues,
                own_api_key_models: &own_api_key_models,
            };
            let (callable, _) = commercial_model_readiness(
                &readiness_ctx,
                model,
                route,
                is_own_api_key,
                is_video,
                catalog.pools.get(model),
            );
            let price_alias = selling_alias(model,catalog.pools.get(model));
            if !callable {
                return None;
            }
            let customer_pricing = if billing_mode == "credits" {
                None
            } else {
                prices.get(price_alias).and_then(|price| {
                    let mut value = serde_json::to_value(price).ok()?;
                    if let Some(obj) = value.as_object_mut() {
                        obj.remove("revision");
                        obj.remove("discount_baseline_revision");
                        obj.remove("price_id");
                        obj.remove("standard_revision");
                        obj.remove("promotion_revision");
                    }
                    enrich_customer_pricing_decimals(&mut value);
                    Some(value)
                })
            };
            let customer_unit_pricing = if billing_mode == "credits" {
                unit_prices.get(price_alias).cloned().map(|mut value| {
                    enrich_customer_pricing_decimals(&mut value);
                    value
                })
            } else {
                None
            };
            let created = route.catalog.created.unwrap_or(DEFAULT_MODEL_CREATED_UNIX);
            let capabilities = full_model_capabilities(model, route, is_video);
            let max_output_tokens = public_model_max_output_tokens(route, &capabilities, is_video);
            let architecture = model_architecture(model, route, is_video);
            let pricing = openrouter_compatible_pricing(customer_pricing.as_ref());
            let display_name = route.catalog.name.as_deref().unwrap_or(model.as_str());
            Some(json!({
                "id": model,
                "object": "model",
                "created": created,
                "owned_by": "niu",
                "name": display_name,
                "description": route.catalog.description,
                "callable": true,
                "context_length": route.catalog.context_length,
                "max_output_tokens": max_output_tokens,
                "catalog": route.catalog.customer_metadata(),
                "architecture": architecture,
                "pricing": pricing,
                "capabilities": capabilities,
                "generation_capabilities": configured_generation_capabilities(model, route, video_configuration),
                "candidate_pricing": candidate_pricing(catalog.pools.get(model), &readiness_ctx),
                "customer_pricing": customer_pricing,
                "customer_unit_pricing": customer_unit_pricing
            }))
        })
        .collect();
    Ok(data)
}

async fn public_models(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let data = build_public_model_list(&state, &principal).await?;
    Ok(Json(json!({"object": "list", "data": data})))
}

/// ```openapi
/// {"path":"/v1/models/{id}","method":"get","operation":{"operationId":"getModel","summary":"Retrieve one accessible model by ID","description":"Returns a single OpenAI-compatible model object for the authenticated workspace key (accepting Authorization: Bearer, X-Niu-API-Key, Anthropic x-api-key, or Google x-goog-api-key), supporting both slash aliases (e.g. openai/gpt-6-luna) and percent-encoded aliases (openai%2Fgpt-6-luna). Returns 404 when the model does not exist, is not callable, or is not granted to the key.","security":[{"bearerAuth":[]},{"niuApiKeyAuth":[]}],"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"responses":{"200":{"description":"Single OpenAI-compatible model object"},"401":{"description":"Authentication required"},"404":{"description":"Model not found or not granted"}},"x-niu-implementation":"implemented"}}
/// ```
async fn public_model_by_id(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let model_id = percent_decode_model_id(&raw_id);
    if model_id.is_empty() || model_id.len() > 200 || model_id.chars().any(char::is_control) {
        return Err(ApiError::not_found());
    }
    let data = build_public_model_list(&state, &principal).await?;
    let entry = data
        .into_iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(model_id.as_str()))
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(entry))
}

fn project_gemini_model_entry(entry: &Value) -> Value {
    let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
    let display_name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(id);
    let description = entry
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let caps = entry.get("capabilities");
    let mut methods: Vec<&'static str> = Vec::new();
    if caps
        .and_then(|c| c.get("generate_content"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        methods.push("generateContent");
        if caps
            .and_then(|c| c.get("generate_content_streaming"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            methods.push("streamGenerateContent");
        }
    }
    let mut obj = serde_json::Map::new();
    obj.insert("name".to_owned(), Value::String(format!("models/{id}")));
    obj.insert("baseModelId".to_owned(), Value::String(id.to_owned()));
    obj.insert("version".to_owned(), Value::String("1".to_owned()));
    obj.insert(
        "displayName".to_owned(),
        Value::String(display_name.to_owned()),
    );
    obj.insert(
        "description".to_owned(),
        Value::String(description.to_owned()),
    );
    if let Some(input_limit) = entry.get("context_length").and_then(Value::as_i64) {
        obj.insert("inputTokenLimit".to_owned(), json!(input_limit));
    }
    if let Some(output_limit) = entry.get("max_output_tokens").and_then(Value::as_i64) {
        obj.insert("outputTokenLimit".to_owned(), json!(output_limit));
    }
    obj.insert("supportedGenerationMethods".to_owned(), json!(methods));
    Value::Object(obj)
}

#[derive(Debug, Default, Deserialize)]
struct GeminiModelsQuery {
    #[serde(default, rename = "pageSize")]
    page_size: Option<usize>,
    #[serde(default, rename = "pageToken")]
    page_token: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

/// ```openapi
/// {
///   "path": "/v1beta/models",
///   "method": "get",
///   "operation": {
///     "operationId": "listGeminiModels",
///     "summary": "List accessible models in Google GenAI v1beta format",
///     "description": "Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Returns key-accessible models formatted for official Google GenAI SDKs (`ai.models.list()`). supportedGenerationMethods honestly reflects whether generateContent / streamGenerateContent is configured on each route.",
///     "security": [
///       { "bearerAuth": [] },
///       { "niuApiKeyAuth": [] }
///     ],
///     "parameters": [
///       {
///         "name": "pageSize",
///         "in": "query",
///         "required": false,
///         "description": "Optional maximum number of models to return (clamped to 1..1000).",
///         "schema": { "type": "integer", "minimum": 1, "maximum": 1000 }
///       },
///       {
///         "name": "pageToken",
///         "in": "query",
///         "required": false,
///         "description": "Optional pagination offset token returned by a previous page.",
///         "schema": { "type": "string" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Google GenAI v1beta model list.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["models"],
///               "properties": {
///                 "models": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": ["name", "baseModelId", "displayName", "supportedGenerationMethods"],
///                     "properties": {
///                       "name": { "type": "string" },
///                       "baseModelId": { "type": "string" },
///                       "version": { "type": "string" },
///                       "displayName": { "type": "string" },
///                       "description": { "type": "string" },
///                       "inputTokenLimit": { "type": "integer" },
///                       "outputTokenLimit": { "type": "integer" },
///                       "supportedGenerationMethods": {
///                         "type": "array",
///                         "items": { "type": "string" }
///                       }
///                     }
///                   }
///                 },
///                 "nextPageToken": { "type": "string" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Unsupported query parameter such as ?key=." },
///       "401": { "description": "Missing, revoked, expired or invalid key." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn gemini_models(
    State(state): State<AppState>,
    Query(query): Query<GeminiModelsQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    if query.key.is_some() {
        return Err(ApiError::invalid_request(
            "Pass API keys in headers (x-goog-api-key, Authorization: Bearer, or X-Niu-API-Key), not query parameters",
        ));
    }
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let data = build_public_model_list(&state, &principal).await?;
    let all_models: Vec<Value> = data.iter().map(project_gemini_model_entry).collect();
    let start = match query.page_token.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| ApiError::invalid_request("Invalid pageToken"))?,
    };
    let page_size = query.page_size.map(|n| n.clamp(1, 1000));
    let slice_start = start.min(all_models.len());
    let (models, next_token) = match page_size {
        Some(limit) => {
            let end = (slice_start + limit).min(all_models.len());
            let next = (end < all_models.len()).then(|| end.to_string());
            (all_models[slice_start..end].to_vec(), next)
        }
        None => (all_models[slice_start..].to_vec(), None),
    };
    let mut payload = serde_json::Map::new();
    payload.insert("models".to_owned(), Value::Array(models));
    if let Some(token) = next_token {
        payload.insert("nextPageToken".to_owned(), Value::String(token));
    }
    Ok(Json(Value::Object(payload)))
}

/// ```openapi
/// {
///   "path": "/v1beta/models/{model_action}",
///   "method": "get",
///   "operation": {
///     "operationId": "getGeminiModel",
///     "summary": "Retrieve one accessible model in Google GenAI v1beta format",
///     "description": "Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Accepts slash aliases (e.g. google/gemini-2.5-pro) or percent-encoded aliases, and returns the Google GenAI v1beta Model object.",
///     "security": [
///       { "bearerAuth": [] },
///       { "niuApiKeyAuth": [] }
///     ],
///     "parameters": [
///       {
///         "name": "model_action",
///         "in": "path",
///         "required": true,
///         "description": "Public model alias (with optional leading models/ prefix).",
///         "schema": { "type": "string" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Single Google GenAI v1beta Model object.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["name", "baseModelId", "displayName", "supportedGenerationMethods"],
///               "properties": {
///                 "name": { "type": "string" },
///                 "baseModelId": { "type": "string" },
///                 "version": { "type": "string" },
///                 "displayName": { "type": "string" },
///                 "description": { "type": "string" },
///                 "inputTokenLimit": { "type": "integer" },
///                 "outputTokenLimit": { "type": "integer" },
///                 "supportedGenerationMethods": {
///                   "type": "array",
///                   "items": { "type": "string" }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Unsupported query parameter such as ?key=." },
///       "401": { "description": "Authentication required." },
///       "404": { "description": "Model not found or not granted." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn gemini_model_by_id(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Query(query): Query<GeminiModelsQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    if query.key.is_some() {
        return Err(ApiError::invalid_request(
            "Pass API keys in headers (x-goog-api-key, Authorization: Bearer, or X-Niu-API-Key), not query parameters",
        ));
    }
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let decoded = percent_decode_model_id(&raw_id);
    let trimmed = decoded.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.len() > 200
        || trimmed.contains(':')
        || trimmed.chars().any(char::is_control)
    {
        return Err(ApiError::not_found());
    }
    let data = build_public_model_list(&state, &principal).await?;
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed);
    let entry = data
        .iter()
        .find(|entry| {
            let id = entry.get("id").and_then(Value::as_str);
            id == Some(trimmed) || id == Some(stripped)
        })
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(project_gemini_model_entry(entry)))
}

fn format_nanos_per_million_as_per_token(nanos_per_million: i64) -> String {
    const NANOS_PER_TOKEN_UNIT: u128 = 1_000_000_000_000_000;
    let negative = nanos_per_million < 0;
    let absolute = nanos_per_million.unsigned_abs() as u128;
    let whole = absolute / NANOS_PER_TOKEN_UNIT;
    let remainder = absolute % NANOS_PER_TOKEN_UNIT;
    let sign = if negative { "-" } else { "" };
    if remainder == 0 {
        format!("{sign}{whole}")
    } else {
        let frac = format!("{remainder:015}");
        let trimmed = frac.trim_end_matches('0');
        format!("{sign}{whole}.{trimmed}")
    }
}

fn openrouter_compatible_pricing(customer_pricing: Option<&Value>) -> Value {
    let Some(obj) = customer_pricing.and_then(Value::as_object) else {
        return Value::Null;
    };
    let Some(currency) = obj.get("currency").and_then(Value::as_str) else {
        return Value::Null;
    };
    let Some(prompt_rate) = parse_rate_i64(obj, "prompt_rate") else {
        return Value::Null;
    };
    let Some(completion_rate) = parse_rate_i64(obj, "completion_rate") else {
        return Value::Null;
    };
    let mut pricing = serde_json::Map::new();
    pricing.insert("currency".to_owned(), Value::String(currency.to_owned()));
    pricing.insert(
        "prompt".to_owned(),
        Value::String(format_nanos_per_million_as_per_token(prompt_rate)),
    );
    pricing.insert(
        "completion".to_owned(),
        Value::String(format_nanos_per_million_as_per_token(completion_rate)),
    );
    if let Some(request_fee) = parse_rate_i64(obj, "request_fee_nanos")
        && request_fee > 0
    {
        pricing.insert(
            "request".to_owned(),
            Value::String(crate::customer_response::format_nanos_decimal(request_fee)),
        );
    }
    // When no separate cached/cache-write override is configured, settlement bills those
    // subsets at the ordinary prompt_rate; expose the effective per-token rate so
    // OpenRouter/OpenAI-compatible clients do not misestimate cached reads as free ($0).
    let effective_cached = parse_rate_i64(obj, "cached_prompt_rate").unwrap_or(prompt_rate);
    pricing.insert(
        "input_cache_read".to_owned(),
        Value::String(format_nanos_per_million_as_per_token(effective_cached)),
    );
    let effective_cache_write =
        parse_rate_i64(obj, "cache_write_prompt_rate").unwrap_or(prompt_rate);
    pricing.insert(
        "input_cache_write".to_owned(),
        Value::String(format_nanos_per_million_as_per_token(effective_cache_write)),
    );
    Value::Object(pricing)
}

fn model_modalities(
    alias: &str,
    model: &crate::config::ModelConfig,
    is_video: bool,
) -> (Vec<String>, Vec<String>) {
    let input_modalities = if !model.catalog.input_modalities.is_empty() {
        model.catalog.input_modalities.clone()
    } else {
        vec!["text".to_owned()]
    };
    let output_modalities = if is_video {
        vec!["video".to_owned()]
    } else if model.supports_embeddings {
        vec!["embeddings".to_owned()]
    } else if !model.catalog.output_modalities.is_empty() {
        model.catalog.output_modalities.clone()
    } else if super::inference::model_supports_image_output_for_alias(alias, model) {
        vec!["text".to_owned(), "image".to_owned()]
    } else {
        vec!["text".to_owned()]
    };
    (input_modalities, output_modalities)
}

fn model_architecture(alias: &str, model: &crate::config::ModelConfig, is_video: bool) -> Value {
    let (input_modalities, output_modalities) = model_modalities(alias, model, is_video);
    let modality = format!(
        "{}->{}",
        input_modalities.join("+"),
        output_modalities.join("+")
    );
    json!({
        "modality": modality,
        "input_modalities": input_modalities,
        "output_modalities": output_modalities,
    })
}

fn model_supports_reasoning(model: &crate::config::ModelConfig, is_video: bool) -> bool {
    !is_video
        && model.catalog.supported_parameters.iter().any(|param| {
            param.eq_ignore_ascii_case("reasoning")
                || param.eq_ignore_ascii_case("include_reasoning")
                || param.eq_ignore_ascii_case("reasoning_effort")
        })
}

fn public_model_max_output_tokens(
    route: &crate::config::ModelConfig,
    capabilities: &Value,
    is_video: bool,
) -> Value {
    let text_generation = capabilities["chat_completions"].as_bool().unwrap_or(false)
        || capabilities["messages"].as_bool().unwrap_or(false)
        || capabilities["responses"].as_bool().unwrap_or(false)
        || capabilities["generate_content"].as_bool().unwrap_or(false);
    if is_video || route.supports_embeddings || !text_generation {
        Value::Null
    } else {
        json!(crate::vendors::effective_max_output_tokens(route))
    }
}

fn full_model_capabilities(
    alias: &str,
    model: &crate::config::ModelConfig,
    is_video: bool,
) -> Value {
    let (input_modalities, output_modalities) = model_modalities(alias, model, is_video);
    let chat_completions = !is_video
        && !model.supports_embeddings
        && model.protocol().supports_chat_completions()
        && !niu_media::has_non_chat_modality_token(&model.upstream_model);
    let generate_content = !is_video && model.supports_generate_content;
    let generate_content_streaming = !is_video && model.supports_generate_content_streaming;
    let gemini_native = model.provider == "gemini" && generate_content;
    let streaming =
        !is_video && !model.supports_embeddings && model.protocol().supports_streaming();
    let openai_chat_tools = chat_completions && model.protocol().is_openai_compatible();
    let tools = (openai_chat_tools || gemini_native) && model.supports_tool_calls;
    let streaming_tool_calls = tools
        && ((openai_chat_tools && streaming) || (gemini_native && generate_content_streaming))
        && model.supports_streaming_tool_calls;
    let structured_output =
        (openai_chat_tools || gemini_native) && model.supports_structured_output;
    let image_generation =
        !is_video && super::inference::model_supports_image_output_for_alias(alias, model);
    let reasoning = model_supports_reasoning(model, is_video);
    json!({
        "chat_completions": chat_completions,
        "streaming": streaming,
        "tool_calls": tools,
        "streaming_tool_calls": streaming_tool_calls,
        "structured_output": structured_output,
        "image_generation": image_generation,
        "embeddings": !is_video && model.supports_embeddings,
        "messages": !is_video && model.supports_messages,
        "messages_streaming": !is_video && model.supports_messages_streaming,
        "messages_tools": !is_video && model.supports_messages_tools,
        "messages_streaming_tools": !is_video && model.supports_messages_streaming_tools,
        "responses": !is_video && model.supports_responses,
        "generate_content": generate_content,
        "generate_content_streaming": generate_content_streaming,
        "video": is_video,
        "reasoning": reasoning,
        "input_modalities": input_modalities,
        "output_modalities": output_modalities,
    })
}

struct CommercialReadinessContext<'a> {
    static_route_issues: &'a std::collections::BTreeMap<String, &'static str>,
    operating_mode: crate::state::OperatingMode,
    billing_mode: &'a str,
    text_prices: &'a std::collections::BTreeMap<String, Value>,
    media_priced_models: &'a std::collections::BTreeSet<String>,
    unit_prices: &'a std::collections::BTreeMap<String, Value>,
    provider_offer_models: &'a std::collections::BTreeSet<String>,
    paid_procurement_models: &'a std::collections::BTreeSet<String>,
    cooling_down_models: &'a std::collections::BTreeSet<String>,
    unhealthy_models: &'a std::collections::BTreeMap<String, niu_storage::ModelHealthExclusion>,
    own_api_key_models: &'a std::collections::BTreeSet<String>,
}

fn is_zero_customer_text_price(price: Option<&Value>) -> bool {
    let Some(obj) = price.and_then(Value::as_object) else {
        return false;
    };
    let rate_zero = |key: &str| {
        obj.get(key)
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            })
            .unwrap_or(0)
            == 0
    };
    let tiers_zero = obj
        .get("context_tiers")
        .and_then(Value::as_array)
        .is_none_or(|tiers| {
            tiers.iter().all(|tier| {
                let tier_zero = |key: &str| {
                    tier.get(key)
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                        })
                        .unwrap_or(0)
                        == 0
                };
                tier_zero("prompt_rate")
                    && tier_zero("completion_rate")
                    && tier_zero("cached_prompt_rate")
                    && tier_zero("cache_write_prompt_rate")
                    && tier_zero("reasoning_completion_rate")
            })
        });
    rate_zero("prompt_rate")
        && rate_zero("completion_rate")
        && rate_zero("cached_prompt_rate")
        && rate_zero("cache_write_prompt_rate")
        && rate_zero("reasoning_completion_rate")
        && rate_zero("minimum_charge_nanos")
        && rate_zero("request_fee_nanos")
        && tiers_zero
}

fn model_has_positive_procurement_rate(model: &crate::config::ModelConfig) -> bool {
    model.pricing.as_ref().is_some_and(|p| {
        p.cash_prompt_rate > 1
            || p.cash_completion_rate > 1
            || p.api_prompt_rate > 1
            || p.api_completion_rate > 1
    })
}

// The compiler orders eligible candidates by priority and alias. Use that
// same representative for the compatibility price. Include every alternative
// selling schedule so clients can see when the selected route affects cost.
fn selling_alias<'a>(alias: &'a str, pool: Option<&'a niu_storage::ModelRoutePool>) -> &'a str {
    pool.filter(|p| p.billing_mode == niu_storage::RoutePoolBillingMode::CandidateTariff)
        .and_then(|p| p.candidates.first())
        .map_or(alias, |c| c.alias.as_str())
}

fn candidate_pricing(
    pool: Option<&niu_storage::ModelRoutePool>,
    ctx: &CommercialReadinessContext<'_>,
) -> Option<Value> {
    let pool = pool.filter(|p| {
        p.organization_id.is_none()
            && p.billing_mode == niu_storage::RoutePoolBillingMode::CandidateTariff
    })?;
    let map = if ctx.billing_mode == "credits" {
        ctx.unit_prices
    } else {
        ctx.text_prices
    };
    let mut schedules = Vec::new();
    for candidate in &pool.candidates {
        let mut price = sanitize_public_unit_price(map.get(&candidate.alias)?.clone());
        if let Some(obj) = price.as_object_mut() {
            for key in [
                "discount_baseline_revision",
                "price_id",
                "standard_revision",
                "promotion_revision",
            ] {
                obj.remove(key);
            }
        }
        enrich_customer_pricing_decimals(&mut price);
        if !schedules.contains(&price) {
            schedules.push(price);
        }
    }
    Some(
        json!({"billing_mode":ctx.billing_mode,"basis":"selected_candidate","schedules":schedules}),
    )
}

fn commercial_model_readiness(
    ctx: &CommercialReadinessContext<'_>,
    name: &str,
    model: &crate::config::ModelConfig,
    is_own_api_key: bool,
    is_video: bool,
    pool: Option<&niu_storage::ModelRoutePool>,
) -> (bool, Vec<&'static str>) {
    if let Some(&issue) = ctx.static_route_issues.get(name) {
        return (false, vec![issue]);
    }
    if ctx.cooling_down_models.contains(name) {
        return (false, vec!["credential_cooling_down"]);
    }
    if let Some(health) = ctx.unhealthy_models.get(name) {
        let issue = match health.status.as_str() {
            "rate_limited" => "upstream_rate_limited",
            "region_unavailable" => "upstream_region_unavailable",
            "not_found" => "upstream_model_not_found",
            _ => "upstream_refused",
        };
        return (false, vec![issue]);
    }
    if ctx.operating_mode == crate::state::OperatingMode::Internal || is_own_api_key {
        return (true, Vec::new());
    }
    if let Some(pool) = pool {
        if pool.organization_id.is_some()
            && pool
                .candidates
                .iter()
                .any(|c| c.enabled && ctx.own_api_key_models.contains(&c.alias))
        {
            return (true, Vec::new());
        }
        let mut issues = Vec::new();
        let Some(first) = pool.candidates.first() else {
            return (false, vec!["route_unavailable"]);
        };
        if model.pricing.is_none() && !ctx.provider_offer_models.contains(&first.alias) {
            issues.push("procurement_pricing_missing");
        }
        let prices = if ctx.billing_mode == "credits" {
            ctx.unit_prices
        } else {
            ctx.text_prices
        };
        let tariff = |c: &niu_storage::RoutePoolCandidate| {
            prices.get(
                if pool.billing_mode == niu_storage::RoutePoolBillingMode::PoolTariff {
                    &pool.alias
                } else {
                    &c.alias
                },
            )
        };
        if pool.candidates.iter().any(|c| tariff(c).is_none()) {
            issues.push("selling_price_missing");
        } else if ctx.billing_mode != "credits"
            && pool.candidates.iter().any(|c| {
                (ctx.paid_procurement_models.contains(&c.alias)
                    || (c.alias == first.alias && model_has_positive_procurement_rate(model)))
                    && is_zero_customer_text_price(tariff(c))
            })
        {
            issues.push("zero_price_on_paid_route");
        }
        return (issues.is_empty(), issues);
    }
    let has_procurement_pricing =
        is_video || model.pricing.is_some() || ctx.provider_offer_models.contains(name);
    let has_selling_price = if ctx.billing_mode == "credits" {
        ctx.unit_prices.contains_key(name)
    } else if is_video {
        ctx.media_priced_models.contains(name)
    } else {
        ctx.text_prices.contains_key(name)
    };
    let mut issues = Vec::new();
    if !has_procurement_pricing {
        issues.push("procurement_pricing_missing");
    }
    if !has_selling_price {
        issues.push("selling_price_missing");
    }
    if !is_video
        && ctx.billing_mode != "credits"
        && has_selling_price
        && (ctx.paid_procurement_models.contains(name)
            || model_has_positive_procurement_rate(model))
        && is_zero_customer_text_price(ctx.text_prices.get(name))
    {
        issues.push("zero_price_on_paid_route");
    }
    (issues.is_empty(), issues)
}

/// ```openapi
/// {
///   "path": "/v1/key",
///   "method": "get",
///   "operation": {
///     "operationId": "getCurrentKey",
///     "summary": "Inspect the current workspace API key",
///     "description": "Returns the customer-safe key projection: object, label, workspace_slug, workspace_name, allowed_models, expires_at_ms and last_used_at_ms (Unix milliseconds), revoked/expired flags, spending_limits (limit_nanos, committed_nanos, remaining_nanos), flat rate_limits, usage_window and allowed_cidrs. Workspace policies and live authorization still apply. Unknown usage remains explicit and model grants do not establish upstream availability. Authenticates an inference API key (via Authorization: Bearer, X-Niu-API-Key, Anthropic x-api-key, or Google x-goog-api-key), or the workspace key selected via X-Niu-Key-Id with an authorized console session. Never returns the secret token, internal platform UUIDs or Provider procurement costs.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current API key metadata, limits, and usage.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": [
///                     "object",
///                     "label",
///                     "allowed_models",
///                     "expires_at_ms",
///                     "last_used_at_ms",
///                     "revoked",
///                     "expired",
///                     "spending_limits",
///                     "rate_limits",
///                     "usage_window",
///                     "allowed_cidrs",
///                     "management_capabilities",
///                     "invocation_allowed",
///                     "invocation_protocols"
///                   ],
///                   "properties": {
///                     "invocation_allowed": {
///                       "type": "boolean",
///                       "description": "Current credential invocation authority, independent of discovery and resource management."
///                     },
///                     "invocation_protocols": {
///                       "type": "array",
///                       "items": {
///                         "type": "string",
///                         "enum": [
///                           "chat",
///                           "responses",
///                           "messages",
///                           "content",
///                           "decisions",
///                           "embeddings",
///                           "video"
///                         ]
///                       },
///                       "description": "Exact approved model interfaces. An interface outside this list is denied even when invocation_allowed is true."
///                     },
///                     "object": {
///                       "type": "string",
///                       "const": "api_key"
///                     },
///                     "label": {
///                       "type": "string"
///                     },
///                     "workspace_slug": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "description": "Public route slug of the workspace this API key belongs to."
///                     },
///                     "workspace_name": {
///                       "type": [
///                         "string",
///                         "null"
///                       ],
///                       "description": "Display name of the workspace this API key belongs to."
///                     },
///                     "allowed_models": {
///                       "type": "array",
///                       "items": {
///                         "type": "string"
///                       }
///                     },
///                     "expires_at_ms": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "format": "int64",
///                       "description": "Unix milliseconds, never seconds. Null means no automatic expiration; revocation and policies still apply."
///                     },
///                     "last_used_at_ms": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "format": "int64",
///                       "description": "Last dispatch time in Unix milliseconds, or null when no dispatch is recorded."
///                     },
///                     "revoked": {
///                       "type": "boolean"
///                     },
///                     "expired": {
///                       "type": "boolean"
///                     },
///                     "spending_limits": {
///                       "type": "array",
///                       "description": "Customer spending policies by currency. A null limit is unlimited; a null remaining value is not a zero allowance. Amounts are exact integer nanounit strings.",
///                       "items": {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "currency",
///                           "limit_nanos",
///                           "committed_nanos",
///                           "remaining_nanos"
///                         ],
///                         "properties": {
///                           "currency": {
///                             "type": "string"
///                           },
///                           "limit_nanos": {
///                             "type": [
///                               "string",
///                               "null"
///                             ],
///                             "pattern": "^[0-9]+$"
///                           },
///                           "committed_nanos": {
///                             "type": "string",
///                             "pattern": "^[0-9]+$"
///                           },
///                           "remaining_nanos": {
///                             "type": [
///                               "string",
///                               "null"
///                             ],
///                             "pattern": "^[0-9]+$"
///                           }
///                         }
///                       }
///                     },
///                     "unit_spending_limit": {
///                       "type": [
///                         "object",
///                         "null"
///                       ]
///                     },
///                     "rate_limits": {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "description": "Null policy limits mean unlimited; a known zero blocks requests under that policy.",
///                       "required": [
///                         "requests_per_minute",
///                         "tokens_per_minute",
///                         "max_concurrent_requests",
///                         "active_requests"
///                       ],
///                       "properties": {
///                         "requests_per_minute": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         },
///                         "tokens_per_minute": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         },
///                         "max_concurrent_requests": {
///                           "type": [
///                             "integer",
///                             "null"
///                           ],
///                           "minimum": 0
///                         },
///                         "active_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         }
///                       }
///                     },
///                     "usage_window": {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "description": "Known token subtotals are not complete usage when unknown_usage_requests is positive.",
///                       "required": [
///                         "window_seconds",
///                         "window_end",
///                         "requests",
///                         "known_usage_requests",
///                         "unknown_usage_requests",
///                         "known_prompt_tokens",
///                         "known_completion_tokens"
///                       ],
///                       "properties": {
///                         "window_seconds": {
///                           "type": "integer",
///                           "const": 60
///                         },
///                         "window_end": {
///                           "type": "string",
///                           "format": "date-time"
///                         },
///                         "requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "known_usage_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "unknown_usage_requests": {
///                           "type": "integer",
///                           "minimum": 0
///                         },
///                         "known_prompt_tokens": {
///                           "type": "string",
///                           "pattern": "^[0-9]+$"
///                         },
///                         "known_completion_tokens": {
///                           "type": "string",
///                           "pattern": "^[0-9]+$"
///                         }
///                       }
///                     },
///                     "allowed_cidrs": {
///                       "type": [
///                         "array",
///                         "null"
///                       ],
///                       "items": {
///                         "type": "string"
///                       },
///                       "description": "Current source-IP allowlist, or null for no allowlist restriction."
///                     },
///                     "management_capabilities": {
///                       "type": "array",
///                       "maxItems": 7,
///                       "uniqueItems": true,
///                       "items": {
///                         "type": "string",
///                         "enum": [
///                           "pools:read",
///                           "pools:write",
///                           "events:read",
///                           "events:write",
///                           "evaluations:read",
///                           "evaluations:write",
///                           "activity:read"
///                         ]
///                       },
///                       "description": "Additional workspace management rights, requiring explicit browser approval. Empty by default; no platform administration."
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, revoked, expired or invalid key."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn inspect_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let mut data = state
        .store
        .key_introspection(&principal)
        .await
        .map_err(ApiError::from_store)?;
    data["management_capabilities"] = json!(
        state
            .store
            .agent_key_capabilities(principal.scope(), principal.key_id())
            .await
            .map_err(ApiError::from_store)?
    );
    Ok(Json(json!({ "data": data })))
}

/// ```openapi
/// {
///   "path": "/v1/auth/key",
///   "method": "get",
///   "operation": {
///     "operationId": "inspectAuthKey",
///     "summary": "OpenRouter-compatible alias for GET /v1/key",
///     "description": "Requires a current workspace API key. Returns the same key metadata, spending limits, rate limits, usage counters, and management capabilities payload as GET /v1/key.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Current API key metadata, limits and recent usage window counters.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "data"
///               ],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "description": "Same workspace API key introspection object returned by GET /v1/key."
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, revoked, expired or invalid key."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn inspect_auth_key(
    state: State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    inspect_key(state, headers).await
}

/// ```openapi
/// {
///   "path": "/v1/credits",
///   "method": "get",
///   "operation": {
///     "operationId": "getKeyCredits",
///     "summary": "Read customer-facing balance summary for the authenticated API key's organization",
///     "description": "Requires a current workspace API key. Returns customer-facing prepaid balance, reservations, available balance, insufficient_funds / low_balance flags per currency, and organization service_readiness. low_balance is true when available balance is <= 0 (without unlimited credit) or below the configured warning threshold. Never exposes Provider purchase prices, upstream expenses, or platform margins.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Customer balance accounts and service readiness for the authenticated key's organization.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "platform_currency": { "type": ["string", "null"] },
///                 "service_readiness": {
///                   "type": "object",
///                   "required": ["ready", "reason"],
///                   "properties": {
///                     "ready": { "type": "boolean" },
///                     "reason": { "type": ["string", "null"] }
///                   }
///                 },
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": ["currency"],
///                     "properties": {
///                       "currency": { "type": "string" },
///                       "insufficient_funds": { "type": "boolean" },
///                       "low_balance": { "type": "boolean" },
///                       "spendable_in_platform_currency": { "type": "boolean" }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, revoked, expired or invalid key."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
fn annotate_credits_platform_currency(
    mut summary: Vec<Value>,
    platform_currency: Option<&str>,
) -> Vec<Value> {
    for entry in &mut summary {
        if let Some(obj) = entry.as_object_mut() {
            let entry_currency = obj.get("currency").and_then(Value::as_str);
            let spendable = platform_currency.is_none_or(|pc| entry_currency == Some(pc));
            obj.insert(
                "spendable_in_platform_currency".to_owned(),
                Value::Bool(spendable),
            );
            let unlimited = obj
                .get("unlimited_credit")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let available_nanos = obj
                .get("available_nanos")
                .and_then(Value::as_str)
                .and_then(|value| value.parse::<i128>().ok());
            let insufficient_funds = !unlimited && available_nanos.is_some_and(|nanos| nanos <= 0);
            obj.insert(
                "insufficient_funds".to_owned(),
                Value::Bool(insufficient_funds),
            );
            if insufficient_funds {
                obj.insert("low_balance".to_owned(), Value::Bool(true));
            }
        }
    }
    summary
}

async fn credits_service_readiness(state: &AppState, organization: uuid::Uuid) -> Value {
    match crate::payments::readiness::inspect_organization(state, Some(organization)).await {
        Ok(readiness) => json!({
            "ready": readiness.ready,
            "reason": readiness.reason,
        }),
        Err(_) => json!({
            "ready": false,
            "reason": "readiness_unavailable",
        }),
    }
}

async fn key_credits(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_discovery_api_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let organization = principal.scope().organization_id;
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?;
    let summary = state
        .store
        .customer_balance_summary(organization)
        .await
        .map_err(ApiError::from_store)?;
    let data = annotate_credits_platform_currency(summary, platform_currency.as_deref());
    let service_readiness = credits_service_readiness(&state, organization).await;
    Ok(Json(json!({
        "platform_currency": platform_currency,
        "service_readiness": service_readiness,
        "data": data
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreditsQuery {
    organization_id: Option<uuid::Uuid>,
}

/// ```openapi
/// {
///   "path": "/api/v1/credits",
///   "method": "get",
///   "operation": {
///     "operationId": "getOrganizationCredits",
///     "summary": "Read customer-facing balance summary for the active or selected organization",
///     "description": "Requires an authorized member session or installation credential. Defaults to the caller's active organization; installation callers may pass organization_id. Returns customer-facing balance summaries (with insufficient_funds and low_balance flags) and organization service_readiness only, never Provider purchase costs or platform margins.",
///     "security": [
///       {
///         "bearerAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "organization_id",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "Optional organization UUID. Defaults to the active session organization."
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Customer balance summary and service readiness for the resolved organization.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "platform_currency": { "type": ["string", "null"] },
///                 "service_readiness": {
///                   "type": "object",
///                   "required": ["ready", "reason"],
///                   "properties": {
///                     "ready": { "type": "boolean" },
///                     "reason": { "type": ["string", "null"] }
///                   }
///                 },
///                 "data": {
///                   "type": "array",
///                   "items": {
///                     "type": "object",
///                     "required": ["currency"],
///                     "properties": {
///                       "currency": { "type": "string" },
///                       "insufficient_funds": { "type": "boolean" },
///                       "low_balance": { "type": "boolean" },
///                       "spendable_in_platform_currency": { "type": "boolean" }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Installation caller omitted organization_id."
///       },
///       "401": {
///         "description": "Authentication required."
///       },
///       "404": {
///         "description": "Organization missing or outside authorized scope."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn admin_credits(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CreditsQuery>,
) -> Result<Json<Value>, ApiError> {
    let auth = state
        .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let organization = match &auth {
        crate::state::AdminAuthorization::Installation => {
            query.organization_id.ok_or_else(|| {
                ApiError::invalid_request(
                    "organization_id is required for installation credentials",
                )
            })?
        }
        crate::state::AdminAuthorization::Operator(operator) => query
            .organization_id
            .unwrap_or(operator.scope.organization_id),
    };
    if !auth.permits_billing_account(organization) {
        return Err(ApiError::not_found());
    }
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?;
    let summary = state
        .store
        .customer_balance_summary(organization)
        .await
        .map_err(ApiError::from_store)?;
    let data = annotate_credits_platform_currency(summary, platform_currency.as_deref());
    let service_readiness = credits_service_readiness(&state, organization).await;
    Ok(Json(json!({
        "platform_currency": platform_currency,
        "service_readiness": service_readiness,
        "data": data
    })))
}

/// ```openapi
/// {
///   "path": "/v1/generations",
///   "method": "get",
///   "operation": {
///     "operationId": "listGenerations",
///     "summary": "List recent generation telemetry and customer charges in the workspace",
///     "description": "Returns recent generation attempts in the authenticated API key's workspace with token usage, latency timings, execution status, failure diagnostics, and customer-facing charges. Supports bounded pagination and filtering by model, execution status, or operation_id (for retry chains). Never exposes Provider purchase costs, margins, or credentials.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "limit",
///         "in": "query",
///         "required": false,
///         "schema": { "type": "integer", "minimum": 1, "maximum": 50, "default": 20 }
///       },
///       {
///         "name": "after",
///         "in": "query",
///         "required": false,
///         "description": "Attempt UUID cursor returned in next_after.",
///         "schema": { "type": "string", "format": "uuid" }
///       },
///       {
///         "name": "model",
///         "in": "query",
///         "required": false,
///         "schema": { "type": "string", "minLength": 1, "maxLength": 200 }
///       },
///       {
///         "name": "status",
///         "in": "query",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "enum": ["confirmed_completed", "confirmed_not_executed", "may_have_executed"]
///         }
///       },
///       {
///         "name": "operation_id",
///         "in": "query",
///         "required": false,
///         "description": "Filter by Niu operation UUID to inspect all attempts in a retry chain.",
///         "schema": { "type": "string", "format": "uuid" }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Recent workspace generations.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data", "has_more", "next_after"],
///               "properties": {
///                 "data": {
///                   "type": "array",
///                   "items": { "type": "object" }
///                 },
///                 "has_more": { "type": "boolean" },
///                 "next_after": { "type": ["string", "null"], "format": "uuid" }
///               }
///             }
///           }
///         }
///       },
///       "400": { "description": "Invalid query parameter." },
///       "401": { "description": "Missing, revoked, expired or invalid key." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListGenerationsQuery {
    limit: Option<i64>,
    after: Option<uuid::Uuid>,
    model: Option<String>,
    status: Option<String>,
    operation_id: Option<uuid::Uuid>,
    task_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetGenerationQuery {
    id: String,
}

fn customer_charge_status_label(status: &str) -> &'static str {
    match status {
        "charged" => "Charged",
        "not_charged" => "Not charged",
        "owner_funded" => "Owner funded (BYOK)",
        "pending" => "Pending settlement",
        "unpriced" => "Unpriced",
        _ => "Unknown",
    }
}

fn generation_entry_json(entry: &niu_storage::GatewayActivityEntry) -> Result<Value, ApiError> {
    let raw = serde_json::to_value(entry)
        .map_err(|_| ApiError::invalid_request("Generation serialization failed"))?;
    let charge_nanos = entry
        .customer_charge_nanos
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| {
            entry
                .customer_unit_charge
                .as_ref()
                .and_then(|u| u.get("net_atoms"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<i64>().ok())
        });
    let amount_decimal = charge_nanos.map(crate::customer_response::format_nanos_decimal);
    let cost = charge_nanos.map(crate::customer_response::nanos_to_json_number);
    let status_label = customer_charge_status_label(&entry.customer_charge_status);
    Ok(json!({
        "id": entry.attempt_id,
        "reference": entry.reference,
        "completion_id": entry.completion_id,
        "operation_id": entry.operation_id,
        "task_id": entry.task_id,
        "model": entry.model,
        "provider_model": entry.provider_model,
        "request_kind": raw.get("request_kind").cloned().unwrap_or(Value::Null),
        "created_at": entry.created_at,
        "dispatched_at": entry.dispatched_at,
        "completed_at": entry.completed_at,
        "duration_ms": entry.duration_ms,
        "execution": raw.get("execution").cloned().unwrap_or(Value::Null),
        "usage_confidence": raw.get("usage_confidence").cloned().unwrap_or(Value::Null),
        "usage": {
            "prompt_tokens": raw.get("prompt_tokens").cloned().unwrap_or(Value::Null),
            "completion_tokens": raw.get("completion_tokens").cloned().unwrap_or(Value::Null),
            "cached_input_tokens": raw.get("cached_input_tokens").cloned().unwrap_or(Value::Null),
            "cache_write_input_tokens": raw.get("cache_write_input_tokens").cloned().unwrap_or(Value::Null),
            "reasoning_output_tokens": raw.get("reasoning_output_tokens").cloned().unwrap_or(Value::Null),
        },
        "total_cost": cost,
        "customer_charge": {
            "status": raw.get("customer_charge_status").cloned().unwrap_or(Value::Null),
            "hold_status": entry.customer_hold_status,
            "status_label": status_label,
            "currency": raw.get("customer_charge_currency").cloned().unwrap_or(Value::Null),
            "amount_nanos": raw.get("customer_charge_nanos").cloned().unwrap_or(Value::Null),
            "amount_decimal": amount_decimal,
            "cost": cost,
            "unit": raw.get("customer_unit_charge").cloned().unwrap_or(Value::Null),
        },
        "timing": raw.get("timing").cloned().unwrap_or(Value::Null),
        "finish_reasons": raw.get("finish_reasons").cloned().unwrap_or(Value::Null),
        "failure": raw.get("failure").cloned().unwrap_or(Value::Null),
        "output_guardrail_outcome": raw.get("output_guardrail_outcome").cloned().unwrap_or(Value::Null),
    }))
}

async fn list_generations(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<ListGenerationsQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid_request("Invalid generation list query parameters"))?;
    let limit = query.limit.unwrap_or(20);
    if !(1..=50).contains(&limit) {
        return Err(ApiError::invalid_request("limit must be between 1 and 50"));
    }
    if let Some(model) = &query.model
        && (model.is_empty() || model.len() > 200)
    {
        return Err(ApiError::invalid_request(
            "model must be between 1 and 200 characters",
        ));
    }
    if let Some(task_id) = &query.task_id
        && (task_id.is_empty()
            || task_id.len() > 200
            || !task_id.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return Err(ApiError::invalid_request(
            "task_id must contain 1 to 200 printable ASCII characters",
        ));
    }
    if let Some(status) = &query.status
        && !matches!(
            status.as_str(),
            "confirmed_completed" | "confirmed_not_executed" | "may_have_executed"
        )
    {
        return Err(ApiError::invalid_request(
            "status must be confirmed_completed, confirmed_not_executed, or may_have_executed",
        ));
    }
    let workspace_wide = state
        .store
        .agent_key_has_capability(principal.scope(), principal.key_id(), "activity:read")
        .await
        .map_err(ApiError::from_store)?;
    let filter = niu_storage::GatewayActivityFilter {
        api_key_id: if workspace_wide {
            None
        } else {
            Some(principal.key_id())
        },
        operation_id: query.operation_id,
        model_alias: query.model,
        execution: query.status,
        task_id: query.task_id,
        ..Default::default()
    };
    let mut rows = state
        .store
        .gateway_activity(principal.scope(), query.after, limit + 1, &filter)
        .await
        .map_err(ApiError::from_store)?;
    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_after = if has_more {
        rows.last().map(|row| row.attempt_id)
    } else {
        None
    };
    let data = rows
        .iter()
        .map(generation_entry_json)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(json!({
        "data": data,
        "has_more": has_more,
        "next_after": next_after,
    })))
}

/// ```openapi
/// {
///   "path": "/v1/generations/{id}",
///   "method": "get",
///   "operation": {
///     "operationId": "getGeneration",
///     "summary": "Get generation usage, latency, and customer charge by ID",
///     "description": "Returns token breakdown, latency/timing observations, execution status, and customer-facing charge for a generation attempt in the authenticated key's workspace. Accepts either the Niu attempt UUID (from x-niu-attempt-id / x-niu-generation-id response headers) or the returned completion ID (gen-..., chatcmpl-..., resp_..., msg_...). Never exposes Provider purchase costs, platform margins, or upstream credentials.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "description": "Niu attempt UUID (x-niu-attempt-id / x-niu-generation-id response header) or returned completion ID (gen-..., chatcmpl-..., resp_..., msg_...).",
///         "schema": {
///           "type": "string"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Generation telemetry and customer charge.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": ["data"],
///               "properties": {
///                 "data": {
///                   "type": "object",
///                   "required": [
///                     "id",
///                     "operation_id",
///                     "model",
///                     "request_kind",
///                     "created_at",
///                     "execution",
///                     "usage_confidence",
///                     "usage",
///                     "customer_charge"
///                   ],
///                   "properties": {
///                     "id": { "type": "string", "format": "uuid" },
///                     "reference": { "type": "string", "description": "Readable request reference for support." },
///                     "operation_id": { "type": "string", "format": "uuid" },
///                     "task_id": { "type": ["string", "null"] },
///                     "model": { "type": "string" },
///                     "provider_model": { "type": ["string", "null"] },
///                     "request_kind": { "type": "string", "enum": ["inference", "video"] },
///                     "created_at": { "type": "string", "format": "date-time" },
///                     "dispatched_at": { "type": ["string", "null"], "format": "date-time" },
///                     "completed_at": { "type": ["string", "null"], "format": "date-time" },
///                     "duration_ms": { "type": ["integer", "null"] },
///                     "execution": { "type": "string" },
///                     "usage_confidence": { "type": "string" },
///                     "usage": {
///                       "type": "object",
///                       "required": [
///                         "prompt_tokens",
///                         "completion_tokens",
///                         "cached_input_tokens",
///                         "cache_write_input_tokens",
///                         "reasoning_output_tokens"
///                       ],
///                       "properties": {
///                         "prompt_tokens": { "type": ["string", "null"] },
///                         "completion_tokens": { "type": ["string", "null"] },
///                         "cached_input_tokens": { "type": ["string", "null"] },
///                         "cache_write_input_tokens": { "type": ["string", "null"] },
///                         "reasoning_output_tokens": { "type": ["string", "null"] }
///                       }
///                     },
///                     "customer_charge": {
///                       "type": "object",
///                       "required": ["status", "currency", "amount_nanos"],
///                       "properties": {
///                         "hold_status": { "type": "string", "enum": ["active", "closed", "none"], "description": "Current reservation, independent of charge status." },
///                         "status": { "type": "string" },
///                         "currency": { "type": ["string", "null"] },
///                         "amount_nanos": { "type": ["string", "null"] },
///                         "unit": { "type": ["object", "null"] }
///                       }
///                     },
///                     "timing": { "type": ["object", "null"] },
///                     "finish_reasons": { "type": ["array", "null"] },
///                     "failure": { "type": ["object", "null"] },
///                     "output_guardrail_outcome": { "type": ["string", "null"] }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Missing, revoked, expired or invalid key."
///       },
///       "404": {
///         "description": "Generation not found in workspace."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
async fn resolve_generation_by_id(
    state: &AppState,
    principal: &niu_storage::Principal,
    raw_id: &str,
) -> Result<Json<Value>, ApiError> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 200
        || !trimmed.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(ApiError::invalid_request(
            "Generation id must be a valid UUID or completion id",
        ));
    }
    let workspace_wide = state
        .store
        .agent_key_has_capability(principal.scope(), principal.key_id(), "activity:read")
        .await
        .map_err(ApiError::from_store)?;
    let entry = state
        .store
        .gateway_request_by_id_or_completion_id(
            principal.scope(),
            trimmed,
            if workspace_wide {
                None
            } else {
                Some(principal.key_id())
            },
        )
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({
        "data": generation_entry_json(&entry)?
    })))
}

async fn get_generation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    resolve_generation_by_id(&state, &principal, &id).await
}

/// ```openapi
/// {"path":"/v1/generation","method":"get","operation":{"operationId":"getGenerationByQuery","summary":"Get generation usage and customer charge by query parameter id","description":"OpenRouter-compatible alias for GET /v1/generations/{id}. Accepts either the Niu attempt UUID or the returned completion ID (chatcmpl-..., resp_..., msg_...) scoped to the caller's API key (or workspace when activity:read is granted).","security":[{"bearerAuth":[]},{"niuApiKeyAuth":[]}],"parameters":[{"name":"id","in":"query","required":true,"schema":{"type":"string"}}],"responses":{"200":{"description":"Generation telemetry and customer charge"},"400":{"description":"Invalid generation id"},"401":{"description":"Authentication required"},"404":{"description":"Generation not found"}},"x-niu-implementation":"implemented"}}
/// ```
async fn get_generation_by_query(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<GetGenerationQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid_request("Provide an id query parameter"))?;
    resolve_generation_by_id(&state, &principal, &query.id).await
}

fn sanitize_public_unit_price(mut value: Value) -> Value {
    if let Some(obj) = value.as_object_mut() {
        obj.remove("revision");
        obj.remove("definition_revision");
        if let Some(media) = obj.get_mut("media_tariffs").and_then(Value::as_array_mut) {
            for item in media {
                if let Some(entry) = item.as_object_mut() {
                    entry.remove("revision");
                    entry.remove("definition_revision");
                }
            }
        }
    }
    value
}

pub(in crate::web) async fn public_catalog_models_snapshot(
    state: &AppState,
) -> Result<(String, Vec<Value>), ApiError> {
    let prices = state
        .store
        .public_standard_text_prices()
        .await
        .map_err(ApiError::from_store)?;
    let media_priced_models = state
        .store
        .public_standard_media_priced_models()
        .await
        .map_err(ApiError::from_store)?;
    let (billing_mode, unit_prices) = state
        .store
        .customer_unit_model_prices()
        .await
        .map_err(ApiError::from_store)?;
    let provider_offer_models = state
        .store
        .active_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let paid_procurement_models = state
        .store
        .active_paid_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let empty_own_api_key = std::collections::BTreeSet::new();
    let sanitized_unit_prices: std::collections::BTreeMap<String, Value> = unit_prices
        .into_iter()
        .map(|(alias, value)| (alias, sanitize_public_unit_price(value)))
        .collect();
    let catalog = crate::vendors::generation_catalog_with_pools(
        state,
        None,
        None,
        Some(if billing_mode == "credits" {
            &sanitized_unit_prices
        } else {
            &prices
        }),
    )
    .await?;
    let data: Vec<_> = catalog
        .models
        .iter()
        .filter(|(_, model)| model.public_catalog)
        .filter_map(|(name, model)| {
            let internal_shared = catalog
                .routes
                .get(name)
                .is_some_and(niu_storage::VendorCatalogRoute::is_internal_shared);
            let video_configuration = catalog
                .routes
                .get(name)
                .filter(|route| route.model.capabilities.get("video_schema").is_some())
                .map(super::inference::video_models::configured_preview);
            let readiness_ctx = CommercialReadinessContext {
                operating_mode: state.operating_mode,
                billing_mode: &billing_mode,
                text_prices: &prices,
                media_priced_models: &media_priced_models,
                unit_prices: &sanitized_unit_prices,
                provider_offer_models: &provider_offer_models,
                paid_procurement_models: &paid_procurement_models,
                cooling_down_models: &catalog.cooling_down_models,
                unhealthy_models: &catalog.unhealthy_models,
                static_route_issues: &catalog.static_route_issues,
                own_api_key_models: &empty_own_api_key,
            };
            let (callable, _) = commercial_model_readiness(
                &readiness_ctx,
                name,
                model,
                internal_shared,
                video_configuration.is_some(),
                catalog.pools.get(name),
            );
            let price_alias = selling_alias(name,catalog.pools.get(name));
            if !callable {
                return None;
            }
            let billing_source = if internal_shared {
                "own_api_key"
            } else {
                "niu_credits"
            };
            let customer_pricing = if !internal_shared && billing_mode != "credits" {
                prices.get(price_alias).cloned().map(|mut value| {
                    enrich_customer_pricing_decimals(&mut value);
                    value
                })
            } else {
                None
            };
            let customer_unit_pricing = if !internal_shared && billing_mode == "credits" {
                sanitized_unit_prices.get(price_alias).cloned().map(|mut value| {
                    enrich_customer_pricing_decimals(&mut value);
                    value
                })
            } else {
                None
            };
            let created = model.catalog.created.unwrap_or(DEFAULT_MODEL_CREATED_UNIX);
            let is_video = video_configuration.is_some();
            let base_caps = full_model_capabilities(name, model, is_video);
            let max_output_tokens = public_model_max_output_tokens(model, &base_caps, is_video);
            let architecture = model_architecture(name, model, is_video);
            let pricing = openrouter_compatible_pricing(customer_pricing.as_ref());
            let display_name = model.catalog.name.as_deref().unwrap_or(name.as_str());
            let catalog_capabilities = {
                let mut caps = base_caps
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                caps.insert("supports_embeddings".to_owned(), json!(model.supports_embeddings));
                caps.insert(
                    "supports_embedding_dimensions".to_owned(),
                    json!(model.supports_embedding_dimensions),
                );
                caps.insert(
                    "supports_embedding_base64".to_owned(),
                    json!(model.supports_embedding_base64),
                );
                caps.insert("supports_tool_calls".to_owned(), json!(model.supports_tool_calls));
                caps.insert(
                    "supports_streaming_tool_calls".to_owned(),
                    json!(model.supports_streaming_tool_calls),
                );
                caps.insert(
                    "supports_structured_output".to_owned(),
                    json!(model.supports_structured_output),
                );
                caps.insert("supports_messages".to_owned(), json!(model.supports_messages));
                caps.insert(
                    "supports_messages_streaming".to_owned(),
                    json!(model.supports_messages_streaming),
                );
                caps.insert(
                    "supports_messages_tools".to_owned(),
                    json!(model.supports_messages_tools),
                );
                caps.insert(
                    "supports_messages_streaming_tools".to_owned(),
                    json!(model.supports_messages_streaming_tools),
                );
                caps.insert(
                    "supports_generate_content".to_owned(),
                    json!(model.supports_generate_content),
                );
                caps.insert(
                    "supports_generate_content_streaming".to_owned(),
                    json!(model.supports_generate_content_streaming),
                );
                caps.insert("supports_responses".to_owned(), json!(model.supports_responses));
                Value::Object(caps)
            };
            Some(json!({
                "id": name,
                "object": "model",
                "created": created,
                "owned_by": "niu",
                "name": display_name,
                "description": model.catalog.description,
                "public_catalog": model.public_catalog,
                "callable": true,
                "context_length": model.catalog.context_length,
                "max_output_tokens": max_output_tokens,
                "catalog": model.catalog.customer_metadata(),
                "architecture": architecture,
                "pricing": pricing,
                "billing_mode": billing_mode,
                "billing_source": billing_source,
                "candidate_pricing": candidate_pricing(catalog.pools.get(name), &readiness_ctx),
                "customer_pricing": customer_pricing,
                "customer_unit_pricing": customer_unit_pricing,
                "generation_capabilities": configured_generation_capabilities(name, model, video_configuration),
                "capabilities": catalog_capabilities
            }))
        })
        .collect();
    Ok((billing_mode, data))
}

async fn catalog_models(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (billing_mode, data) = public_catalog_models_snapshot(&state).await?;
    Ok(Json(json!({
        "object": "list",
        "billing_mode": billing_mode,
        "data": data
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminModelScope {
    organization_id: Option<uuid::Uuid>,
    project_id: Option<uuid::Uuid>,
    include_uncallable: Option<bool>,
}

/// Catalog descriptions cannot override the actual Video-only route boundary.
/// OpenAI-compatible Chat Completions routes whose `/v1/models` response omits
/// OpenRouter-style `output_modalities` are Chat-capable unless the identifier
/// explicitly denotes a non-chat modality (video/image/audio/embedding).
fn configured_generation_capabilities(
    alias: &str,
    model: &crate::config::ModelConfig,
    video: Option<bool>,
) -> Value {
    let chat = if video.is_some() || !model.protocol().supports_chat_completions() {
        Some(false)
    } else if !model.catalog.output_modalities.is_empty() {
        Some(
            model
                .catalog
                .output_modalities
                .iter()
                .any(|output| output == "text"),
        )
    } else if niu_media::has_non_chat_modality_token(alias)
        || niu_media::has_non_chat_modality_token(&model.upstream_model)
    {
        None
    } else {
        Some(true)
    };
    let image =
        video.is_none() && super::inference::model_supports_image_output_for_alias(alias, model);
    json!({"chat":chat,"image":image,"video":video.unwrap_or(false)})
}

async fn admin_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(scope): Query<AdminModelScope>,
) -> Result<Json<Value>, ApiError> {
    let authorization = state
        .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let organization_id = scope.organization_id.or(match authorization {
        crate::state::AdminAuthorization::Installation => None,
        crate::state::AdminAuthorization::Operator(operator) => {
            Some(operator.scope.organization_id)
        }
    });
    if organization_id.is_some_and(|id| !authorization.permits_organization(id)) {
        return Err(ApiError::not_found());
    }
    let (billing_mode, mut unit_prices) = state
        .store
        .customer_unit_model_prices()
        .await
        .map_err(ApiError::from_store)?;
    let provider_offer_models = state
        .store
        .active_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let paid_procurement_models = state
        .store
        .active_paid_text_provider_offer_aliases()
        .await
        .map_err(ApiError::from_store)?;
    let mut prices = std::collections::BTreeMap::new();
    let mut readiness_text_prices = std::collections::BTreeMap::new();
    let media_priced_models;
    let mut personal_models = std::collections::BTreeSet::new();
    if let Some(project_id) = scope.project_id {
        let organization_id = organization_id.ok_or_else(ApiError::not_found)?;
        let workspace_scope = niu_storage::TenantScope {
            organization_id,
            project_id,
        };
        if !authorization.permits_project(workspace_scope)
            || state
                .store
                .workspaces(Some(organization_id), Some(project_id))
                .await
                .map_err(ApiError::from_store)?
                .is_empty()
        {
            return Err(ApiError::not_found());
        }
        prices = state
            .store
            .customer_model_prices(workspace_scope)
            .await
            .map_err(ApiError::from_store)?;
        media_priced_models = state
            .store
            .workspace_media_priced_models(workspace_scope)
            .await
            .map_err(ApiError::from_store)?;
        // Personal credentials do not incur a Niu customer tariff.
        for route in state
            .store
            .accessible_vendor_routes(
                organization_id,
                state.operating_mode == crate::state::OperatingMode::Internal,
            )
            .await
            .map_err(ApiError::from_store)?
        {
            prices.remove(&route.model.alias);
            unit_prices.remove(&route.model.alias);
            personal_models.insert(route.model.alias);
        }
    } else {
        readiness_text_prices = state
            .store
            .public_standard_text_prices()
            .await
            .map_err(ApiError::from_store)?;
        media_priced_models = state
            .store
            .public_standard_media_priced_models()
            .await
            .map_err(ApiError::from_store)?;
        if let Some(organization_id) = organization_id {
            for route in state
                .store
                .accessible_vendor_routes(
                    organization_id,
                    state.operating_mode == crate::state::OperatingMode::Internal,
                )
                .await
                .map_err(ApiError::from_store)?
            {
                personal_models.insert(route.model.alias);
            }
        }
    }
    let effective_text_prices = if scope.project_id.is_some() {
        &prices
    } else {
        &readiness_text_prices
    };
    let catalog = crate::vendors::generation_catalog_with_pools(
        &state,
        organization_id,
        scope.project_id,
        Some(if billing_mode == "credits" {
            &unit_prices
        } else {
            effective_text_prices
        }),
    )
    .await?;
    let provider_names = if authorization.can_manage_platform() {
        let ids: std::collections::BTreeSet<_> = catalog
            .routes
            .values()
            .filter_map(|route| route.provider_id)
            .collect();
        state
            .store
            .catalog_provider_names(&ids.into_iter().collect::<Vec<_>>())
            .await
            .map_err(ApiError::from_store)?
    } else {
        Default::default()
    };
    let include_uncallable = scope
        .include_uncallable
        .unwrap_or(authorization.is_installation() && scope.project_id.is_none());
    let data: Vec<_> = catalog
        .models
        .iter()
        .filter_map(|(name, model)| {
            // Funding ownership is independent of whether a selling price exists.
            // Only report it after the requested workspace has been authorized.
            let is_own_api_key = personal_models.contains(name)
                || name.starts_with("codex/")
                || catalog
                    .routes
                    .get(name)
                    .is_some_and(niu_storage::VendorCatalogRoute::is_internal_shared);
            let billing_source = scope.project_id.map(|_| {
                if personal_models.contains(name) {
                    "own_api_key"
                } else {
                    "niu_credits"
                }
            });
            let video_configuration = catalog
                .routes
                .get(name)
                .filter(|route| route.model.capabilities.get("video_schema").is_some())
                .map(super::inference::video_models::configured_preview);
            let readiness_ctx = CommercialReadinessContext {
                operating_mode: state.operating_mode,
                billing_mode: &billing_mode,
                text_prices: effective_text_prices,
                media_priced_models: &media_priced_models,
                unit_prices: &unit_prices,
                provider_offer_models: &provider_offer_models,
                paid_procurement_models: &paid_procurement_models,
                cooling_down_models: &catalog.cooling_down_models,
                unhealthy_models: &catalog.unhealthy_models,
                static_route_issues: &catalog.static_route_issues,
                own_api_key_models: &personal_models,
            };
            let (callable, readiness_issues) = commercial_model_readiness(
                &readiness_ctx,
                name,
                model,
                is_own_api_key,
                video_configuration.is_some(),
                catalog.pools.get(name),
            );
            let price_alias = selling_alias(name,catalog.pools.get(name));
            if !callable && !include_uncallable {
                return None;
            }
            let generation_capabilities =
                configured_generation_capabilities(name, model, video_configuration);
            let capabilities = json!({
                "supports_embeddings": model.supports_embeddings,
                "supports_embedding_dimensions": model.supports_embedding_dimensions,
                "supports_embedding_base64": model.supports_embedding_base64,
                "supports_tool_calls": model.supports_tool_calls,
                "supports_streaming_tool_calls": model.supports_streaming_tool_calls,
                "supports_structured_output": model.supports_structured_output,
                "supports_messages": model.supports_messages,
                "supports_messages_streaming": model.supports_messages_streaming,
                "supports_messages_tools": model.supports_messages_tools,
                "supports_messages_streaming_tools": model.supports_messages_streaming_tools,
                "supports_generate_content": model.supports_generate_content,
                "supports_generate_content_streaming": model.supports_generate_content_streaming,
                "supports_responses": model.supports_responses,
                "image_generation": video_configuration.is_none() && super::inference::model_supports_image_output_for_alias(name, model)
            });
            if authorization.is_installation() {
                Some(json!({
                    "id": name,
                    "provider": model.provider,
                    "provider_name": catalog.routes.get(name).and_then(|route| route.provider_id).and_then(|id| provider_names.get(&id)),
                    "upstream_model": model.upstream_model,
                    "public_catalog": model.public_catalog,
                    "callable": callable,
                    "readiness_issues": readiness_issues,
                    "catalog": model.catalog.customer_metadata(),
                    "candidate_pricing": candidate_pricing(catalog.pools.get(name), &readiness_ctx),
                "customer_pricing": effective_text_prices.get(price_alias),
                    "customer_unit_pricing": unit_prices.get(price_alias),
                    "billing_mode": billing_mode,
                    "billing_source": billing_source,
                    "generation_capabilities": generation_capabilities,
                    "supports_embeddings": model.supports_embeddings,
                    "supports_embedding_dimensions": model.supports_embedding_dimensions,
                    "supports_embedding_base64": model.supports_embedding_base64,
                    "supports_tool_calls": model.supports_tool_calls,
                    "supports_streaming_tool_calls": model.supports_streaming_tool_calls,
                    "supports_structured_output": model.supports_structured_output,
                    "supports_messages": model.supports_messages,
                    "supports_messages_streaming": model.supports_messages_streaming,
                    "supports_messages_tools": model.supports_messages_tools,
                    "supports_messages_streaming_tools": model.supports_messages_streaming_tools,
                    "supports_generate_content": model.supports_generate_content,
                    "supports_generate_content_streaming": model.supports_generate_content_streaming,
                    "supports_responses": model.supports_responses
                }))
            } else {
                let mut entry = json!({
                    "id": name,
                    "public_catalog": model.public_catalog,
                    "callable": callable,
                    "readiness_issues": readiness_issues,
                    "catalog": model.catalog.customer_metadata(),
                    "candidate_pricing": candidate_pricing(catalog.pools.get(name), &readiness_ctx),
                "customer_pricing": effective_text_prices.get(price_alias),
                    "customer_unit_pricing": unit_prices.get(price_alias),
                    "billing_mode": billing_mode,
                    "billing_source": billing_source,
                    "generation_capabilities": generation_capabilities,
                    "capabilities": capabilities
                });
                if let Some(name) = catalog.routes.get(name).and_then(|route| route.provider_id).and_then(|id| provider_names.get(&id)) {
                    entry["provider_name"] = json!(name);
                }
                Some(entry)
            }
        })
        .collect();
    Ok(Json(json!({"data": data, "billing_mode": billing_mode})))
}

fn process_metrics_identity() -> &'static (String, u64) {
    static IDENTITY: std::sync::OnceLock<(String, u64)> = std::sync::OnceLock::new();
    IDENTITY.get_or_init(|| {
        let instance_id = std::env::var("NIU_INSTANCE_ID")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let started_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        (instance_id, started_at_ms)
    })
}

async fn admin_metrics(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let authorization = state
        .authorize_admin_headers(&headers, niu_storage::AdminPermission::Read)
        .await?;
    if !authorization.is_installation() {
        return Err(ApiError::forbidden());
    }
    let usage = state.usage.snapshot();
    let (instance_id, started_at_ms) = process_metrics_identity();
    Ok(Json(json!({
        "instance_id": instance_id,
        "started_at_ms": started_at_ms,
        "requests_total": state.requests.load(Ordering::Relaxed),
        "requests_failed": state.failures.load(Ordering::Relaxed),
        "prompt_tokens": usage.prompt_tokens,
        "completion_tokens": usage.completion_tokens,
        "usage": usage
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_request_id_is_generated_or_preserved() {
        let empty = HeaderMap::new();
        let generated = resolve_or_generate_request_id(&empty);
        assert!(uuid::Uuid::parse_str(&generated).is_ok());

        let mut valid = HeaderMap::new();
        valid.insert("x-request-id", HeaderValue::from_static("req_edge_12345"));
        assert_eq!(resolve_or_generate_request_id(&valid), "req_edge_12345");

        let mut invalid = HeaderMap::new();
        invalid.insert("x-request-id", HeaderValue::from_static("bad space id"));
        let replaced = resolve_or_generate_request_id(&invalid);
        assert_ne!(replaced, "bad space id");
        assert!(uuid::Uuid::parse_str(&replaced).is_ok());
    }

    #[test]
    fn route_registration_and_alias_parity() {
        let source = include_str!("routes.rs");
        assert!(
            !source.contains(concat!(".dual_", "route(")),
            "retired dual_route must not reappear"
        );
        let mut expanded = std::collections::BTreeMap::<String, String>::new();
        let mut cursor = 0;
        while let Some(pos) = source[cursor..].find(".route(") {
            let open = cursor + pos + ".route(".len();
            let trimmed = source[open..].trim_start();
            if !trimmed.starts_with('"') {
                cursor = open;
                continue;
            }
            let quote_offset = source[open..].find('"').unwrap();
            let start = open + quote_offset + 1;
            let end_quote = source[start..].find('"').unwrap() + start;
            let path = &source[start..end_quote];
            assert!(
                !path.starts_with(concat!("/admin/", "v1")),
                "retired admin/v1 route found: {path}"
            );
            assert!(
                !path.contains(concat!("/pro", "jects")),
                "retired projects route found: {path}"
            );
            assert!(
                !path.starts_with(concat!("/api/v1/plat", "form/"))
                    && !path.starts_with(concat!("/api/v1/vend", "ors"))
                    && !path.starts_with(concat!("/api/v1/prov", "iders"))
                    && !path.starts_with(concat!("/api/v1/oper", "ators"))
                    && path != concat!("/v1/bran", "ding")
                    && path != concat!("/v1/curr", "ency"),
                "retired pre-v0.4 route found: {path}"
            );
            if path.starts_with("/enterprise") || path.starts_with("/api/plugins") {
                cursor = end_quote + 1;
                continue;
            }
            let call_start = end_quote + 1;
            let mut depth = 1usize;
            let mut idx = call_start;
            let bytes = source.as_bytes();
            while idx < bytes.len() && depth > 0 {
                match bytes[idx] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                idx += 1;
            }
            let body: String = source[call_start..idx - 1].split_whitespace().collect();
            assert!(
                expanded.insert(path.to_owned(), body).is_none(),
                "duplicate route {path}"
            );
            cursor = idx;
        }
        assert!(!expanded.is_empty());
    }

    #[tokio::test]
    async fn root_openapi_json_and_yaml_serve_public_contract() {
        let (json_headers, json_body) = openapi_json().await;
        assert_eq!(json_headers[0].1, "application/json; charset=utf-8");
        let parsed: Value = serde_json::from_str(json_body).expect("valid OpenAPI JSON");
        assert_eq!(parsed["openapi"], "3.1.0");
        assert!(parsed["paths"]["/v1/chat/completions"].is_object());
        assert!(parsed["paths"]["/v1/credits"].is_object());
        assert!(parsed["paths"]["/api/v1/admin/customers"].is_null());

        let (yaml_headers, yaml_body) = openapi_yaml().await;
        assert_eq!(yaml_headers[0].1, "application/yaml; charset=utf-8");
        assert!(yaml_body.contains("openapi: 3.1.0"));
        assert!(yaml_body.contains("/v1/chat/completions:"));
    }

    #[test]
    fn sanitize_public_unit_price_strips_internal_revisions() {
        let input = json!({
            "revision": "11111111-1111-1111-1111-111111111111",
            "definition_revision": "22222222-2222-2222-2222-222222222222",
            "unit_name": "Credits",
            "display_precision": 2,
            "atoms_per_unit": "1000000000",
            "prompt_rate": "100",
            "completion_rate": "200",
            "media_tariffs": [
                {
                    "revision": "33333333-3333-3333-3333-333333333333",
                    "definition_revision": "44444444-4444-4444-4444-444444444444",
                    "channel": "default",
                    "resolution": "720p",
                    "reference_video": false,
                    "meter": "second",
                    "price": { "amount_atoms": "500" }
                }
            ]
        });
        let sanitized = sanitize_public_unit_price(input);
        assert!(sanitized.get("revision").is_none());
        assert!(sanitized.get("definition_revision").is_none());
        assert_eq!(sanitized["unit_name"], "Credits");
        let media = sanitized["media_tariffs"][0].as_object().unwrap();
        assert!(!media.contains_key("revision"));
        assert!(!media.contains_key("definition_revision"));
        assert_eq!(media["channel"], "default");
    }

    #[test]
    fn enrich_customer_pricing_exposes_effective_fallbacks_preserves_null_zero_tiers_and_unknown() {
        // 1. Unspecified category rates inherit ordinary prompt/completion while keeping raw null.
        let mut fallback = json!({
            "currency": "USD",
            "prompt_rate": "1000000000",
            "completion_rate": "2000000000",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null,
            "context_tiers": [
                {
                    "minimum_input_tokens": "200000",
                    "prompt_rate": "3000000000",
                    "completion_rate": "6000000000",
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": "0",
                    "reasoning_completion_rate": null
                }
            ]
        });
        enrich_customer_pricing_decimals(&mut fallback);
        assert!(fallback["cached_prompt_rate"].is_null());
        assert!(fallback["cache_write_prompt_rate"].is_null());
        assert!(fallback["reasoning_completion_rate"].is_null());
        assert_eq!(fallback["prompt_per_million"], "1");
        assert_eq!(fallback["completion_per_million"], "2");
        assert_eq!(fallback["cached_prompt_per_million"], "1");
        assert_eq!(fallback["cached_prompt_rate_source"], "inherits_prompt");
        assert_eq!(fallback["cache_write_prompt_per_million"], "1");
        assert_eq!(
            fallback["cache_write_prompt_rate_source"],
            "inherits_prompt"
        );
        assert_eq!(fallback["reasoning_completion_per_million"], "2");
        assert_eq!(
            fallback["reasoning_completion_rate_source"],
            "inherits_completion"
        );
        // Context tier inherits its OWN prompt/completion rates (not base schedule), and preserves explicit 0.
        let tier = &fallback["context_tiers"][0];
        assert!(tier["cached_prompt_rate"].is_null());
        assert_eq!(tier["cached_prompt_per_million"], "3");
        assert_eq!(tier["cached_prompt_rate_source"], "inherits_prompt");
        assert_eq!(tier["cache_write_prompt_rate"], "0");
        assert_eq!(tier["cache_write_prompt_per_million"], "0");
        assert_eq!(tier["cache_write_prompt_rate_source"], "explicit");
        assert_eq!(tier["reasoning_completion_per_million"], "6");
        assert_eq!(
            tier["reasoning_completion_rate_source"],
            "inherits_completion"
        );
        // OpenRouter-compatible pricing mirrors effective per-token cache read/write rates.
        let or_pricing = openrouter_compatible_pricing(Some(&fallback));
        assert_eq!(or_pricing["prompt"], "0.000001");
        assert_eq!(or_pricing["completion"], "0.000002");
        assert_eq!(or_pricing["input_cache_read"], "0.000001");
        assert_eq!(or_pricing["input_cache_write"], "0.000001");

        // 2. Explicit zero cached rate stays explicit 0 (never overwritten by prompt_rate).
        let mut explicit_zero = json!({
            "currency": "USD",
            "prompt_rate": "1000000000",
            "completion_rate": "2000000000",
            "cached_prompt_rate": "0",
            "cache_write_prompt_rate": "250000000",
            "reasoning_completion_rate": "0",
            "context_tiers": []
        });
        enrich_customer_pricing_decimals(&mut explicit_zero);
        assert_eq!(explicit_zero["cached_prompt_rate"], "0");
        assert_eq!(explicit_zero["cached_prompt_per_million"], "0");
        assert_eq!(explicit_zero["cached_prompt_rate_source"], "explicit");
        assert_eq!(explicit_zero["cache_write_prompt_per_million"], "0.25");
        assert_eq!(explicit_zero["cache_write_prompt_rate_source"], "explicit");
        assert_eq!(explicit_zero["reasoning_completion_per_million"], "0");
        assert_eq!(
            explicit_zero["reasoning_completion_rate_source"],
            "explicit"
        );
        let or_zero = openrouter_compatible_pricing(Some(&explicit_zero));
        assert_eq!(or_zero["input_cache_read"], "0");
        assert_eq!(or_zero["input_cache_write"], "0.00000025");

        // 3. Unknown base rates never fabricate effective cached/reasoning rates.
        let mut unknown = json!({
            "currency": "USD",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null
        });
        enrich_customer_pricing_decimals(&mut unknown);
        assert!(unknown.get("cached_prompt_per_million").is_none());
        assert!(unknown.get("cached_prompt_rate_source").is_none());
        assert!(unknown.get("cache_write_prompt_per_million").is_none());
        assert!(unknown.get("reasoning_completion_per_million").is_none());
        assert!(openrouter_compatible_pricing(Some(&unknown)).is_null());
    }

    #[test]
    fn native_gemini_projects_max_output_tokens_and_capabilities_without_claiming_chat() {
        let mut gemini = crate::config::ModelConfig {
            catalog: crate::catalog_metadata::CatalogMetadata {
                context_length: Some(1_048_576),
                max_completion_tokens: Some(65_536),
                ..Default::default()
            },
            provider: "gemini".to_owned(),
            upstream_model: "gemini-4-neon".to_owned(),
            api_key_env: "NIU_MANAGED_CREDENTIAL".to_owned(),
            public_catalog: true,
            supports_embeddings: false,
            supports_embedding_dimensions: false,
            supports_embedding_base64: false,
            supports_tool_calls: true,
            supports_streaming_tool_calls: true,
            supports_structured_output: true,
            supports_responses: false,
            supports_messages: false,
            supports_messages_streaming: false,
            supports_messages_tools: false,
            supports_messages_streaming_tools: false,
            supports_generate_content: true,
            supports_generate_content_streaming: true,
            supports_decisions: false,
            api_base: Some("https://generativelanguage.googleapis.com/v1beta".to_owned()),
            pricing: None,
        };

        let caps = full_model_capabilities("google/gemini-4-neon", &gemini, false);
        assert_eq!(caps["chat_completions"], false);
        assert_eq!(caps["streaming"], false);
        assert_eq!(caps["generate_content"], true);
        assert_eq!(caps["generate_content_streaming"], true);
        assert_eq!(caps["tool_calls"], true);
        assert_eq!(caps["streaming_tool_calls"], true);
        assert_eq!(caps["structured_output"], true);

        let gen_caps = configured_generation_capabilities("google/gemini-4-neon", &gemini, None);
        assert_eq!(gen_caps["chat"], false);
        assert_eq!(gen_caps["image"], false);
        assert_eq!(gen_caps["video"], false);

        let max_output_tokens = public_model_max_output_tokens(&gemini, &caps, false);
        assert_eq!(max_output_tokens, json!(65_536));

        let projected = project_gemini_model_entry(&json!({
            "id": "google/gemini-4-neon",
            "name": "Gemini 4 Neon",
            "description": null,
            "context_length": 1_048_576,
            "max_output_tokens": max_output_tokens,
            "capabilities": caps
        }));
        assert_eq!(projected["inputTokenLimit"], 1_048_576);
        assert_eq!(projected["outputTokenLimit"], 65_536);
        assert_eq!(
            projected["supportedGenerationMethods"],
            json!(["generateContent", "streamGenerateContent"])
        );

        // Explicit opt-outs stay false in projected capabilities while max_output_tokens remains populated.
        gemini.supports_tool_calls = false;
        gemini.supports_streaming_tool_calls = false;
        gemini.supports_structured_output = false;
        let opted_out_caps = full_model_capabilities("google/gemini-4-neon", &gemini, false);
        assert_eq!(opted_out_caps["chat_completions"], false);
        assert_eq!(opted_out_caps["generate_content"], true);
        assert_eq!(opted_out_caps["tool_calls"], false);
        assert_eq!(opted_out_caps["streaming_tool_calls"], false);
        assert_eq!(opted_out_caps["structured_output"], false);
        assert_eq!(
            public_model_max_output_tokens(&gemini, &opted_out_caps, false),
            json!(65_536)
        );

        // Video and embedding routes continue reporting null max_output_tokens.
        assert!(public_model_max_output_tokens(&gemini, &opted_out_caps, true).is_null());
        gemini.supports_embeddings = true;
        gemini.supports_generate_content = false;
        let embed_caps = full_model_capabilities("google/gemini-embed", &gemini, false);
        assert!(public_model_max_output_tokens(&gemini, &embed_caps, false).is_null());
    }
}
