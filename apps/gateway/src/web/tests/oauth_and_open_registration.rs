use super::*;
use crate::admin::oauth::{OAuthProviderConfig, OAuthRuntime};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Form, State as AxumState},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct MockOAuthServerState {
    last_code_verifier: Mutex<Option<String>>,
    google_email_verified: Mutex<bool>,
    google_email: Mutex<String>,
    github_email: Mutex<String>,
}

async fn spawn_mock_oauth_server(
    mock_state: Arc<MockOAuthServerState>,
) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route(
            "/github/token",
            post(
                |AxumState(state): AxumState<Arc<MockOAuthServerState>>,
                 Form(params): Form<HashMap<String, String>>| async move {
                    *state.last_code_verifier.lock().unwrap() =
                        params.get("code_verifier").cloned();
                    Json(json!({ "access_token": "gh-access-token" }))
                },
            ),
        )
        .route(
            "/github/user",
            get(|| async {
                Json(json!({ "id": 90012345, "name": "Ada OAuth", "login": "ada-gh" }))
            }),
        )
        .route(
            "/github/emails",
            get(
                |AxumState(state): AxumState<Arc<MockOAuthServerState>>| async move {
                    let email = state.github_email.lock().unwrap().clone();
                    Json(json!([
                        { "email": "unverified@example.test", "primary": false, "verified": false },
                        { "email": email, "primary": true, "verified": true }
                    ]))
                },
            ),
        )
        .route(
            "/google/token",
            post(
                |AxumState(state): AxumState<Arc<MockOAuthServerState>>,
                 Form(params): Form<HashMap<String, String>>| async move {
                    assert_eq!(
                        params.get("grant_type").map(String::as_str),
                        Some("authorization_code")
                    );
                    *state.last_code_verifier.lock().unwrap() =
                        params.get("code_verifier").cloned();
                    Json(json!({ "access_token": "google-access-token" }))
                },
            ),
        )
        .route(
            "/google/userinfo",
            get(
                |AxumState(state): AxumState<Arc<MockOAuthServerState>>| async move {
                    let verified = *state.google_email_verified.lock().unwrap();
                    let email = state.google_email.lock().unwrap().clone();
                    Json(json!({
                        "sub": "google-sub-42",
                        "email": email,
                        "email_verified": verified,
                        "name": "Ada Google"
                    }))
                },
            ),
        )
        .with_state(mock_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), handle)
}

fn extract_cookie(headers: &axum::http::HeaderMap, cookie_name: &str) -> Option<String> {
    for header in headers.get_all("set-cookie") {
        let Ok(value) = header.to_str() else {
            continue;
        };
        let Some(first) = value.split(';').next() else {
            continue;
        };
        let Some((name, val)) = first.split_once('=') else {
            continue;
        };
        if name.trim() == cookie_name && !val.trim().is_empty() {
            return Some(val.trim().to_string());
        }
    }
    None
}

async fn send_raw(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, json)
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn open_registration_mode_provisions_workspace_and_establishes_session_immediately(
    pool: PgPool,
) {
    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let app = router(state);

    // 1. Switch registration policy from default approval_required -> open.
    let (status, _, policy) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rev = policy["data"]["revision"].as_str().unwrap().to_string();

    let (status, _, updated) = send_raw(
        &app,
        Request::builder()
            .method("PUT")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "mode": "open", "expected_revision": rev }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["data"]["mode"], "open");

    // 2. Public config advertises open registration mode.
    let (status, _, auth_cfg) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/config")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(auth_cfg["registration_mode"], "open");
    assert_eq!(auth_cfg["oauth_providers"], json!([]));

    // 3. Submit self-serve registration -> 201 Created + HttpOnly session cookie.
    let (status, headers, created) = send_raw(
        &app,
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/registrations")
            .header("origin", "https://niu.example.test")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "name": "Open Signup User",
                    "email": "open-user@example.test",
                    "password": "StrongPassword123!"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["status"], "active");
    assert!(created["data"]["session"]["id"].is_string());
    let session_cookie = extract_cookie(&headers, "__Host-niu_member_session")
        .expect("open registration must establish browser session cookie");

    // 4. Cookie authenticates /api/v1/auth/profile immediately.
    let (status, _, profile) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/profile")
            .header("origin", "https://niu.example.test")
            .header(
                "cookie",
                format!("__Host-niu_member_session={session_cookie}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["data"]["email"], "open-user@example.test");
    assert_eq!(profile["data"]["name"], "Open Signup User");

    // 5. Duplicate email in open mode returns 409 registration_email_exists.
    let (status, _, dup) = send_raw(
        &app,
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/registrations")
            .header("origin", "https://niu.example.test")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "name": "Duplicate User",
                    "email": "open-user@example.test",
                    "password": "AnotherPassword123!"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(dup["error"]["type"], "registration_email_exists");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn oauth_github_and_google_pkce_flows_enforce_state_verified_email_and_policy(pool: PgPool) {
    let mock_state = Arc::new(MockOAuthServerState {
        last_code_verifier: Mutex::new(None),
        google_email_verified: Mutex::new(false),
        google_email: Mutex::new("ada@example.test".to_string()),
        github_email: Mutex::new("ada@example.test".to_string()),
    });
    let (base, server_handle) = spawn_mock_oauth_server(mock_state.clone()).await;

    let mut state = test_state(None, pool);
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    state.oauth = Arc::new(OAuthRuntime::for_test(
        Some(OAuthProviderConfig {
            client_id: "gh-client".to_string(),
            client_secret: "gh-secret".to_string(),
            authorize_url: format!("{base}/github/authorize"),
            token_url: format!("{base}/github/token"),
            userinfo_url: format!("{base}/github/user"),
            emails_url: Some(format!("{base}/github/emails")),
        }),
        Some(OAuthProviderConfig {
            client_id: "google-client".to_string(),
            client_secret: "google-secret".to_string(),
            authorize_url: format!("{base}/google/authorize"),
            token_url: format!("{base}/google/token"),
            userinfo_url: format!("{base}/google/userinfo"),
            emails_url: None,
        }),
    ));
    let app = router(state);

    // 1. Auth config advertises both OAuth providers.
    let (status, _, cfg) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/config")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cfg["oauth_providers"], json!(["github", "google"]));

    // 2. Unknown user in default approval_required mode is refused (never bypasses approval).
    let (status, start_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/oauth/github/start?return_to=/connect")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    let location = url::Url::parse(start_headers["location"].to_str().unwrap()).unwrap();
    let params: HashMap<String, String> = location.query_pairs().into_owned().collect();
    assert_eq!(
        params.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    let state_param = params.get("state").unwrap().clone();
    let challenge = params.get("code_challenge").unwrap().clone();
    let state_cookie = extract_cookie(&start_headers, "__Host-niu_oauth_state").unwrap();
    assert_eq!(state_param, state_cookie);

    // Tampered cookie -> invalid_state redirect.
    let (status, cb_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/github/callback?code=gh-code&state={state_param}"
            ))
            .header("cookie", "__Host-niu_oauth_state=wrong-cookie-value")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(cb_headers["location"], "/login?oauth_error=invalid_state");

    // Valid cookie, but approval_required blocks unknown user -> registration_closed.
    let (status, cb_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/github/callback?code=gh-code&state={state_param}"
            ))
            .header("cookie", format!("__Host-niu_oauth_state={state_cookie}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(
        cb_headers["location"],
        "/login?oauth_error=registration_closed"
    );
    let verifier = mock_state
        .last_code_verifier
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        challenge
    );

    // 3. Switch to open mode -> GitHub OAuth auto-provisions & establishes browser session.
    let (_, _, policy) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let rev = policy["data"]["revision"].as_str().unwrap().to_string();
    let (status, _, _) = send_raw(
        &app,
        Request::builder()
            .method("PUT")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "mode": "open", "expected_revision": rev }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, start_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/oauth/github/start?return_to=/connect")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    let state_cookie = extract_cookie(&start_headers, "__Host-niu_oauth_state").unwrap();
    let (status, cb_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/github/callback?code=gh-code-2&state={state_cookie}"
            ))
            .header("cookie", format!("__Host-niu_oauth_state={state_cookie}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(cb_headers["location"], "/connect");
    let session_cookie = extract_cookie(&cb_headers, "__Host-niu_member_session")
        .expect("OAuth sign-in must set browser session cookie");

    // Replaying the consumed state fails with expired_state.
    let (status, replay_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/github/callback?code=gh-code-2&state={state_cookie}"
            ))
            .header("cookie", format!("__Host-niu_oauth_state={state_cookie}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(
        replay_headers["location"],
        "/login?oauth_error=expired_state"
    );

    // OAuth-only user profile exposes verified email even without password credential.
    let (status, _, profile) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/profile")
            .header("origin", "https://niu.example.test")
            .header(
                "cookie",
                format!("__Host-niu_member_session={session_cookie}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["data"]["email"], "ada@example.test");
    assert_eq!(profile["data"]["name"], "Ada OAuth");

    // 4. Google OAuth rejects unverified email.
    let (status, start_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/oauth/google/start")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    let google_state = extract_cookie(&start_headers, "__Host-niu_oauth_state").unwrap();
    let (status, cb_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/google/callback?code=g-code&state={google_state}"
            ))
            .header("cookie", format!("__Host-niu_oauth_state={google_state}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(
        cb_headers["location"],
        "/login?oauth_error=email_unverified"
    );

    // 5. Switch policy to disabled; existing user can still link & sign in via verified Google email.
    let (_, _, policy) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let rev = policy["data"]["revision"].as_str().unwrap().to_string();
    let (status, _, _) = send_raw(
        &app,
        Request::builder()
            .method("PUT")
            .uri("/api/v1/admin/registration")
            .header(
                "authorization",
                "Bearer niu-test-admin-token-that-is-long-1234",
            )
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "mode": "disabled", "expected_revision": rev }).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    *mock_state.google_email_verified.lock().unwrap() = true;
    let (status, start_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/oauth/google/start")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    let google_state = extract_cookie(&start_headers, "__Host-niu_oauth_state").unwrap();
    let (status, cb_headers, _) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!(
                "/api/v1/auth/oauth/google/callback?code=g-code-2&state={google_state}"
            ))
            .header("cookie", format!("__Host-niu_oauth_state={google_state}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(cb_headers["location"], "/workspaces/default/");
    let linked_session = extract_cookie(&cb_headers, "__Host-niu_member_session")
        .expect("Existing verified email must link & sign in even when registration is disabled");

    let (status, _, profile) = send_raw(
        &app,
        Request::builder()
            .method("GET")
            .uri("/api/v1/auth/profile")
            .header("origin", "https://niu.example.test")
            .header(
                "cookie",
                format!("__Host-niu_member_session={linked_session}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["data"]["email"], "ada@example.test");
    assert_eq!(profile["data"]["name"], "Ada OAuth");

    server_handle.abort();
}
