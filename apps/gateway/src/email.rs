//! Bounded transactional email delivery via the Resend HTTP API.
//! Secrets and recipient addresses are never logged; redirects are disabled.
use serde_json::json;
use std::{env, fmt, time::Duration};

const RESEND_EMAILS_ENDPOINT: &str = "https://api.resend.com/emails";
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EmailError {
    Unavailable,
}

pub(crate) struct Mailer {
    api_key: String,
    from: String,
    endpoint: String,
    client: reqwest::Client,
}

impl fmt::Debug for Mailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mailer")
            .field("from", &self.from)
            .field("endpoint", &self.endpoint)
            .field("api_key", &"[redacted]")
            .finish()
    }
}

fn validate_from(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || !trimmed.contains('@')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err("NIU_EMAIL_FROM must be a valid sender address without control characters");
    }
    Ok(trimmed.to_owned())
}

fn validate_api_key(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err("NIU_RESEND_API_KEY must be a non-empty token without whitespace");
    }
    Ok(trimmed.to_owned())
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn sanitize_subject_fragment(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).take(80).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Niu".to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl Mailer {
    pub(crate) fn from_env() -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Self::from_values(
            env::var("NIU_RESEND_API_KEY").ok().as_deref(),
            env::var("NIU_EMAIL_FROM").ok().as_deref(),
        )
    }

    pub(crate) fn from_values(
        api_key: Option<&str>,
        from: Option<&str>,
    ) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let Some(raw_key) = api_key.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let api_key = validate_api_key(raw_key)?;
        let from = validate_from(
            from.ok_or("NIU_EMAIL_FROM is required when NIU_RESEND_API_KEY is set")?,
        )?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(SEND_TIMEOUT)
            .build()?;
        Ok(Some(Self {
            api_key,
            from,
            endpoint: RESEND_EMAILS_ENDPOINT.to_owned(),
            client,
        }))
    }

    #[cfg(test)]
    pub(crate) fn for_test(endpoint: String, api_key: String, from: String) -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(SEND_TIMEOUT)
            .build()
            .unwrap();
        Self {
            api_key,
            from,
            endpoint,
            client,
        }
    }

    pub(crate) async fn send_password_reset(
        &self,
        to: &str,
        reset_url: &str,
        brand_name: &str,
    ) -> Result<(), EmailError> {
        let brand = sanitize_subject_fragment(brand_name);
        let brand_html = escape_html(&brand);
        let url_html = escape_html(reset_url);
        let subject = format!("Reset your {brand} password");
        let text = format!(
            "Reset your {brand} password\n\n\
             Open this one-time link to choose a new password (expires in 1 hour):\n\
             {reset_url}\n\n\
             Using this link signs you out of all existing sessions.\n\
             If you did not request a password reset, you can safely ignore this email — your password will not change.\n"
        );
        let html = format!(
            "<!doctype html><html><body style=\"font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;background:#f7f5f2;margin:0;padding:32px 16px;color:#1c1917;\">\
             <div style=\"max-width:480px;margin:0 auto;background:#ffffff;border:1px solid #e7e5e4;border-radius:12px;padding:32px;\">\
             <h1 style=\"margin:0 0 12px;font-size:20px;line-height:1.3;color:#1c1917;\">Reset your {brand_html} password</h1>\
             <p style=\"margin:0 0 20px;font-size:14px;line-height:1.6;color:#57534e;\">Use the button below to choose a new password. This link works once and expires in 1 hour.</p>\
             <p style=\"margin:0 0 24px;\"><a href=\"{url_html}\" style=\"display:inline-block;background:#b84b1c;color:#fffbf7;text-decoration:none;font-size:14px;font-weight:600;padding:10px 18px;border-radius:8px;\">Reset password</a></p>\
             <p style=\"margin:0 0 12px;font-size:12px;line-height:1.6;color:#78716c;\">If the button does not work, copy and paste this link into your browser:</p>\
             <p style=\"margin:0 0 20px;font-size:12px;line-height:1.5;word-break:break-all;color:#44403c;\">{url_html}</p>\
             <p style=\"margin:0;font-size:12px;line-height:1.6;color:#78716c;\">Using this link signs you out of all existing sessions. If you did not request this, you can safely ignore this email.</p>\
             </div></body></html>"
        );
        let response = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&json!({
                "from": self.from,
                "to": [to],
                "subject": subject,
                "html": html,
                "text": text,
            }))
            .send()
            .await
            .map_err(|_| {
                tracing::warn!("resend password-reset delivery failed: transport error");
                EmailError::Unavailable
            })?;
        if !response.status().is_success() {
            tracing::warn!(
                status = response.status().as_u16(),
                "resend password-reset delivery failed"
            );
            return Err(EmailError::Unavailable);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::State, http::HeaderMap, http::StatusCode, routing::post};
    use std::sync::{Arc, Mutex};

    #[test]
    fn from_values_validates_and_redacts_api_key() {
        assert!(Mailer::from_values(None, None).unwrap().is_none());
        assert!(Mailer::from_values(Some("  "), None).unwrap().is_none());
        assert!(Mailer::from_values(Some("re_test_123"), None).is_err());
        assert!(Mailer::from_values(Some("re_test_123"), Some("bad\r\n@niu.io")).is_err());
        assert!(Mailer::from_values(Some("re_test 123"), Some("Niu <no-reply@niu.io>")).is_err());
        let mailer = Mailer::from_values(Some("re_secret_value"), Some("Niu <no-reply@niu.io>"))
            .unwrap()
            .unwrap();
        let debug = format!("{mailer:?}");
        assert!(!debug.contains("re_secret_value"));
        assert!(debug.contains("[redacted]"));
    }

    #[tokio::test]
    async fn send_password_reset_posts_escaped_payload_and_surfaces_upstream_failure() {
        #[derive(Clone, Default)]
        struct Capture {
            auth: Arc<Mutex<Option<String>>>,
            body: Arc<Mutex<Option<serde_json::Value>>>,
            status: Arc<Mutex<StatusCode>>,
        }
        let capture = Capture {
            status: Arc::new(Mutex::new(StatusCode::OK)),
            ..Default::default()
        };
        let app = Router::new()
            .route(
                "/emails",
                post(
                    |State(cap): State<Capture>,
                     headers: HeaderMap,
                     axum::Json(body): axum::Json<serde_json::Value>| async move {
                        *cap.auth.lock().unwrap() = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned);
                        *cap.body.lock().unwrap() = Some(body);
                        *cap.status.lock().unwrap()
                    },
                ),
            )
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mailer = Mailer::for_test(
            format!("http://{addr}/emails"),
            "re_synthetic_key".to_owned(),
            "Niu <no-reply@niu.io>".to_owned(),
        );
        mailer
            .send_password_reset(
                "user@example.test",
                "https://niu.example.test/reset-password#token=niu_reset_abc",
                "Niu <script>&\"'",
            )
            .await
            .unwrap();
        assert_eq!(
            capture.auth.lock().unwrap().as_deref(),
            Some("Bearer re_synthetic_key")
        );
        let body = capture.body.lock().unwrap().clone().unwrap();
        assert_eq!(body["from"], "Niu <no-reply@niu.io>");
        assert_eq!(body["to"], json!(["user@example.test"]));
        assert!(
            body["html"]
                .as_str()
                .unwrap()
                .contains("Niu &lt;script&gt;&amp;&quot;&#39;")
        );
        assert!(
            body["html"]
                .as_str()
                .unwrap()
                .contains("https://niu.example.test/reset-password#token=niu_reset_abc")
        );

        *capture.status.lock().unwrap() = StatusCode::BAD_GATEWAY;
        assert_eq!(
            mailer
                .send_password_reset(
                    "user@example.test",
                    "https://niu.example.test/reset-password#token=niu_reset_abc",
                    "Niu",
                )
                .await,
            Err(EmailError::Unavailable)
        );
    }
}
