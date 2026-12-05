pub(crate) use niu_upstream::{EndpointError, client_for_endpoint, is_public_address};

/// Default per-chunk idle socket read timeout (120 seconds) for upstream calls.
/// Bounded by `request_timeout_seconds` when deployments configure shorter limits.
const DEFAULT_UPSTREAM_READ_TIMEOUT_SECONDS: u64 = 120;

/// Per-caller budgets remain below the existing HTTP request deadline.
/// Resolution precedes HTTP; these settings do not establish a total SLA.
pub(crate) async fn configured_client_for_endpoint(
    state: &crate::state::AppState,
    endpoint: &str,
    timeout: std::time::Duration,
) -> Result<reqwest::Client, EndpointError> {
    let server = &state.config.server;
    let read_timeout = std::time::Duration::from_secs(
        server
            .request_timeout_seconds
            .min(DEFAULT_UPSTREAM_READ_TIMEOUT_SECONDS)
            .max(1),
    )
    .min(timeout);
    let limits = niu_upstream::EndpointTimeouts::new(
        timeout,
        std::time::Duration::from_secs(server.provider_connect_timeout_seconds).min(timeout),
        std::time::Duration::from_secs(server.provider_dns_timeout_seconds).min(timeout),
    )?
    .with_read_timeout(read_timeout)?;
    niu_upstream::client_for_endpoint_with_timeouts(endpoint, limits).await
}

/// Streaming client budget: keeps DNS, connect, and per-chunk idle read
/// timeouts bounded without applying a hard total wall-clock cap that would
/// sever healthy long-running streams mid-generation.
pub(crate) async fn configured_streaming_client_for_endpoint(
    state: &crate::state::AppState,
    endpoint: &str,
) -> Result<reqwest::Client, EndpointError> {
    let server = &state.config.server;
    let read_timeout = std::time::Duration::from_secs(
        server
            .request_timeout_seconds
            .min(DEFAULT_UPSTREAM_READ_TIMEOUT_SECONDS)
            .max(1),
    );
    let connect = std::time::Duration::from_secs(server.provider_connect_timeout_seconds.max(1));
    let resolution = std::time::Duration::from_secs(server.provider_dns_timeout_seconds.max(1));
    let limits = niu_upstream::EndpointTimeouts::new_streaming(connect, resolution, read_timeout)?;
    niu_upstream::client_for_endpoint_with_timeouts(endpoint, limits).await
}
