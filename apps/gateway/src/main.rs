#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod admin;
mod admission;
mod background_recovery;
mod billing;
mod branding;
mod catalog_metadata;
mod codex;
mod completion_journal;
mod config;
mod currency;
mod customer_response;
mod customer_units;
mod email;
mod encryption_check;
mod encryption_rotation;
mod enterprise;
mod error;
mod filter_coordinator;
mod financial_recovery;
mod guardrails;
mod inference_schema;
mod native_messages_tools;
mod native_responses;
mod payments;
mod policies;
mod prompt_size;
mod provider_integrations;
mod provider_rejections;
mod providers;
mod request_body;
mod request_payloads;
mod request_source;
mod request_timings;
mod resource_events;
mod routing_traits;
mod state;
mod streaming;
mod structured_stream;
mod supplier_configuration_usage;
mod token_pricing;
mod upstream;
mod usage;
mod vendors;
mod video_recovery;
mod web;

use std::{env, net::SocketAddr};

use state::AppState;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

/// Put the edge request ID in the request before TraceLayer builds its span, so
/// generated IDs are logged and the inner correlation layer echoes the same ID.
async fn ensure_request_id(
    mut request: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let id = crate::web::resolve_or_generate_request_id(request.headers());
    if let Ok(value) = axum::http::HeaderValue::from_str(&id) {
        request.headers_mut().insert("x-request-id", value);
    }
    next.run(request).await
}

fn trace_path(path: &str) -> &str {
    if path.starts_with("/v1/media/sources/") {
        "/v1/media/sources/[redacted]"
    } else {
        path
    }
}

use tracing_subscriber::EnvFilter;

/// Use mimalloc to reduce allocator lock contention across Tokio worker threads
/// during high-concurrency SSE streaming (many small chunk buffers).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if !arguments.is_empty() {
        if arguments.len() == 1 && (arguments[0] == "--version" || arguments[0] == "-V") {
            let commit = option_env!("NIU_CORE_GIT_COMMIT").unwrap_or("dev");
            println!("niu-gateway {} ({commit})", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        if arguments.len() == 1 && arguments[0] == "--recover-completions" {
            return completion_journal::recover().await;
        }
        if arguments.len() == 1 && arguments[0] == "--check-encryption" {
            return encryption_check::run().await;
        }
        if arguments.len() == 1 && arguments[0] == "--rotate-encryption-offline" {
            return encryption_rotation::run().await;
        }
        if arguments.len() == 1 && arguments[0] == "--migrate-only" {
            let url = env::var("NIU_DATABASE_URL").map_err(|_| "NIU_DATABASE_URL is required")?;
            niu_storage::Store::migrate_only(&url)
                .await
                .map_err(|_| "Database migration failed")?;
            println!("Database migrations applied and verified.");
            return Ok(());
        }
        if arguments.len() == 1 && arguments[0] == "--check-schema" {
            let url = env::var("NIU_DATABASE_URL").map_err(|_| "NIU_DATABASE_URL is required")?;
            let store = niu_storage::Store::connect_read_only(&url)
                .await
                .map_err(|_| "Cannot connect to database for schema verification")?;
            store
                .require_current_inspection_schema()
                .await
                .map_err(|_| "Database schema does not match the embedded migration set")?;
            println!("Database schema matches the embedded migration set.");
            return Ok(());
        }
        return Err(
            "Usage: niu-gateway [--version | -V | --migrate-only | --check-schema | --recover-completions | --check-encryption | --rotate-encryption-offline]"
                .into(),
        );
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .compact()
        .init();

    payments::validate_mock_environment()?;
    let payment_polling_enabled = payments::background_polling_enabled()?;
    let journal = completion_journal::Journal::from_env()?;
    let mut state = AppState::load_from_env().await?;
    state.gateway_writes.journal = journal.clone();
    admin::filters::reload_runtime(&state)
        .await
        .map_err(|_| "Cannot load active filter policy")?;
    let address = bind_address(
        env::var("NIU_BIND").ok().as_deref(),
        env::var("PORT").ok().as_deref(),
    )?;
    if state.development_member_enabled() && !address.ip().is_loopback() {
        return Err("NIU_DEV_USERNAME and NIU_DEV_PASSWORD require a loopback bind".into());
    }
    let content_store = state
        .store
        .content_maintenance_store()
        .await
        .map_err(|_| "Cannot initialize content maintenance database connection")?;
    let listener = TcpListener::bind(address).await?;
    let gateway_writes = state.gateway_writes.clone();
    let diagnostic_writes = state.diagnostic_writes.clone();
    let (bg_shutdown_tx, bg_shutdown_rx) = tokio::sync::watch::channel(false);
    let receipt_recovery = journal.map(|j| j.spawn(state.store.clone(), bg_shutdown_rx.clone()));
    let recovery =
        background_recovery::spawn(state.store.clone(), content_store, bg_shutdown_rx.clone());
    let payment_recovery = state
        .payments
        .clone()
        .filter(|_| payment_polling_enabled)
        .map(|payments| {
            let payment_state = state.clone();
            let mut payment_shutdown = bg_shutdown_rx.clone();
            tokio::spawn(async move {
                let mut cursor = None;
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = interval.tick() => {}
                        _ = payment_shutdown.changed() => break,
                    }
                    if *payment_shutdown.borrow() {
                        break;
                    }
                    match payments.recover_next(&payment_state, cursor).await {
                        Ok(next) => cursor = next,
                        Err(_) => tracing::warn!("Payment recovery storage requires retry"),
                    }
                }
            })
        });
    let resource_events = resource_events::spawn(&state, bg_shutdown_rx.clone());
    let video_recovery = video_recovery::spawn(&state, bg_shutdown_rx.clone())?;
    let payment_account_checks =
        payments::readiness::spawn_account_checks(&state, bg_shutdown_rx.clone());
    let prices = vendors::price_sources::spawn(&state, bg_shutdown_rx.clone());
    let catalog_sync = vendors::catalog_sync::spawn(&state, bg_shutdown_rx.clone());
    let onboarding_rechecks =
        vendors::onboarding::spawn_due_rechecks(&state, bg_shutdown_rx.clone());
    // OAuth callbacks contain authorization codes: trace paths, never queries.
    let app = web::router(state)
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &axum::http::Request<axum::body::Body>| {
                    let request_id = request
                        .headers()
                        .get("x-request-id")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("-");
                    tracing::info_span!(
                        "http_request",
                        method = %request.method(),
                        path = %trace_path(request.uri().path()),
                        request_id = %request_id
                    )
                })
                .on_response(
                    tower_http::trace::DefaultOnResponse::new().level(tracing::Level::INFO),
                ),
        )
        .layer(axum::middleware::from_fn(ensure_request_id));

    tracing::info!(
        address = %address,
        version = env!("CARGO_PKG_VERSION"),
        "Niu gateway listening"
    );
    // Finalize routes once instead of repeating with_state for every connection.
    let serve = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(bg_shutdown_tx.clone()));
    let mut serve_shutdown_rx = bg_shutdown_rx;
    let serve_timeout = async move {
        while !*serve_shutdown_rx.borrow_and_update() {
            if serve_shutdown_rx.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        // Hosted supervisors must leave additional time for background and
        // durable-write cleanup after accepted model responses finish.
        tokio::time::sleep(std::time::Duration::from_secs(240)).await;
    };
    tokio::select! {
        result = serve => result?,
        () = serve_timeout => {
            tracing::warn!(
                reason = "http_graceful_shutdown_timeout",
                "HTTP server drain exceeded the shutdown deadline; proceeding with storage flush"
            );
        }
    }
    let _ = bg_shutdown_tx.send(true);
    let mut bg_tasks: Vec<_> = recovery.into_iter().collect();
    bg_tasks.extend(receipt_recovery);
    if let Some(resource_events) = resource_events {
        bg_tasks.push(resource_events);
    }
    if let Some(video_recovery) = video_recovery {
        bg_tasks.push(video_recovery);
    }
    if let Some(payment_recovery) = payment_recovery {
        bg_tasks.push(payment_recovery);
    }
    if let Some(payment_account_checks) = payment_account_checks {
        bg_tasks.push(payment_account_checks);
    }
    if let Some(prices) = prices {
        bg_tasks.push(prices);
    }
    if let Some(catalog_sync) = catalog_sync {
        bg_tasks.push(catalog_sync);
    }
    if let Some(onboarding_rechecks) = onboarding_rechecks {
        bg_tasks.push(onboarding_rechecks);
    }
    let abort_handles: Vec<_> = bg_tasks.iter().map(|t| t.abort_handle()).collect();
    if tokio::time::timeout(
        std::time::Duration::from_secs(10),
        futures_util::future::join_all(bg_tasks),
    )
    .await
    .is_err()
    {
        for handle in abort_handles {
            handle.abort();
        }
    }
    // Disconnected attempts and stream finalizers can still enqueue priced
    // completions. Keep the bounded writers alive until producers have drained.
    diagnostic_writes.close();
    if tokio::time::timeout(std::time::Duration::from_secs(60), diagnostic_writes.wait())
        .await
        .is_err()
    {
        tracing::warn!(
            reason = "request_diagnostics_shutdown_timeout",
            pending = diagnostic_writes.len(),
            "Request diagnostic writes exceeded the shutdown deadline"
        );
    }
    if tokio::time::timeout(
        std::time::Duration::from_secs(15),
        gateway_writes.shutdown(),
    )
    .await
    .is_err()
    {
        tracing::error!("Gateway writer drain timed out. Pending attempts require reconciliation");
    }
    Ok(())
}

fn bind_address(
    niu_bind: Option<&str>,
    port: Option<&str>,
) -> Result<SocketAddr, std::net::AddrParseError> {
    let bind = niu_bind
        .map(str::to_owned)
        .unwrap_or_else(|| format!("0.0.0.0:{}", port.unwrap_or("2555")));
    bind.parse()
}

async fn shutdown_signal(bg_shutdown_tx: tokio::sync::watch::Sender<bool>) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    let _ = bg_shutdown_tx.send(true);
}

#[cfg(test)]
mod tests {
    use super::bind_address;
    use std::net::SocketAddr;

    #[test]
    fn bind_address_uses_local_default_without_render_port() {
        assert_eq!(
            bind_address(None, None).unwrap(),
            "0.0.0.0:2555".parse::<SocketAddr>().unwrap()
        );
    }

    #[test]
    fn bind_address_uses_render_port_when_present() {
        assert_eq!(
            bind_address(None, Some("10000")).unwrap(),
            "0.0.0.0:10000".parse::<SocketAddr>().unwrap()
        );
    }

    #[test]
    fn explicit_niu_bind_takes_precedence_over_render_port() {
        assert_eq!(
            bind_address(Some("127.0.0.1:2556"), Some("10000")).unwrap(),
            "127.0.0.1:2556".parse::<SocketAddr>().unwrap()
        );
    }
}

#[test]
fn source_capabilities_are_redacted_from_request_traces() {
    assert_eq!(
        trace_path("/v1/media/sources/secret"),
        "/v1/media/sources/[redacted]"
    );
    assert_eq!(trace_path("/v1/models"), "/v1/models");
}
