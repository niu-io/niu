//! HTTP client wrapper with stable CLI exit-code classification.
//!
//! Exit codes:
//!   0 = ok
//!   1 = local error (bad args, config, invalid input)
//!   2 = HTTP 4xx
//!   3 = HTTP 5xx
//!   4 = unreachable / network / timeout

use crate::config::ResolvedConfig;
use serde_json::Value;
use std::time::Duration;

pub const EXIT_OK: i32 = 0;
pub const EXIT_LOCAL_ERROR: i32 = 1;
pub const EXIT_HTTP_4XX: i32 = 2;
pub const EXIT_HTTP_5XX: i32 = 3;
pub const EXIT_UNREACHABLE: i32 = 4;

#[derive(Debug)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Value,
}

impl ApiResponse {
    pub fn exit_code(&self) -> i32 {
        match self.status {
            200..=299 => EXIT_OK,
            400..=499 => EXIT_HTTP_4XX,
            500..=599 => EXIT_HTTP_5XX,
            _ => EXIT_LOCAL_ERROR,
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    config: ResolvedConfig,
}

impl Client {
    pub fn new(config: ResolvedConfig, timeout_secs: u64) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs.clamp(1, 300)))
            // Never follow redirects carrying `Authorization` across origins.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("failed to build HTTP client: {e}"))?;
        Ok(Self { http, config })
    }

    pub fn config(&self) -> &ResolvedConfig {
        &self.config
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        auth: bool,
    ) -> Result<ApiResponse, (i32, String)> {
        let url = self
            .config
            .endpoint(path)
            .map_err(|e| (EXIT_LOCAL_ERROR, e))?;
        let parsed_method = reqwest::Method::from_bytes(method.to_ascii_uppercase().as_bytes())
            .map_err(|_| (EXIT_LOCAL_ERROR, format!("invalid HTTP method: {method}")))?;
        let mut req = self.http.request(parsed_method, url);
        if auth {
            let Some(token) = self.config.token.as_deref() else {
                return Err((
                    EXIT_LOCAL_ERROR,
                    "missing API credential (set NIU_API_KEY, pass --api-key, or run niu-login)"
                        .into(),
                ));
            };
            req = req.bearer_auth(token);
        }
        if let Some(payload) = body {
            req = req.json(payload);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| (EXIT_UNREACHABLE, format!("request failed: {e}")))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| {
            (
                EXIT_UNREACHABLE,
                format!("failed reading response body: {e}"),
            )
        })?;
        let parsed = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| Value::String(text));
        Ok(ApiResponse {
            status,
            body: parsed,
        })
    }
}
