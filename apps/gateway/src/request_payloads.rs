//! Default body capture with explicit opt-out, never headers or upstream credentials. Customer output
//! has already passed commercial metadata sanitization before this layer.
use crate::{error::ApiError, state::AppState};
use axum::{
    body::Body,
    extract::State,
    http::Request,
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::Value;
use uuid::Uuid;
const LIMIT: usize = 1_048_576;

enum ReadPrefix {
    Complete(axum::body::Bytes),
    Exceeded {
        prefix: Vec<axum::body::Bytes>,
        rest: Body,
    },
}

async fn read_body_prefix(mut body: Body, limit: usize) -> Result<ReadPrefix, axum::Error> {
    let mut chunks = Vec::new();
    let mut total = 0usize;
    while let Some(frame) = body.frame().await {
        let frame = frame?;
        if let Ok(data) = frame.into_data() {
            if data.is_empty() {
                continue;
            }
            let next_total = total.saturating_add(data.len());
            chunks.push(data);
            total = next_total;
            if total > limit {
                return Ok(ReadPrefix::Exceeded {
                    prefix: chunks,
                    rest: body,
                });
            }
        }
    }
    if chunks.len() == 1 {
        Ok(ReadPrefix::Complete(chunks.pop().unwrap_or_default()))
    } else {
        let mut buf = Vec::with_capacity(total);
        for chunk in chunks {
            buf.extend_from_slice(&chunk);
        }
        Ok(ReadPrefix::Complete(axum::body::Bytes::from(buf)))
    }
}

#[derive(Clone)]
pub(crate) struct InspectedRequestPayload(pub Value);

const MAX_CREDENTIAL_SCRUB_DEPTH: usize = 64;
static PAYLOAD_WRITE_CONCURRENCY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

#[derive(Default)]
enum CapturedRequest {
    #[default]
    None,
    Raw(axum::body::Bytes),
    Inspected(Value),
}

struct Capture {
    writes: tokio_util::task::TaskTracker,
    store: niu_storage::Store,
    attempt: Uuid,
    request: CapturedRequest,
    bytes: Vec<u8>,
    content_type: String,
    complete: bool,
    failed: bool,
    truncated: bool,
}
impl Drop for Capture {
    fn drop(&mut self) {
        let store = self.store.clone();
        let attempt = self.attempt;
        let captured_request = std::mem::take(&mut self.request);
        let raw_bytes = std::mem::take(&mut self.bytes);
        let response = match String::from_utf8(raw_bytes) {
            Ok(value) => value,
            Err(error) => {
                let valid_len = error.utf8_error().valid_up_to();
                let mut bytes = error.into_bytes();
                bytes.truncate(valid_len);
                String::from_utf8(bytes).unwrap_or_default()
            }
        };
        let content_type = std::mem::take(&mut self.content_type);
        let complete = self.complete;
        let truncated = self.truncated;
        self.writes.spawn(async move {
            let mut request = match captured_request {
                CapturedRequest::None => Value::Null,
                CapturedRequest::Raw(bytes) => {
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null)
                }
                CapturedRequest::Inspected(value) => value,
            };
            remove_credentials(&mut request);
            let _permit = PAYLOAD_WRITE_CONCURRENCY.acquire().await;
            if store
                .save_request_payload(
                    attempt,
                    &request,
                    &response,
                    &content_type,
                    complete,
                    truncated,
                )
                .await
                .is_err()
            {
                tracing::warn!("Request payload persistence failed");
            }
        });
    }
}

pub(crate) fn remove_credentials(value: &mut Value) {
    remove_credentials_bounded(value, 0);
}

fn remove_credentials_bounded(value: &mut Value, depth: usize) {
    if depth >= MAX_CREDENTIAL_SCRUB_DEPTH {
        // Never persist the uninspected tail of a nested request.
        *value = Value::Null;
        return;
    }
    match value {
        Value::Object(object) => {
            object.retain(|key, _| {
                !key.eq_ignore_ascii_case("authorization")
                    && !key.eq_ignore_ascii_case("proxy-authorization")
                    && !key.eq_ignore_ascii_case("cookie")
                    && !key.eq_ignore_ascii_case("set-cookie")
                    && !key.eq_ignore_ascii_case("api_key")
                    && !key.eq_ignore_ascii_case("api-key")
                    && !key.eq_ignore_ascii_case("x-api-key")
                    && !key.eq_ignore_ascii_case("x-goog-api-key")
                    && !key.eq_ignore_ascii_case("x-niu-api-key")
                    && !key.eq_ignore_ascii_case("password")
                    && !key.eq_ignore_ascii_case("access_token")
                    && !key.eq_ignore_ascii_case("refresh_token")
            });
            for item in object.values_mut() {
                remove_credentials_bounded(item, depth + 1);
            }
        }
        Value::Array(items) => {
            for item in items {
                remove_credentials_bounded(item, depth + 1);
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PayloadCaptureMode {
    DefaultOn,
    OptIn,
    Disabled,
}

impl PayloadCaptureMode {
    pub(crate) fn from_env_value(value: Option<&str>) -> Self {
        match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            None | Some("" | "true" | "1" | "on" | "default") => Self::DefaultOn,
            Some("false" | "0" | "off" | "opt-in" | "opt_in") => Self::OptIn,
            // Includes "disabled", "never" and unknown values. A typo must
            // not enable retention, even when a caller asks to save a body.
            Some(_) => Self::Disabled,
        }
    }

    pub(crate) fn from_env() -> Self {
        match std::env::var("NIU_REQUEST_PAYLOAD_CAPTURE") {
            Ok(value) => Self::from_env_value(Some(&value)),
            Err(std::env::VarError::NotPresent) => Self::from_env_value(None),
            Err(std::env::VarError::NotUnicode(_)) => Self::Disabled,
        }
    }
}

pub(crate) fn payload_capture_enabled(headers: &axum::http::HeaderMap) -> Result<bool, ApiError> {
    payload_capture_enabled_with_mode(headers, PayloadCaptureMode::from_env())
}

pub(crate) fn payload_capture_enabled_with_mode(
    headers: &axum::http::HeaderMap,
    mode: PayloadCaptureMode,
) -> Result<bool, ApiError> {
    let mut values = headers.get_all("x-niu-log-payloads").iter();
    let Some(value) = values.next() else {
        return Ok(matches!(mode, PayloadCaptureMode::DefaultOn));
    };
    if values.next().is_some() {
        return Err(ApiError::invalid_request(
            "Use one x-niu-log-payloads header with true or false",
        ));
    }
    let header_enabled = match value.to_str() {
        Ok(value) if value.eq_ignore_ascii_case("true") => true,
        Ok(value) if value.eq_ignore_ascii_case("false") => false,
        _ => {
            return Err(ApiError::invalid_request(
                "x-niu-log-payloads must be true or false",
            ));
        }
    };
    if matches!(mode, PayloadCaptureMode::Disabled) {
        return Ok(false);
    }
    Ok(header_enabled)
}

pub async fn capture(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let honors_store_false = matches!(
        path,
        "/v1/chat/completions" | "/v1/responses" | "/v1/images/generations"
    );
    let pass_through_above_capture_limit = matches!(
        path,
        "/v1/chat/completions"
            | "/v1/responses"
            | "/v1/messages"
            | "/v1/embeddings"
            | "/v1/images/generations"
    ) || path.starts_with("/v1beta/models/");
    let saved_video_submit = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .is_some_and(|route| {
            route.as_str() == "/api/v1/workspaces/{workspace}/video/intents/{intent}/submit"
        });
    let video = path == "/v1/video/jobs" || saved_video_submit;
    let inference = video || pass_through_above_capture_limit;
    if !inference || request.method() != axum::http::Method::POST {
        return next.run(request).await;
    }
    match payload_capture_enabled(request.headers()) {
        Ok(false) => return next.run(request).await,
        Ok(true) => {}
        Err(error) => return error.into_response(),
    }
    // Video handlers supply their inspected input through a response extension.
    // Do not pre-buffer their bodies here: video has its own larger image limit.
    let (mut input, request) = if video {
        (CapturedRequest::None, request)
    } else {
        let (parts, body) = request.into_parts();
        let bytes = match read_body_prefix(body, LIMIT).await {
            Ok(ReadPrefix::Complete(bytes)) => bytes,
            Ok(ReadPrefix::Exceeded { prefix, rest }) => {
                if pass_through_above_capture_limit {
                    // Optional payload capture must never reject valid multimodal or
                    // long-context inference requests with HTTP 413. Skip capture above
                    // the 1 MiB buffer and forward the stream intact so the route's own
                    // transport body limit (e.g. 20 MiB) applies.
                    let reassembled =
                        futures_util::stream::iter(prefix.into_iter().map(Ok::<_, axum::Error>))
                            .chain(rest.into_data_stream());
                    return next
                        .run(Request::from_parts(parts, Body::from_stream(reassembled)))
                        .await;
                }
                return ApiError::request_too_large().into_response();
            }
            Err(_) => {
                return ApiError::invalid_request("Could not read request body").into_response();
            }
        };
        let no_store = if honors_store_false {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value.get("store") == Some(&Value::Bool(false)),
                Err(_) => return ApiError::invalid_request("Invalid JSON request").into_response(),
            }
        } else {
            if serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_err() {
                return ApiError::invalid_request("Invalid JSON request").into_response();
            }
            false
        };
        // The Chat/Responses `store: false` flag takes precedence over default
        // or explicit capture headers. Metadata and accounting remain available,
        // but neither payload is persisted by this middleware.
        if no_store {
            return next
                .run(Request::from_parts(parts, Body::from(bytes)))
                .await;
        }
        (
            CapturedRequest::Raw(bytes.clone()),
            Request::from_parts(parts, Body::from(bytes)),
        )
    };
    let mut response = next.run(request).await;
    if video
        && response
            .extensions()
            .get::<InspectedRequestPayload>()
            .is_none()
    {
        return response;
    }
    if let Some(inspected) = response
        .extensions_mut()
        .remove::<InspectedRequestPayload>()
    {
        input = CapturedRequest::Inspected(inspected.0);
    }
    let Some(attempt) = response
        .headers()
        .get("x-niu-attempt-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v).ok())
    else {
        return response;
    };
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let (parts, body) = response.into_parts();
    let capture = Capture {
        writes: state.diagnostic_writes.clone(),
        store: state.store.clone(),
        attempt,
        request: input,
        bytes: vec![],
        content_type,
        complete: false,
        failed: false,
        truncated: false,
    };
    let mut stream = body.into_data_stream();
    let mut capture = Some(capture);
    let mut done = false;
    let stream = futures_util::stream::poll_fn(move |cx| {
        if done {
            return std::task::Poll::Ready(None);
        }
        match futures_util::Stream::poll_next(std::pin::Pin::new(&mut stream), cx) {
            std::task::Poll::Ready(Some(chunk)) => {
                let Some(state) = capture.as_mut() else {
                    done = true;
                    return std::task::Poll::Ready(None);
                };
                if let Ok(bytes) = &chunk {
                    let remaining = LIMIT - state.bytes.len();
                    state
                        .bytes
                        .extend_from_slice(&bytes[..remaining.min(bytes.len())]);
                    state.truncated |= bytes.len() > remaining;
                }
                state.failed |= chunk.is_err();
                std::task::Poll::Ready(Some(chunk))
            }
            std::task::Poll::Ready(None) => {
                if let Some(mut state) = capture.take() {
                    state.complete = !state.failed;
                    drop(state);
                }
                done = true;
                std::task::Poll::Ready(None)
            }
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    });
    Response::from_parts(parts, Body::from_stream(stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn payload_capture_mode_respects_deployment_policy_and_request_headers() {
        let empty = HeaderMap::new();
        assert!(
            payload_capture_enabled_with_mode(&empty, PayloadCaptureMode::from_env_value(None))
                .unwrap()
        );
        assert!(
            !payload_capture_enabled_with_mode(
                &empty,
                PayloadCaptureMode::from_env_value(Some("opt-in"))
            )
            .unwrap()
        );
        assert!(
            !payload_capture_enabled_with_mode(
                &empty,
                PayloadCaptureMode::from_env_value(Some("disabled"))
            )
            .unwrap()
        );

        let mut opt_in = HeaderMap::new();
        opt_in.insert("x-niu-log-payloads", HeaderValue::from_static("true"));
        assert!(payload_capture_enabled_with_mode(&opt_in, PayloadCaptureMode::OptIn).unwrap());
        assert!(!payload_capture_enabled_with_mode(&opt_in, PayloadCaptureMode::Disabled).unwrap());

        let mut opt_out = HeaderMap::new();
        opt_out.insert("x-niu-log-payloads", HeaderValue::from_static("false"));
        assert!(
            !payload_capture_enabled_with_mode(&opt_out, PayloadCaptureMode::DefaultOn).unwrap()
        );
    }

    #[test]
    fn unrecognized_capture_policy_and_uninspected_tail_never_enable_retention() {
        let mut headers = HeaderMap::new();
        headers.insert("x-niu-log-payloads", HeaderValue::from_static("true"));
        for value in ["disabled", " NEVER ", "disable", "opt-in-only"] {
            let mode = PayloadCaptureMode::from_env_value(Some(value));
            assert!(!payload_capture_enabled_with_mode(&headers, mode).unwrap());
        }
        let mut nested = serde_json::json!({"api_key": "should-be-absent"});
        for _ in 0..=MAX_CREDENTIAL_SCRUB_DEPTH {
            nested = Value::Array(vec![nested]);
        }
        remove_credentials(&mut nested);
        assert!(!nested.to_string().contains("should-be-absent"));
    }

    #[tokio::test]
    async fn payload_write_semaphore_bounds_concurrent_writers() {
        assert_eq!(PAYLOAD_WRITE_CONCURRENCY.available_permits(), 4);
        let p1 = PAYLOAD_WRITE_CONCURRENCY.acquire().await.unwrap();
        let p2 = PAYLOAD_WRITE_CONCURRENCY.acquire().await.unwrap();
        let p3 = PAYLOAD_WRITE_CONCURRENCY.acquire().await.unwrap();
        let p4 = PAYLOAD_WRITE_CONCURRENCY.acquire().await.unwrap();
        assert_eq!(PAYLOAD_WRITE_CONCURRENCY.available_permits(), 0);
        assert!(PAYLOAD_WRITE_CONCURRENCY.try_acquire().is_err());
        drop((p1, p2, p3, p4));
        assert_eq!(PAYLOAD_WRITE_CONCURRENCY.available_permits(), 4);
    }
}
