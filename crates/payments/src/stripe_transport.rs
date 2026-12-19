//! Bounded transport to Stripe's fixed API origin. No accounting writes.
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
#[error("Stripe checkout request failed; reconcile the saved order before retrying")]
pub struct Error;

// Never Debug/Serialize: retains merchant API credentials.
pub struct Client {
    http: reqwest::Client,
    api_key: String,
    live_mode: bool,
    api_base: String,
}
/// Minimal merchant-account evidence. Does not establish webhook delivery or settlement.
#[derive(Debug, PartialEq, Eq)]
pub struct AccountStatus {
    pub account_id: String,
    pub charges_enabled: bool,
}
#[derive(Debug, thiserror::Error)]
pub enum AccountCheckError {
    #[error("Stripe account credentials were rejected")]
    Rejected,
    #[error("Stripe account verification is unavailable")]
    Unavailable,
}

pub struct CreatedCheckout {
    pub session_id: String,
    pub checkout_url: String,
}
/// Server-retrieved lifecycle evidence; never inferred from a browser return.
pub enum RetrievedCheckout {
    Pending {
        checkout_url: Option<String>,
    },
    Paid {
        amount_nanos: i64,
        payment_intent: Option<String>,
    },
    Expired,
}
impl Client {
    /// Internal evidence binding, never a customer-facing identifier.
    /// HMAC prevents the stored digest from becoming an unkeyed credential hash.
    // HMAC accepts keys of any length; the embedded serializer only sees owned strings/vectors.
    #[allow(clippy::expect_used)]
    pub fn configuration_digest(&self, context: &[u8]) -> [u8; 32] {
        use hmac::{Hmac, Mac};
        use sha2::Sha256;
        let mut mac = Hmac::<Sha256>::new_from_slice(self.api_key.as_bytes())
            .expect("HMAC accepts arbitrary key lengths");
        mac.update(b"niu:stripe:verification:v1");
        for field in [
            self.api_base.as_bytes(),
            &[u8::from(self.live_mode)],
            context,
        ] {
            mac.update(&(field.len() as u64).to_be_bytes());
            mac.update(field);
        }
        mac.finalize().into_bytes().into()
    }

    /// Read the account belonging to this credential; never creates a payment.
    /// Stripe's own-account endpoint is documented in stripe-node AccountResource.
    pub async fn account_status(&self) -> Result<AccountStatus, AccountCheckError> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut response = self
                .http
                .get(format!("{}/v1/account", self.api_base))
                .basic_auth(&self.api_key, Some(""))
                .send()
                .await
                .map_err(|_| AccountCheckError::Unavailable)?;
            if matches!(response.status().as_u16(), 401 | 403) {
                return Err(AccountCheckError::Rejected);
            }
            if !response.status().is_success()
                || response.content_length().is_some_and(|n| n > 65536)
            {
                return Err(AccountCheckError::Unavailable);
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| AccountCheckError::Unavailable)?
            {
                if bytes.len().saturating_add(chunk.len()) > 65536 {
                    return Err(AccountCheckError::Unavailable);
                }
                bytes.extend_from_slice(&chunk);
            }
            #[derive(Deserialize)]
            struct Account {
                id: String,
                object: String,
                charges_enabled: bool,
            }
            let account: Account =
                serde_json::from_slice(&bytes).map_err(|_| AccountCheckError::Unavailable)?;
            if account.object != "account"
                || !account.id.starts_with("acct_")
                || account.id.len() <= 5
                || account.id.len() > 255
                || !account
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(AccountCheckError::Unavailable);
            }
            Ok(AccountStatus {
                account_id: account.id,
                charges_enabled: account.charges_enabled,
            })
        })
        .await
        .map_err(|_| AccountCheckError::Unavailable)?
    }

    /// Resolve only mock-owned checkout capabilities at the presentation boundary.
    /// Stored URLs retain the real adapter's invariant; normal builds never rewrite them.
    pub fn mock_checkout_url(&self, stored: &str) -> Option<String> {
        let token = stored.strip_prefix("https://checkout.stripe.com/c/pay/cs_test_mock_")?;
        let candidate = url::Url::parse(&format!("{}/checkout/{token}", self.api_base)).ok()?;
        crate::mock::checkout_url(&candidate).then(|| candidate.into())
    }
    /// Explicit fixture-only transport. Never enable this feature for distribution.
    #[cfg(feature = "test-fixtures")]
    pub fn fixture(api_key: String, live_mode: bool, base: &str) -> Result<Self, Error> {
        let url = url::Url::parse(base).map_err(|_| Error)?;
        let host: std::net::IpAddr = url.host_str().ok_or(Error)?.parse().map_err(|_| Error)?;
        if url.scheme() != "http"
            || !host.is_loopback()
            || url.path() != "/"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error);
        }
        let mut client = Self::new(api_key, live_mode)?;
        client.api_base = base.trim_end_matches('/').into();
        Ok(client)
    }
    pub async fn retrieve_checkout(
        &self,
        expected: &crate::stripe::ExpectedCheckout<'_>,
    ) -> Result<RetrievedCheckout, Error> {
        let prefix = if self.live_mode {
            "cs_live_"
        } else {
            "cs_test_"
        };
        if expected.live_mode != self.live_mode
            || !expected.session_id.starts_with(prefix)
            || expected.session_id.len() <= prefix.len()
            || expected.session_id.len() > 255
            || !expected
                .session_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || !matches!(expected.currency, "usd" | "cny")
            || expected.amount_nanos <= 0
            || expected.amount_nanos % 10_000_000 != 0
        {
            return Err(Error);
        }
        self.retrieve_at(
            &format!(
                "{}/v1/checkout/sessions/{}",
                self.api_base, expected.session_id
            ),
            expected,
        )
        .await
    }
    async fn retrieve_at(
        &self,
        endpoint: &str,
        expected: &crate::stripe::ExpectedCheckout<'_>,
    ) -> Result<RetrievedCheckout, Error> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut response = self
                .http
                .get(endpoint)
                .basic_auth(&self.api_key, Some(""))
                .send()
                .await
                .map_err(|_| Error)?;
            if !response.status().is_success() {
                return Err(Error);
            }
            let content_length = response.content_length();
            if content_length.is_some_and(|n| n > 65536) {
                return Err(Error);
            }
            let mut bytes = Vec::with_capacity(content_length.unwrap_or(0).min(65536) as usize);
            while let Some(chunk) = response.chunk().await.map_err(|_| Error)? {
                if bytes.len().saturating_add(chunk.len()) > 65536 {
                    return Err(Error);
                }
                bytes.extend_from_slice(&chunk);
            }
            #[derive(Deserialize)]
            struct Session {
                id: String,
                object: String,
                client_reference_id: String,
                currency: String,
                amount_total: i64,
                livemode: bool,
                mode: String,
                status: String,
                payment_status: String,
                url: Option<String>,
                #[serde(default)]
                payment_intent: Option<String>,
            }
            let session: Session = serde_json::from_slice(&bytes).map_err(|_| Error)?;
            if let Some(ref pi) = session.payment_intent
                && !crate::stripe::valid_payment_intent(pi)
            {
                return Err(Error);
            }
            if session.id != expected.session_id
                || session.object != "checkout.session"
                || session.client_reference_id != expected.order_reference
                || session.currency != expected.currency
                || session.amount_total.checked_mul(10_000_000) != Some(expected.amount_nanos)
                || session.livemode != expected.live_mode
                || expected.live_mode != self.live_mode
                || session.mode != "payment"
            {
                return Err(Error);
            }
            match (session.status.as_str(), session.payment_status.as_str()) {
                ("complete", "paid") => Ok(RetrievedCheckout::Paid {
                    amount_nanos: expected.amount_nanos,
                    payment_intent: session.payment_intent,
                }),
                ("expired", "unpaid") => Ok(RetrievedCheckout::Expired),
                ("open" | "complete", "unpaid") => {
                    if let Some(value) = &session.url {
                        let url = url::Url::parse(value).map_err(|_| Error)?;
                        if value.len() > 8192
                            || url.scheme() != "https"
                            || url.host_str() != Some("checkout.stripe.com")
                            || url.port().is_some()
                            || !url.username().is_empty()
                            || url.password().is_some()
                        {
                            return Err(Error);
                        }
                    }
                    Ok(RetrievedCheckout::Pending {
                        checkout_url: session.url,
                    })
                }
                _ => Err(Error),
            }
        })
        .await
        .map_err(|_| Error)?
    }
    pub fn new(api_key: String, live_mode: bool) -> Result<Self, Error> {
        let prefixes = if live_mode {
            ["sk_live_", "rk_live_"]
        } else {
            ["sk_test_", "rk_test_"]
        };
        if !prefixes.iter().any(|prefix| api_key.starts_with(prefix))
            || api_key.len() <= prefixes[0].len()
            || api_key.len() > 512
            || !api_key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error);
        }
        // Keep explicit payment-method selection stable across merchant account upgrades.
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "Stripe-Version",
            reqwest::header::HeaderValue::from_static("2024-06-20"),
        );
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| Error)?;
        Ok(Self {
            http,
            api_key,
            live_mode,
            api_base: "https://api.stripe.com".into(),
        })
    }
    /// The caller must commit its durable creation claim before invoking this.
    pub async fn create_checkout(
        &self,
        reference: &str,
        currency: &str,
        amount_nanos: i64,
        method: &str,
        success_url: &str,
        cancel_url: &str,
    ) -> Result<CreatedCheckout, Error> {
        let parameters = crate::stripe::checkout_parameters(
            reference,
            currency,
            amount_nanos,
            method,
            success_url,
            cancel_url,
        )
        .map_err(|_| Error)?;
        self.create_at(
            &format!("{}/v1/checkout/sessions", self.api_base),
            reference,
            currency,
            amount_nanos,
            &parameters,
        )
        .await
    }
    async fn create_at(
        &self,
        endpoint: &str,
        reference: &str,
        currency: &str,
        amount_nanos: i64,
        parameters: &[(String, String)],
    ) -> Result<CreatedCheckout, Error> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut response = self
                .http
                .post(endpoint)
                .basic_auth(&self.api_key, Some(""))
                .header("Idempotency-Key", format!("niu-topup-{reference}"))
                .form(parameters)
                .send()
                .await
                .map_err(|_| Error)?;
            if !response.status().is_success() {
                return Err(Error);
            }
            let content_length = response.content_length();
            if content_length.is_some_and(|n| n > 65536) {
                return Err(Error);
            }
            let mut bytes = Vec::with_capacity(content_length.unwrap_or(0).min(65536) as usize);
            while let Some(chunk) = response.chunk().await.map_err(|_| Error)? {
                if bytes.len().saturating_add(chunk.len()) > 65536 {
                    return Err(Error);
                }
                bytes.extend_from_slice(&chunk);
            }
            #[derive(Deserialize)]
            struct Session {
                id: String,
                object: String,
                url: String,
                client_reference_id: String,
                currency: String,
                amount_total: i64,
                livemode: bool,
                mode: String,
                status: String,
                payment_status: String,
            }
            let session: Session = serde_json::from_slice(&bytes).map_err(|_| Error)?;
            let prefix = if self.live_mode {
                "cs_live_"
            } else {
                "cs_test_"
            };
            let checkout = url::Url::parse(&session.url).map_err(|_| Error)?;
            if !session.id.starts_with(prefix)
                || session.id.len() > 255
                || session.id.len() <= prefix.len()
                || !session
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || session.object != "checkout.session"
                || session.client_reference_id != reference
                || session.currency != currency
                || session.amount_total.checked_mul(10_000_000) != Some(amount_nanos)
                || session.livemode != self.live_mode
                || session.mode != "payment"
                || session.status != "open"
                || session.payment_status != "unpaid"
                || session.url.len() > 8192
                || checkout.scheme() != "https"
                || checkout.host_str() != Some("checkout.stripe.com")
                || checkout.port().is_some()
                || !checkout.username().is_empty()
                || checkout.password().is_some()
            {
                return Err(Error);
            }
            Ok(CreatedCheckout {
                session_id: session.id,
                checkout_url: session.url,
            })
        })
        .await
        .map_err(|_| Error)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[test]
    fn verification_digest_changes_with_credentials_transport_mode_and_configuration() {
        let original = Client::new("sk_test_fixture_one".into(), false).unwrap();
        let first = original.configuration_digest(b"merchant-a|usd|callback-a");
        assert_eq!(
            first,
            original.configuration_digest(b"merchant-a|usd|callback-a")
        );
        assert_ne!(
            first,
            original.configuration_digest(b"merchant-a|usd|callback-b")
        );
        assert_ne!(
            first,
            Client::new("sk_test_fixture_two".into(), false)
                .unwrap()
                .configuration_digest(b"merchant-a|usd|callback-a")
        );
        let mut changed = Client::new("sk_test_fixture_one".into(), false).unwrap();
        changed.api_base = "http://127.0.0.1:1".into();
        assert_ne!(
            first,
            changed.configuration_digest(b"merchant-a|usd|callback-a")
        );
        changed.api_base = original.api_base.clone();
        changed.live_mode = true;
        assert_ne!(
            first,
            changed.configuration_digest(b"merchant-a|usd|callback-a")
        );
    }

    #[tokio::test]
    async fn account_status_is_read_only_bounded_and_never_infers_unknown_as_ready() {
        use axum::{
            body::Body,
            http::{Request, Response, StatusCode},
        };
        let app = Router::new().route("/{case}/v1/account", axum::routing::get(
            |axum::extract::Path(case): axum::extract::Path<String>, request: Request<Body>| async move {
                assert_eq!(request.method(), "GET");
                assert!(request.headers().get("authorization").is_some());
                if case == "unauthorized" { return Response::builder().status(StatusCode::UNAUTHORIZED).body(Body::from("private merchant response")).unwrap(); }
                if case == "redirect" { return Response::builder().status(StatusCode::FOUND).header("location", "/enabled/v1/account").body(Body::empty()).unwrap(); }
                if case == "oversized" { return Response::new(Body::from("x".repeat(65537))); }
                if case == "chunked-oversized" {
                    return Response::new(Body::from_stream(futures_util::stream::iter([
                        Ok::<_, std::io::Error>(vec![b'x'; 32768]), Ok(vec![b'x'; 32769]),
                    ])));
                }
                let mut value = json!({"id":"acct_fixture", "object":"account", "charges_enabled":true});
                match case.as_str() {
                    "disabled" => value["charges_enabled"] = json!(false),
                    "missing" => { value.as_object_mut().unwrap().remove("charges_enabled"); },
                    "invalid" => value["charges_enabled"] = json!("true"),
                    "foreign-object" => value["object"] = json!("customer"),
                    "invalid-id" => value["id"] = json!("acct_"),
                    _ => {}
                }
                Response::new(Body::from(value.to_string()))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut client = Client::new("sk_test_fixture_only".into(), false).unwrap();
        for case in [
            "enabled",
            "disabled",
            "missing",
            "invalid",
            "foreign-object",
            "invalid-id",
            "unauthorized",
            "redirect",
            "oversized",
            "chunked-oversized",
        ] {
            client.api_base = format!("http://{address}/{case}");
            match case {
                "enabled" | "disabled" => assert_eq!(
                    client.account_status().await.unwrap(),
                    AccountStatus {
                        account_id: "acct_fixture".into(),
                        charges_enabled: case == "enabled"
                    }
                ),
                "unauthorized" => assert!(matches!(
                    client.account_status().await,
                    Err(AccountCheckError::Rejected)
                )),
                _ => assert_eq!(
                    client.account_status().await.unwrap_err().to_string(),
                    "Stripe account verification is unavailable"
                ),
            }
        }
        server.abort();
    }

    #[tokio::test]
    async fn retrieved_lifecycle_requires_matching_saved_intent() {
        let app = Router::new().route("/{state}", axum::routing::get(|axum::extract::Path(state): axum::extract::Path<String>, headers: HeaderMap| async move {
            assert!(headers.get("authorization").is_some());
            let mut value = json!({"id":"cs_test_fixture", "object":"checkout.session", "client_reference_id":"fixture-order", "currency":"usd", "amount_total":200, "livemode":false,"mode":"payment", "status":"complete", "payment_status":"paid", "payment_intent":"pi_test_fixture_123", "url":null});
            match state.as_str() {
                "pending" => { value["status"] = json!("open"); value["payment_status"] = json!("unpaid"); value["url"] = json!("https://checkout.stripe.com/c/pay/cs_test_fixture#saved"); },
                "expired" => { value["status"] = json!("expired"); value["payment_status"] = json!("unpaid"); },
                "foreign" => value["client_reference_id"] = json!("foreign-order"),
                "partial" => value["amount_total"] = json!(199),
                "wrong-mode" => value["livemode"] = json!(true),
                _ => {}
            }
            Json(value)
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = Client::new("sk_test_fixture_only".into(), false).unwrap();
        let expected = crate::stripe::ExpectedCheckout {
            session_id: "cs_test_fixture",
            order_reference: "fixture-order",
            currency: "usd",
            amount_nanos: 2_000_000_000,
            live_mode: false,
        };
        assert!(matches!(
            client
                .retrieve_at(&format!("http://{address}/paid"), &expected)
                .await
                .unwrap(),
            RetrievedCheckout::Paid {
                amount_nanos: 2_000_000_000,
                payment_intent: Some(ref pi),
            } if pi == "pi_test_fixture_123"
        ));
        assert!(matches!(
            client
                .retrieve_at(&format!("http://{address}/pending"), &expected)
                .await
                .unwrap(),
            RetrievedCheckout::Pending {
                checkout_url: Some(_)
            }
        ));
        assert!(matches!(
            client
                .retrieve_at(&format!("http://{address}/expired"), &expected)
                .await
                .unwrap(),
            RetrievedCheckout::Expired
        ));
        for invalid in ["foreign", "partial", "wrong-mode"] {
            assert!(
                client
                    .retrieve_at(&format!("http://{address}/{invalid}"), &expected)
                    .await
                    .is_err()
            );
        }
        server.abort();
    }
    #[tokio::test]
    async fn checkout_transport_binds_intent_and_never_retries() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = Router::new().route("/checkout", post(|State(calls): State<Arc<AtomicUsize>>, headers: HeaderMap, body: String| async move {
            calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(headers["idempotency-key"], "niu-topup-00112233445566778899aabbccddeeff");
            assert!(headers.get("authorization").is_some());
            assert!(body.contains("unit_amount%5D=200"));
            Json(json!({"id":"cs_test_fixture", "object":"checkout.session", "url":"https://checkout.stripe.com/c/pay/cs_test_fixture#checkout", "client_reference_id":"00112233445566778899aabbccddeeff", "currency":"usd", "amount_total":200, "livemode":false,"mode":"payment","status":"open","payment_status":"unpaid"}))
        })).with_state(calls.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = Client::new("sk_test_fixture_only".into(), false).unwrap();
        let reference = "00112233445566778899aabbccddeeff";
        let parameters = crate::stripe::checkout_parameters(
            reference,
            "usd",
            2_000_000_000,
            "card",
            "https://niu.example",
            "https://niu.example",
        )
        .unwrap();
        let endpoint = format!("http://{address}/checkout");
        let created = client
            .create_at(&endpoint, reference, "usd", 2_000_000_000, &parameters)
            .await
            .unwrap();
        assert_eq!(created.session_id, "cs_test_fixture");
        assert!(
            client
                .create_at(&endpoint, reference, "usd", 1_000_000_000, &parameters)
                .await
                .is_err()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(
            client
                .create_at(
                    &format!("http://{address}/missing"),
                    reference,
                    "usd",
                    2_000_000_000,
                    &parameters
                )
                .await
                .is_err()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.abort();
    }
    #[test]
    fn credentials_require_explicit_matching_mode() {
        assert!(Client::new("sk_test_fixture".into(), true).is_err());
        assert!(Client::new("sk_live_fixture".into(), false).is_err());
        assert!(Client::new("sk_test_bad\nvalue".into(), false).is_err());
    }
}
