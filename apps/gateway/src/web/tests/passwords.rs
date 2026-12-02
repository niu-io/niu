use super::*;
use axum::body::{Body, to_bytes};
use axum::http::Method;
use niu_storage::{OperatorAuditActor, OperatorRole, OperatorScope};

const ADMIN: &str = "niu-test-admin-token-that-is-long-1234";

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    origin: Option<&str>,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    (
        status,
        headers,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn password_api_issues_scoped_sessions_and_reset_revokes_them(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let member = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Password viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());
    let path = format!("/api/v1/members/{}/password", member.operator_id);
    let foreign_organization = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations(id,name) VALUES($1,'Foreign password organization')")
        .bind(foreign_organization)
        .execute(&pool)
        .await
        .unwrap();
    let foreign_owner = store
        .create_operator(
            OperatorScope {
                organization_id: foreign_organization,
                project_id: None,
            },
            "Foreign owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let read_path = format!("/api/v1/members/{}/password", member.operator_id);
    let read = request(
        &app,
        Method::GET,
        &read_path,
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(read.0, StatusCode::OK);
    assert_eq!(read.1["cache-control"], "no-store");
    assert_eq!(
        read.2,
        json!({"configured":false,"email":null,"revision":null})
    );
    for (credential, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(foreign_owner.token.as_str()), StatusCode::NOT_FOUND),
        (Some(member.token.as_str()), StatusCode::FORBIDDEN),
    ] {
        let denied = request(&app, Method::GET, &read_path, credential, None, Value::Null).await;
        assert_eq!(denied.0, expected);
        assert_eq!(denied.1["cache-control"], "no-store");
        assert!(denied.2.get("email").is_none());
    }
    let missing = format!("/api/v1/members/{}/password", Uuid::new_v4());
    assert_eq!(
        request(&app, Method::GET, &missing, Some(ADMIN), None, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let provision = json!({"email":"Member@Example.test","password":"synthetic first passphrase"});
    assert_eq!(
        request(
            &app,
            Method::PUT,
            &path,
            Some(&foreign_owner.token),
            None,
            provision.clone()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            Method::PUT,
            &path,
            Some(&member.token),
            None,
            provision.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            Method::PUT,
            &path,
            Some(ADMIN),
            Some("https://foreign.example.test"),
            provision.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, headers, body) =
        request(&app, Method::PUT, &path, Some(ADMIN), None, provision).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body, json!({"revision":1}));
    let read = request(
        &app,
        Method::GET,
        &read_path,
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        read.2,
        json!({"configured":true,"email":"member@example.test","revision":1})
    );
    // A saved binding remains inspectable while browser password auth is disabled.
    let mut disabled_state = state.clone();
    disabled_state.password_auth = None;
    assert_eq!(
        request(
            &router(disabled_state),
            Method::GET,
            &read_path,
            Some(ADMIN),
            None,
            Value::Null
        )
        .await
        .2,
        read.2
    );

    let wrong = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        json!({"email":"member@example.test","password":"synthetic wrong passphrase"}),
    )
    .await;
    let unknown = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        json!({"email":"unknown@example.test","password":"synthetic wrong passphrase"}),
    )
    .await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown.0, wrong.0);
    assert_eq!(unknown.2, wrong.2);
    assert_eq!(wrong.1["cache-control"], "no-store");
    let login = json!({"email":"MEMBER@example.test","password":"synthetic first passphrase"});
    let (status, headers, logged_in) = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        login,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    let token = logged_in["token"].as_str().unwrap();
    let principal = store.authenticate_operator(token).await.unwrap();
    assert_eq!(principal.role, OperatorRole::Viewer);
    assert_eq!(principal.scope.project_id, Some(scope.project_id));
    assert_eq!(
        request(
            &app,
            Method::GET,
            "/api/v1/session",
            Some(token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(request(&app, Method::PUT, &path, Some(token), None, json!({"email":"member@example.test","password":"synthetic second passphrase","expected_revision":1})).await.0, StatusCode::FORBIDDEN);
    let reset = json!({"email":"member@example.test","password":"synthetic second passphrase","expected_revision":1});
    assert_eq!(
        request(&app, Method::PUT, &path, Some(ADMIN), None, reset)
            .await
            .0,
        StatusCode::OK
    );
    let reopened = router(state);
    assert_eq!(
        request(
            &reopened,
            Method::GET,
            &read_path,
            Some(ADMIN),
            None,
            Value::Null
        )
        .await
        .2,
        json!({"configured":true,"email":"member@example.test","revision":2})
    );
    // An old expected revision never silently overwrites a newer password.
    assert_eq!(request(&reopened, Method::PUT, &path, Some(ADMIN), None,
        json!({"email":"member@example.test","password":"synthetic stale passphrase","expected_revision":1})).await.0,
        StatusCode::CONFLICT);

    assert_eq!(
        request(
            &reopened,
            Method::GET,
            "/api/v1/session",
            Some(token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &reopened,
            Method::POST,
            "/api/v1/auth/login",
            None,
            None,
            json!({"email":"member@example.test","password":"synthetic second passphrase"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM attempts")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn password_api_is_opt_in_and_limits_unknown_identity_retries(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    let disabled = router(state.clone());
    let login = json!({"email":"unknown@example.test","password":"synthetic private passphrase"});
    let result = request(
        &disabled,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        login.clone(),
    )
    .await;
    assert_eq!(result.0, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(result.1["cache-control"], "no-store");
    for invalid in [
        "http://niu.example.test",
        "https://user:secret@niu.example.test",
        "https://niu.example.test/path",
        "https://niu.example.test/?query=1",
    ] {
        assert!(
            crate::admin::passwords::Runtime::new(invalid)
                .await
                .is_err()
        );
    }
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let app = router(state.clone());
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some("https://foreign.example.test"),
            login.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for _ in 0..5 {
        let result = request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            None,
            login.clone(),
        )
        .await;
        assert_eq!(result.0, StatusCode::UNAUTHORIZED);
        assert!(!result.2.to_string().contains("private passphrase"));
    }
    let reopened = router(state);
    let result = request(
        &reopened,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        login,
    )
    .await;
    assert_eq!(result.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(result.1["retry-after"], "60");
    assert_eq!(result.1["cache-control"], "no-store");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn member_sign_out_revokes_only_current_session_and_survives_reopening(pool: PgPool) {
    assert!(
        crate::admin::passwords::Runtime::from_setting("")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        crate::admin::passwords::Runtime::from_setting(" ")
            .await
            .is_err()
    );
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let workspace = store.default_workspace().await.unwrap();
    let scope = OperatorScope {
        organization_id: workspace.organization_id,
        project_id: Some(workspace.project_id),
    };
    let first = store
        .create_operator(
            scope,
            "Sign-out viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let second = store
        .create_operator_session(first.operator_id, 3600, OperatorAuditActor::Installation)
        .await
        .unwrap();
    let other = store
        .create_operator(
            scope,
            "Other viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, headers, body) = request(
        &app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(&first.token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body, Value::Null);
    let reopened = router(test_state(None, pool.clone()));
    assert!(store.authenticate_operator(&first.token).await.is_err());
    assert!(store.authenticate_operator(&second.token).await.is_ok());
    assert!(store.authenticate_operator(&other.token).await.is_ok());
    for token in [
        None,
        Some(first.token.as_str()),
        Some(ADMIN),
        Some("invalid"),
    ] {
        assert_eq!(
            request(
                &reopened,
                Method::POST,
                "/api/v1/auth/logout",
                token,
                None,
                Value::Null
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM operator_audit_events WHERE action='session_revoked' AND target_operator_id=$1 AND target_session_id=$2 AND actor_operator_id=$1")
        .bind(first.operator_id).bind(first.session.id).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1);
    sqlx::query("UPDATE admin_sessions SET expires_at_unix=1 WHERE id=$1")
        .bind(second.session.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(
            &reopened,
            Method::POST,
            "/api/v1/auth/logout",
            Some(&second.token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

async fn cookie_request(
    app: &Router,
    method: Method,
    path: &str,
    cookie: &str,
    origin: Option<&str>,
    site: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", cookie);
    if let Some(origin) = origin {
        builder = builder.header("origin", origin);
    }
    if let Some(site) = site {
        builder = builder.header("sec-fetch-site", site);
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    (
        status,
        headers,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn browser_sessions_are_scoped_http_only_origin_checked_and_durably_revoked(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let workspace = store.default_workspace().await.unwrap();
    let member = store
        .create_operator(
            OperatorScope {
                organization_id: workspace.organization_id,
                project_id: Some(workspace.project_id),
            },
            "Browser viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_member_password(
            member.operator_id,
            "browser@example.test",
            &niu_storage::passwords::hash_password("synthetic browser passphrase").unwrap(),
            None,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state.clone());
    let (config_status, config_headers, config_body) = request(
        &app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(config_status, StatusCode::OK);
    assert_eq!(config_headers["cache-control"], "no-store");
    assert_eq!(config_body["password_login"], true);
    let input = json!({"email":"browser@example.test","password":"synthetic browser passphrase"});
    for origin in [None, Some("https://hostile.example")] {
        assert_eq!(
            request(
                &app,
                Method::POST,
                "/api/v1/auth/browser/login",
                None,
                origin,
                input.clone()
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    let (status, headers, body) = request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/login",
        None,
        Some("https://niu.example.test"),
        input,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert!(body.get("token").is_none());
    assert_eq!(
        body["session"]["operator_id"],
        member.operator_id.to_string()
    );
    let set_cookie = headers["set-cookie"].to_str().unwrap();
    for attribute in [
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=28800",
    ] {
        assert!(set_cookie.contains(attribute));
    }
    let cookie = set_cookie.split(';').next().unwrap();
    for (present_cookie, bearer, expected) in [
        (cookie, "niu-browser-member-session", StatusCode::OK),
        ("", "niu-browser-member-session", StatusCode::UNAUTHORIZED),
        (cookie, "invalid-explicit-bearer", StatusCode::UNAUTHORIZED),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/session")
                    .header("cookie", present_cookie)
                    .header("sec-fetch-site", "same-origin")
                    .header("authorization", format!("Bearer {bearer}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
        assert_eq!(response.headers()["cache-control"], "no-store");
    }
    for (origin, site) in [
        (None, None),
        (None, Some("cross-site")),
        (Some("https://hostile.example"), Some("same-origin")),
    ] {
        assert_eq!(
            cookie_request(&app, Method::GET, "/api/v1/session", cookie, origin, site)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    let (status, _, principal) = cookie_request(
        &app,
        Method::GET,
        "/api/v1/session",
        cookie,
        None,
        Some("same-origin"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(principal["data"]["kind"], "operator");
    assert_eq!(principal["data"]["operator"]["role"], "viewer");
    assert_eq!(principal["data"]["permissions"]["manage_operators"], false);
    assert_eq!(
        cookie_request(
            &app,
            Method::GET,
            "/api/v1/session",
            &format!("{cookie}; {cookie}"),
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        cookie_request(
            &app,
            Method::GET,
            "/api/v1/session",
            &format!("__Host-niu_member_session={ADMIN}"),
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        cookie_request(
            &app,
            Method::POST,
            "/api/v1/auth/browser/logout",
            cookie,
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        cookie_request(
            &app,
            Method::GET,
            "/api/v1/session",
            cookie,
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::OK
    );
    for site in ["cross-site", "same-site", "none", "invalid"] {
        assert_eq!(
            cookie_request(
                &app,
                Method::GET,
                "/api/v1/session",
                cookie,
                Some("https://niu.example.test"),
                Some(site)
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            cookie_request(
                &app,
                Method::POST,
                "/api/v1/auth/browser/logout",
                cookie,
                Some("https://niu.example.test"),
                Some(site)
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    for header_name in ["authorization", "origin", "sec-fetch-site"] {
        let mut builder = Request::builder()
            .uri("/api/v1/session")
            .header("cookie", cookie)
            .header("origin", "https://niu.example.test")
            .header("sec-fetch-site", "same-origin")
            .header("authorization", "Bearer niu-browser-member-session");
        builder = builder.header(
            header_name,
            match header_name {
                "authorization" => "Bearer invalid",
                "origin" => "https://niu.example.test",
                _ => "same-origin",
            },
        );
        let response = app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            if header_name == "authorization" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::FORBIDDEN
            }
        );
    }
    sqlx::query("CREATE FUNCTION reject_signout_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.action='session_revoked' THEN RAISE EXCEPTION 'synthetic signout audit failure'; END IF; RETURN NEW; END $$")
        .execute(&pool).await.unwrap();
    sqlx::query("CREATE TRIGGER reject_signout_audit BEFORE INSERT ON operator_audit_events FOR EACH ROW EXECUTE FUNCTION reject_signout_audit()")
        .execute(&pool).await.unwrap();
    let (failed, failed_headers, failed_body) = cookie_request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/logout",
        cookie,
        Some("https://niu.example.test"),
        None,
    )
    .await;
    assert_eq!(failed, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(failed_headers["cache-control"], "no-store");
    assert!(!failed_headers.contains_key("set-cookie"));
    assert!(
        !failed_body
            .to_string()
            .contains("synthetic signout audit failure")
    );
    assert_eq!(
        cookie_request(
            &app,
            Method::GET,
            "/api/v1/session",
            cookie,
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::OK
    );
    sqlx::query("DROP TRIGGER reject_signout_audit ON operator_audit_events")
        .execute(&pool)
        .await
        .unwrap();
    let (status, headers, _) = cookie_request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/logout",
        cookie,
        Some("https://niu.example.test"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let reopened = router(state);
    assert_eq!(
        cookie_request(
            &reopened,
            Method::GET,
            "/api/v1/session",
            cookie,
            None,
            Some("same-origin")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        cookie_request(
            &reopened,
            Method::POST,
            "/api/v1/auth/browser/logout",
            cookie,
            Some("https://niu.example.test"),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn viewer_password_change_requires_current_proof_and_revokes_only_own_sessions(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let workspace = store.default_workspace().await.unwrap();
    let scope = OperatorScope {
        organization_id: workspace.organization_id,
        project_id: Some(workspace.project_id),
    };
    let member = store
        .create_operator(
            scope,
            "Self-service viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let other = store
        .create_operator(
            scope,
            "Unchanged viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_member_password(
            member.operator_id,
            "self@example.test",
            &niu_storage::passwords::hash_password("synthetic current passphrase").unwrap(),
            None,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let verified = store
        .member_password_credential("self@example.test")
        .await
        .unwrap()
        .unwrap()
        .verify("synthetic current passphrase")
        .unwrap();
    let stale = store
        .member_password_credential("self@example.test")
        .await
        .unwrap()
        .unwrap()
        .verify("synthetic current passphrase")
        .unwrap();
    let current = store.issue_password_login_session(verified).await.unwrap();
    let second = store
        .create_operator_session(member.operator_id, 3600, OperatorAuditActor::Installation)
        .await
        .unwrap();
    let app = router(state);
    let good = json!({"current_password":"synthetic current passphrase","password":"synthetic replacement passphrase"});
    assert_eq!(
        request(
            &app,
            Method::PUT,
            "/api/v1/auth/password",
            Some(ADMIN),
            None,
            good.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for (body, expected) in [
        (
            json!({"current_password":"wrong","password":"synthetic replacement passphrase"}),
            StatusCode::UNAUTHORIZED,
        ),
        (
            json!({"current_password":"synthetic current passphrase","password":"short"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"current_password":"synthetic current passphrase","password":"synthetic replacement passphrase","operator_id":other.operator_id}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        assert_eq!(
            request(
                &app,
                Method::PUT,
                "/api/v1/auth/password",
                Some(&current.token),
                None,
                body
            )
            .await
            .0,
            expected
        );
        assert!(store.authenticate_operator(&current.token).await.is_ok());
        assert!(store.authenticate_operator(&second.token).await.is_ok());
    }
    let (status, headers, body) = request(
        &app,
        Method::PUT,
        "/api/v1/auth/password",
        Some(&current.token),
        None,
        good,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body, json!({"revision":2,"sign_in_required":true}));
    assert!(!headers.contains_key("set-cookie"));
    assert!(store.authenticate_operator(&current.token).await.is_err());
    assert!(store.authenticate_operator(&second.token).await.is_err());
    assert!(store.authenticate_operator(&other.token).await.is_ok());
    assert!(matches!(
        store
            .change_verified_member_password(
                stale,
                &niu_storage::passwords::hash_password("synthetic stale replacement").unwrap()
            )
            .await,
        Err(niu_storage::StoreError::Conflict)
    ));
    assert!(
        store
            .member_password_credential("self@example.test")
            .await
            .unwrap()
            .unwrap()
            .verify("synthetic current passphrase")
            .is_none()
    );
    let (status, _, body) = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        json!({"email":"self@example.test","password":"synthetic replacement passphrase"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        store
            .authenticate_operator(body["token"].as_str().unwrap())
            .await
            .is_ok()
    );
    let own_changes: i64 = sqlx::query_scalar("SELECT count(*) FROM operator_audit_events WHERE action='password_changed' AND actor_operator_id=$1 AND target_operator_id=$1")
        .bind(member.operator_id).fetch_one(&pool).await.unwrap();
    assert_eq!(own_changes, 1);
    sqlx::query(
        "UPDATE password_login_admission SET window_start=clock_timestamp()-interval '2 minutes'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (_, browser_headers, _) = request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/login",
        None,
        Some("https://niu.example.test"),
        json!({"email":"self@example.test","password":"synthetic replacement passphrase"}),
    )
    .await;
    let cookie = browser_headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    for origin in [
        None,
        Some("https://hostile.example"),
        Some("https://niu.example.test"),
    ] {
        let mut builder = Request::builder()
            .method(Method::PUT)
            .uri("/api/v1/auth/password")
            .header("cookie", cookie)
            .header("sec-fetch-site", "same-origin")
            .header("content-type", "application/json");
        if let Some(origin) = origin {
            builder = builder.header("origin", origin);
        }
        let response = app.clone().oneshot(builder.body(Body::from(json!({"current_password":"synthetic replacement passphrase","password":"synthetic final passphrase"}).to_string())).unwrap()).await.unwrap();
        if origin == Some("https://niu.example.test") {
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                response.headers()["set-cookie"]
                    .to_str()
                    .unwrap()
                    .contains("Max-Age=0")
            );
        } else {
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert!(!response.headers().contains_key("set-cookie"));
        }
    }
    assert!(
        store
            .authenticate_operator(body["token"].as_str().unwrap())
            .await
            .is_err()
    );
    assert!(store.authenticate_operator(&other.token).await.is_ok());
    assert!(
        store
            .member_password_credential("self@example.test")
            .await
            .unwrap()
            .unwrap()
            .verify("synthetic final passphrase")
            .is_some()
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn customer_console_provisioning_handoff_preserves_company_isolation(pool: PgPool) {
    let captured = Captured::default();
    let upstream = Router::new()
        .route("/v1/chat/completions", post(provider))
        .with_state(captured.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let mut state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    Arc::make_mut(&mut state.config).models.clear();
    let cipher = Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "customer-handoff-fixture-master-key-1234567890",
        )
        .unwrap(),
    );
    state.vendor_cipher = Some(cipher.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let original = state.store.default_workspace().await.unwrap();
    let store = state.store.clone();
    // Use the same registered, qualified supply required by platform pricing.
    let vendor_id = Uuid::new_v4();
    let vendor = store
        .create_vendor(niu_storage::VendorInput {
            id: vendor_id,
            name: "Customer handoff Provider key".into(),
            adapter: "openai".into(),
            api_base: format!("http://{address}/v1"),
            enabled: true,
            credential_ciphertext: cipher.seal(vendor_id, "provider-secret-token").unwrap(),
        })
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Customer handoff Provider")
        .await
        .unwrap();
    store
        .associate_vendor_supplier(vendor_id, supplier, vendor.revision)
        .await
        .unwrap();
    store.upsert_vendor_model(vendor_id, niu_storage::VendorModelInput {
        alias: "fast".into(), upstream_model: "provider-secret-model".into(), enabled: true,
        public_catalog: true, capabilities: json!({}), expected_revision: None,
        pricing: Some(json!({"currency":"USD","api_prompt_rate":2000000,"api_completion_rate":4000000,"cash_prompt_rate":1000000,"cash_completion_rate":2000000,"max_input_tokens":64,"max_output_tokens":10})),
    }).await.unwrap();
    let offer_revision = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "fast".into(),
                currency: "USD".into(),
                prompt_rate: "1000000".into(),
                completion_rate: "2000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='fast'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            supplier,
            offer,
            offer_revision,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let manager = store
        .create_operator(
            niu_storage::OperatorScope {
                organization_id: original.organization_id,
                project_id: None,
            },
            "Handoff supply manager",
            niu_storage::OperatorRole::Owner,
            3600,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_provider_member(supplier, manager.operator_id, "manager", true)
        .await
        .unwrap();
    let app = router(state);
    async fn create(app: &Router, path: &str, key: &str, body: Value) -> Value {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("authorization", format!("Bearer {ADMIN}"))
                    .header("content-type", "application/json")
                    .header("idempotency-key", key)
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }
    let company = create(
        &app,
        "/api/v1/organizations",
        "customer-handoff-company",
        json!({"name":"Separate customer"}),
    )
    .await;
    let workspace = create(&app, "/api/v1/workspaces", "customer-handoff-workspace", json!({"organization_id":company["id"],"name":"Customer workspace","slug":"customer-workspace"})).await;
    let input = json!({"organization_id":company["id"],"project_id":null,"name":"Customer owner","role":"owner","issue_session":false});
    let owner = create(
        &app,
        "/api/v1/members",
        "customer-handoff-owner",
        input.clone(),
    )
    .await;
    assert_eq!(
        owner,
        create(&app, "/api/v1/members", "customer-handoff-owner", input).await
    );
    assert!(owner["token"].is_null());
    let password_path = format!(
        "/api/v1/members/{}/password",
        owner["operator"]["id"].as_str().unwrap()
    );
    assert_eq!(request(&app, Method::PUT, &password_path, Some(ADMIN), None,
        json!({"email":"customer@example.test","password":"synthetic customer handoff password","expected_revision":null})).await.0, StatusCode::OK);
    let login = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        json!({"email":"customer@example.test","password":"synthetic customer handoff password"}),
    )
    .await;
    assert_eq!(login.0, StatusCode::OK);
    let token = login.2["token"].as_str().unwrap();
    let principal = store.authenticate_operator(token).await.unwrap();
    assert_eq!(principal.role, OperatorRole::Owner);
    assert_eq!(
        principal.scope.organization_id.to_string(),
        company["id"].as_str().unwrap()
    );
    assert_eq!(principal.scope.project_id, None);
    let companies = request(
        &app,
        Method::GET,
        "/api/v1/organizations",
        Some(token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(companies.0, StatusCode::OK);
    assert_eq!(companies.2["data"].as_array().unwrap().len(), 1);
    assert_eq!(companies.2["data"][0]["id"], company["id"]);
    let workspaces = request(
        &app,
        Method::GET,
        "/api/v1/workspaces",
        Some(token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(workspaces.0, StatusCode::OK);
    assert_eq!(workspaces.2["data"].as_array().unwrap().len(), 1);
    assert_eq!(workspaces.2["data"][0]["id"], workspace["id"]);
    let foreign_users = format!(
        "/api/v1/members?organization_id={}",
        original.organization_id
    );
    assert_eq!(
        request(
            &app,
            Method::GET,
            &foreign_users,
            Some(token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/api/v1/setup/default-workspace",
            Some(token),
            None,
            json!({})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let self_created = request(
        &app,
        Method::POST,
        "/api/v1/organizations",
        Some(token),
        None,
        json!({"name":"Independent customer"}),
    )
    .await;
    assert_eq!(self_created.0, StatusCode::CREATED, "{}", self_created.2);
    assert_eq!(self_created.2["slug"], "independent-customer");
    assert_ne!(self_created.2["id"], company["id"]);
    let scope = niu_storage::TenantScope {
        organization_id: Uuid::parse_str(company["id"].as_str().unwrap()).unwrap(),
        project_id: Uuid::parse_str(workspace["id"].as_str().unwrap()).unwrap(),
    };
    store.create_budget(scope, "USD", 1000).await.unwrap();
    store
        .publish_retail_standard(
            niu_storage::RetailStandardPublication {
                model_alias: "fast".into(),
                currency: "USD".into(),
                schedule: niu_storage::RetailSchedule::Text(niu_storage::TextRetailSchedule {
                    prompt_rate: "1000000".into(),
                    completion_rate: "2000000".into(),
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: vec![],
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Customer handoff platform price".into(),
            },
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let selection = store.retail_text_enrollment(scope, "fast").await.unwrap();
    assert_eq!(selection["pricing_source"], "platform");
    assert_eq!(
        selection["version"], "0",
        "no workspace enrollment was created"
    );
    let key_path = format!("/api/v1/workspaces/{}/keys", scope.project_id);
    let key = request(
        &app,
        Method::POST,
        &key_path,
        Some(token),
        None,
        json!({"name":"Customer application","allowed_models":["fast"],"ttl_seconds":3600}),
    )
    .await;
    assert_eq!(key.0, StatusCode::CREATED, "{}", key.2);
    let secret = key.2["token"].as_str().unwrap();
    let models = request(
        &app,
        Method::GET,
        "/v1/models",
        Some(secret),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(models.0, StatusCode::OK);
    assert!(
        models.2["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|model| model["id"] == "fast")
    );
    let prompt =
        json!({"model":"fast","messages":[{"role":"user","content":"hi"}],"max_tokens":10});
    let denied = request(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(secret),
        None,
        prompt.clone(),
    )
    .await;
    assert_eq!(denied.0, StatusCode::PAYMENT_REQUIRED, "{}", denied.2);
    assert!(captured.0.lock().unwrap().is_none());
    // Trusted settlement is a controlled test boundary, not a simulated merchant checkout.
    store
        .record_settled_customer_funding(
            scope.organization_id,
            "USD",
            1000,
            "handoff-fixture",
            "first-funding",
        )
        .await
        .unwrap();
    let success = request(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(secret),
        None,
        prompt,
    )
    .await;
    assert_eq!(success.0, StatusCode::OK, "{}", success.2);
    assert_eq!(success.2["choices"][0]["message"]["content"], "ok");
    assert!(captured.0.lock().unwrap().is_some());
    let charges: i64 = sqlx::query_scalar("SELECT count(*) FROM customer_balance_entries WHERE organization_id=$1 AND project_id=$2 AND kind='charge'")
        .bind(scope.organization_id).bind(scope.project_id).fetch_one(&pool).await.unwrap();
    assert_eq!(charges, 1);

    // Verify self_created organization has independent zero-funded billing and no charges from Org 1
    let second_org_id = Uuid::parse_str(self_created.2["id"].as_str().unwrap()).unwrap();
    let second_charges: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM customer_balance_entries WHERE organization_id = $1",
    )
    .bind(second_org_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(second_charges, 0);

    // Switch session to self_created organization by slug, create a workspace, and verify authority
    let switched = request(
        &app,
        Method::PUT,
        "/api/v1/session/organization",
        Some(token),
        None,
        json!({"organization": "independent-customer"}),
    )
    .await;
    assert_eq!(switched.0, StatusCode::OK, "{}", switched.2);
    assert_eq!(
        switched.2["data"]["operator"]["organization_id"],
        self_created.2["id"]
    );
    assert_eq!(switched.2["data"]["operator"]["role"], "owner");

    // While switched to Org 2, Org 1 workspace/billing mutations fail with 404
    assert_eq!(
        request(
            &app,
            Method::GET,
            &format!(
                "/api/v1/organizations/{}/billing/balance",
                scope.organization_id
            ),
            Some(token),
            None,
            Value::Null,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            Method::GET,
            &format!("/api/v1/workspaces/{}/requests/export", scope.project_id),
            Some(token),
            None,
            Value::Null,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // Rename Org 2 and verify slug remains immutable and resolvable via /organizations/by-route/{slug}
    let renamed = request(
        &app,
        Method::PATCH,
        &format!("/api/v1/organizations/{second_org_id}"),
        Some(token),
        None,
        json!({"name": "Independent Customer Renamed"}),
    )
    .await;
    assert_eq!(renamed.0, StatusCode::OK, "{}", renamed.2);
    assert_eq!(renamed.2["name"], "Independent Customer Renamed");
    assert_eq!(renamed.2["slug"], "independent-customer");

    let by_route = request(
        &app,
        Method::GET,
        "/api/v1/organizations/independent-customer",
        Some(token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(by_route.0, StatusCode::OK, "{}", by_route.2);
    assert_eq!(by_route.2["id"], self_created.2["id"]);

    // Verify customer billing overview and transactions never expose supplier/procurement fields
    let org2_balance = request(
        &app,
        Method::GET,
        &format!("/api/v1/organizations/{second_org_id}/billing/balance"),
        Some(token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(org2_balance.0, StatusCode::OK, "{}", org2_balance.2);
    let balance_text = org2_balance.2.to_string();
    for forbidden_term in [
        "supplier",
        "purchase_price",
        "procurement",
        "margin",
        "provider-secret",
    ] {
        assert!(!balance_text.contains(forbidden_term));
    }

    upstream_task.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn multi_organization_membership_claiming_isolation_and_internal_mode_admission(
    pool: PgPool,
) {
    let captured = Captured::default();
    let upstream = Router::new()
        .route("/v1/chat/completions", post(provider))
        .with_state(captured.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let mut state = test_state(Some(format!("http://{address}/v1")), pool.clone());
    Arc::make_mut(&mut state.config).models.clear();
    let cipher = Arc::new(
        crate::vendors::crypto::CredentialCipher::new(
            "multi-org-isolation-fixture-master-key-12345",
        )
        .unwrap(),
    );
    state.vendor_cipher = Some(cipher.clone());
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    crate::payments::readiness::configure_test_gateway(&mut state).await;
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let original = state.store.default_workspace().await.unwrap();
    let store = state.store.clone();
    let vendor_id = Uuid::new_v4();
    let vendor = store
        .create_vendor(niu_storage::VendorInput {
            id: vendor_id,
            name: "Multi-org Provider key".into(),
            adapter: "openai".into(),
            api_base: format!("http://{address}/v1"),
            enabled: true,
            credential_ciphertext: cipher.seal(vendor_id, "provider-secret-token").unwrap(),
        })
        .await
        .unwrap();
    let supplier = store
        .create_provider_business("Multi-org Provider")
        .await
        .unwrap();
    store
        .associate_vendor_supplier(vendor_id, supplier, vendor.revision)
        .await
        .unwrap();
    store
        .upsert_vendor_model(
            vendor_id,
            niu_storage::VendorModelInput {
                alias: "fast".into(),
                upstream_model: "provider-secret-model".into(),
                enabled: true,
                public_catalog: true,
                capabilities: json!({}),
                expected_revision: None,
                pricing: Some(json!({
                    "currency":"USD",
                    "api_prompt_rate":2000000,
                    "api_completion_rate":4000000,
                    "cash_prompt_rate":1000000,
                    "cash_completion_rate":2000000,
                    "max_input_tokens":64,
                    "max_output_tokens":10
                })),
            },
        )
        .await
        .unwrap();
    let offer_revision = store
        .publish_provider_offer(
            supplier,
            &niu_storage::ProviderOfferInput {
                model_alias: "fast".into(),
                currency: "USD".into(),
                prompt_rate: "1000000".into(),
                completion_rate: "2000000".into(),
                expected_revision: None,
            },
        )
        .await
        .unwrap();
    let offer: Uuid = sqlx::query_scalar(
        "SELECT id FROM provider_offers WHERE provider_id=$1 AND model_alias='fast'",
    )
    .bind(supplier)
    .fetch_one(&pool)
    .await
    .unwrap();
    store
        .enable_authorized_provider_offer(
            supplier,
            offer,
            offer_revision,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let supply_mgr = store
        .create_operator(
            niu_storage::OperatorScope {
                organization_id: original.organization_id,
                project_id: None,
            },
            "Supply manager",
            niu_storage::OperatorRole::Owner,
            3600,
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_provider_member(supplier, supply_mgr.operator_id, "manager", true)
        .await
        .unwrap();
    store
        .publish_retail_standard(
            niu_storage::RetailStandardPublication {
                model_alias: "fast".into(),
                currency: "USD".into(),
                schedule: niu_storage::RetailSchedule::Text(niu_storage::TextRetailSchedule {
                    prompt_rate: "1000000".into(),
                    completion_rate: "2000000".into(),
                    cached_prompt_rate: None,
                    cache_write_prompt_rate: None,
                    reasoning_completion_rate: None,
                    minimum_charge_nanos: "0".into(),
                    request_fee_nanos: "0".into(),
                    context_tiers: vec![],
                }),
                expected_version: "0".into(),
                idempotency_key: Uuid::new_v4(),
                reason: "Multi-org retail price".into(),
            },
            niu_storage::OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    let app = router(state.clone());

    // 1. Provision user Alice with a password login in Org A
    let org_a_owner = store
        .create_operator(
            OperatorScope {
                organization_id: original.organization_id,
                project_id: None,
            },
            "Alice Chen",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    store
        .set_member_password(
            org_a_owner.operator_id,
            "alice@example.test",
            &niu_storage::passwords::hash_password("alice-passphrase-12345").unwrap(),
            None,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let alice_login = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        json!({"email":"alice@example.test","password":"alice-passphrase-12345"}),
    )
    .await;
    assert_eq!(alice_login.0, StatusCode::OK);
    let alice_token = alice_login.2["token"].as_str().unwrap().to_string();

    // 2. Self-service organization creation idempotency over HTTP (concurrent same-key retries + conflict on changed input)
    let create_req = |key: &str, body: Value| {
        let app = app.clone();
        let token = alice_token.clone();
        let key = key.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/organizations")
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", "application/json")
                        .header("idempotency-key", key)
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), 16384).await.unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    let (r1, r2) = tokio::join!(
        create_req(
            "alice-org-b-key",
            json!({"name": "Alice Studio", "slug": "alice-studio"})
        ),
        create_req(
            "alice-org-b-key",
            json!({"name": "Alice Studio", "slug": "alice-studio"})
        ),
    );
    assert_eq!(r1.0, StatusCode::CREATED, "{}", r1.1);
    assert_eq!(r2.0, StatusCode::CREATED, "{}", r2.1);
    assert_eq!(r1.1["id"], r2.1["id"]);
    assert_eq!(r1.1["slug"], "alice-studio");
    let org_b_id = Uuid::parse_str(r1.1["id"].as_str().unwrap()).unwrap();

    // Changed input with same idempotency key returns 409 Conflict
    let conflict = create_req(
        "alice-org-b-key",
        json!({"name": "Different Studio", "slug": "alice-studio"}),
    )
    .await;
    assert_eq!(conflict.0, StatusCode::CONFLICT, "{}", conflict.1);

    // 3. Provision a separate organization Org C owned by Bob; Bob invites "Alice Chen" (matching name, no auto-link)
    let org_c_id = store.create_organization("Bob Ventures").await.unwrap();
    let bob_owner = store
        .create_operator(
            OperatorScope {
                organization_id: org_c_id,
                project_id: None,
            },
            "Bob Owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    // Bob creates an operator named "Alice Chen" in Org C via HTTP
    let invited = request(
        &app,
        Method::POST,
        "/api/v1/members",
        Some(&bob_owner.token),
        None,
        json!({
            "organization_id": org_c_id,
            "project_id": null,
            "name": "Alice Chen",
            "role": "viewer",
            "expires_in_seconds": 3600
        }),
    )
    .await;
    assert_eq!(invited.0, StatusCode::CREATED, "{}", invited.2);
    let invite_token = invited.2["token"].as_str().unwrap().to_string();
    let invited_op_id = Uuid::parse_str(invited.2["operator"]["id"].as_str().unwrap()).unwrap();

    // Matching name does NOT grant Alice access to Org C before claiming
    let alice_orgs_before = request(
        &app,
        Method::GET,
        "/api/v1/organizations",
        Some(&alice_token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(alice_orgs_before.0, StatusCode::OK);
    assert_eq!(alice_orgs_before.2["data"].as_array().unwrap().len(), 2);

    // Alice claims the membership via POST /api/v1/session/memberships
    let claimed = request(
        &app,
        Method::POST,
        "/api/v1/session/memberships",
        Some(&alice_token),
        None,
        json!({"token": invite_token}),
    )
    .await;
    assert_eq!(claimed.0, StatusCode::OK, "{}", claimed.2);
    assert_eq!(
        claimed.2["data"]["operator"]["organization_id"],
        org_c_id.to_string()
    );
    assert_eq!(claimed.2["data"]["operator"]["role"], "viewer");
    // The one-time invite token is now revoked
    assert!(store.authenticate_operator(&invite_token).await.is_err());

    // Alice now sees 3 organizations
    let alice_orgs_after = request(
        &app,
        Method::GET,
        "/api/v1/organizations",
        Some(&alice_token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(alice_orgs_after.2["data"].as_array().unwrap().len(), 3);

    // Bob promotes Alice in Org C from viewer -> admin -> owner, tests last-owner protection, then demotes and revokes
    for (expected, next) in [("viewer", "admin"), ("admin", "owner")] {
        let role_resp = request(
            &app,
            Method::PATCH,
            &format!("/api/v1/members/{invited_op_id}"),
            Some(&bob_owner.token),
            None,
            json!({"role": next, "expected_role": expected}),
        )
        .await;
        assert_eq!(role_resp.0, StatusCode::OK, "{}", role_resp.2);
    }
    // Demoting Alice back to viewer succeeds because Bob is still an owner, then demoting Bob (now the last owner) fails with 409 Conflict
    assert_eq!(
        request(
            &app,
            Method::PATCH,
            &format!("/api/v1/members/{invited_op_id}"),
            Some(&bob_owner.token),
            None,
            json!({"role": "viewer", "expected_role": "owner"}),
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &app,
            Method::PATCH,
            &format!("/api/v1/members/{}", bob_owner.operator_id),
            Some(ADMIN),
            None,
            json!({"role": "viewer", "expected_role": "owner"}),
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // 4. Workspace-only user in Org B cannot manage shared organization billing or grant organization access
    let switch_to_b = request(
        &app,
        Method::PUT,
        "/api/v1/session/organization",
        Some(&alice_token),
        None,
        json!({"organization": "alice-studio"}),
    )
    .await;
    assert_eq!(switch_to_b.0, StatusCode::OK);
    let ws_b = request(
        &app,
        Method::POST,
        "/api/v1/workspaces",
        Some(&alice_token),
        None,
        json!({"organization_id": org_b_id, "name": "Studio Workspace", "slug": "studio-workspace"}),
    )
    .await;
    assert_eq!(ws_b.0, StatusCode::CREATED, "{}", ws_b.2);
    let ws_b_id = Uuid::parse_str(ws_b.2["id"].as_str().unwrap()).unwrap();

    let ws_only_op = request(
        &app,
        Method::POST,
        "/api/v1/members",
        Some(&alice_token),
        None,
        json!({
            "organization_id": org_b_id,
            "project_id": ws_b_id,
            "name": "Workspace Scoped Owner",
            "role": "owner",
            "expires_in_seconds": 3600
        }),
    )
    .await;
    assert_eq!(ws_only_op.0, StatusCode::CREATED, "{}", ws_only_op.2);
    let ws_only_token = ws_only_op.2["token"].as_str().unwrap();

    // Workspace-only owner cannot create organization-wide operators, rename organization, or access organization billing
    assert!(matches!(
        request(
            &app,
            Method::POST,
            "/api/v1/members",
            Some(ws_only_token),
            None,
            json!({
                "organization_id": org_b_id,
                "project_id": null,
                "name": "Escalated Org Owner",
                "role": "owner",
                "expires_in_seconds": 3600
            }),
        )
        .await
        .0,
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));
    assert!(matches!(
        request(
            &app,
            Method::PATCH,
            &format!("/api/v1/organizations/{org_b_id}"),
            Some(ws_only_token),
            None,
            json!({"name": "Unauthorized Rename"}),
        )
        .await
        .0,
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));
    assert!(matches!(
        request(
            &app,
            Method::GET,
            &format!("/api/v1/organizations/{org_b_id}/billing/balance"),
            Some(ws_only_token),
            None,
            Value::Null,
        )
        .await
        .0,
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));

    // 5. Race test: concurrent organization switch / revocation against workspace mutations and dispatch
    let revoke_path = format!("/api/v1/members/{invited_op_id}");
    let switch_fut = request(
        &app,
        Method::PUT,
        "/api/v1/session/organization",
        Some(&alice_token),
        None,
        json!({"organization": original.organization_id.to_string()}),
    );
    let revoke_c_fut = request(
        &app,
        Method::DELETE,
        &revoke_path,
        Some(&bob_owner.token),
        None,
        Value::Null,
    );
    let (switch_res, revoke_res) = tokio::join!(switch_fut, revoke_c_fut);
    assert_eq!(switch_res.0, StatusCode::OK);
    assert_eq!(revoke_res.0, StatusCode::NO_CONTENT);
    // Switching to revoked Org C now fails with 404
    assert_eq!(
        request(
            &app,
            Method::PUT,
            "/api/v1/session/organization",
            Some(&alice_token),
            None,
            json!({"organization": org_c_id.to_string()}),
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // 6. Self-funded Internal operating mode vs Resale mode admission for zero-funded Org B
    let switch_back_b = request(
        &app,
        Method::PUT,
        "/api/v1/session/organization",
        Some(&alice_token),
        None,
        json!({"organization": "alice-studio"}),
    )
    .await;
    assert_eq!(switch_back_b.0, StatusCode::OK);
    let key_b = request(
        &app,
        Method::POST,
        &format!("/api/v1/workspaces/{ws_b_id}/keys"),
        Some(&alice_token),
        None,
        json!({"name":"Studio Key","allowed_models":["fast"],"ttl_seconds":3600}),
    )
    .await;
    assert_eq!(key_b.0, StatusCode::CREATED, "{}", key_b.2);
    let secret_b = key_b.2["token"].as_str().unwrap();
    let prompt =
        json!({"model":"fast","messages":[{"role":"user","content":"hi"}],"max_tokens":10});

    // In Resale mode, zero-funded Org B is rejected with 402 Payment Required
    let resale_denied = request(
        &app,
        Method::POST,
        "/v1/chat/completions",
        Some(secret_b),
        None,
        prompt.clone(),
    )
    .await;
    assert_eq!(resale_denied.0, StatusCode::PAYMENT_REQUIRED);

    // In self-funded Internal mode, an owner-funded vendor scoped to Org B is admitted without customer balance debit and isolated from Org A
    let mut internal_state = state.clone();
    internal_state.operating_mode = crate::state::OperatingMode::Internal;
    let internal_app = router(internal_state);
    let personal_vendor = request(
        &internal_app,
        Method::POST,
        "/api/v1/admin/providers/connections",
        Some(ADMIN),
        None,
        json!({
            "name": "Org B Personal Key",
            "adapter": "openai",
            "api_base": format!("http://{address}/v1"),
            "api_key": "org-b-personal-secret",
            "create_supplier": true,
            "personal_organization_id": org_b_id
        }),
    )
    .await;
    assert_eq!(
        personal_vendor.0,
        StatusCode::CREATED,
        "{}",
        personal_vendor.2
    );
    let personal_vendor_id = personal_vendor.2["data"]["id"].as_str().unwrap();
    let add_model = request(
        &internal_app,
        Method::POST,
        &format!("/api/v1/admin/providers/connections/{personal_vendor_id}/models"),
        Some(ADMIN),
        None,
        json!({
            "alias": "internal-fast",
            "upstream_model": "provider-secret-model",
            "enabled": true,
            "public_catalog": false,
            "capabilities": {},
            "expected_revision": null
        }),
    )
    .await;
    assert_eq!(add_model.0, StatusCode::OK, "{}", add_model.2);
    let internal_key_b = store
        .issue_key(
            niu_storage::TenantScope {
                organization_id: org_b_id,
                project_id: ws_b_id,
            },
            "Studio Internal Key",
            &["internal-fast".to_owned()],
            3600,
        )
        .await
        .unwrap();
    let internal_ok = request(
        &internal_app,
        Method::POST,
        "/v1/chat/completions",
        Some(&internal_key_b.token),
        None,
        json!({"model":"internal-fast","messages":[{"role":"user","content":"hi"}],"max_tokens":10}),
    )
    .await;
    assert_eq!(internal_ok.0, StatusCode::OK, "{}", internal_ok.2);

    // Org A cannot invoke Org B's owner-funded personal model
    let org_a_key = store
        .issue_key(original, "Org A Key", &["internal-fast".to_owned()], 3600)
        .await
        .unwrap();
    let foreign_internal = request(
        &internal_app,
        Method::POST,
        "/v1/chat/completions",
        Some(&org_a_key.token),
        None,
        json!({"model":"internal-fast","messages":[{"role":"user","content":"hi"}],"max_tokens":10}),
    )
    .await;
    assert_eq!(foreign_internal.0, StatusCode::NOT_FOUND);

    upstream_task.abort();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn limited_preview_registration_requires_approval_and_provisions_workspace_owner(
    pool: PgPool,
) {
    let mut state = test_state(None, pool.clone());
    // Default /auth/config keeps registration_mode disabled until password auth is configured.
    let disabled_app = router(state.clone());
    let no_auth_config = request(
        &disabled_app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(no_auth_config.0, StatusCode::OK);
    assert_eq!(no_auth_config.2["password_login"], false);
    assert_eq!(no_auth_config.2["registration_mode"], "disabled");

    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    state
        .store
        .configure_platform_currency("USD")
        .await
        .unwrap();
    let app = router(state.clone());

    let auth_config = request(
        &app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(auth_config.0, StatusCode::OK);
    assert_eq!(auth_config.2["password_login"], true);
    assert_eq!(auth_config.2["registration_mode"], "approval_required");

    // Non-platform operators cannot inspect or manage Limited Preview registrations.
    let scope = state.store.default_workspace().await.unwrap();
    let ordinary_owner = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Ordinary Owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    for (method, path, payload) in [
        (Method::GET, "/api/v1/admin/registration", Value::Null),
        (Method::GET, "/api/v1/admin/registrations", Value::Null),
        (
            Method::PUT,
            "/api/v1/admin/registration",
            json!({ "mode": "disabled", "expected_revision": "1" }),
        ),
    ] {
        let denied = request(
            &app,
            method,
            path,
            Some(&ordinary_owner.token),
            None,
            payload,
        )
        .await;
        assert_eq!(denied.0, StatusCode::FORBIDDEN);
    }

    // Registration submission requires the configured HTTPS Origin header and valid password policy.
    let valid_submission = json!({
        "name": "Ada Lovelace",
        "email": "Ada@Example.Test",
        "password": "synthetic preview passphrase 1",
        "organization_name": "Analytical Engine Co",
        "workspace_name": "Research Workspace",
        "note": "Evaluating multi-agent tools"
    });
    for bad_origin in [None, Some("https://hostile.example")] {
        let rejected = request(
            &app,
            Method::POST,
            "/api/v1/auth/registrations",
            None,
            bad_origin,
            valid_submission.clone(),
        )
        .await;
        assert_eq!(rejected.0, StatusCode::FORBIDDEN);
    }
    let short_password = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Ada Lovelace",
            "email": "ada@example.test",
            "password": "short77"
        }),
    )
    .await;
    assert_eq!(short_password.0, StatusCode::BAD_REQUEST);

    let submitted = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        valid_submission.clone(),
    )
    .await;
    assert_eq!(submitted.0, StatusCode::ACCEPTED, "{}", submitted.2);
    assert_eq!(submitted.1["cache-control"], "no-store");
    assert_eq!(submitted.2, json!({ "status": "pending_approval" }));

    // Re-submitting the same email while pending returns identical 202 and must NOT overwrite the original hash.
    let hijack_attempt = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Attacker",
            "email": "ada@example.test",
            "password": "attacker override passphrase"
        }),
    )
    .await;
    assert_eq!(hijack_attempt.0, StatusCode::ACCEPTED);
    assert_eq!(hijack_attempt.2, json!({ "status": "pending_approval" }));

    // Logging in with the pending applicant's EXACT password returns 403 registration_pending_approval;
    // logging in with a wrong password returns indistinguishable 401 invalid credentials.
    let pending_login = request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/login",
        None,
        Some("https://niu.example.test"),
        json!({
            "email": "ada@example.test",
            "password": "synthetic preview passphrase 1"
        }),
    )
    .await;
    assert_eq!(
        pending_login.0,
        StatusCode::FORBIDDEN,
        "{}",
        pending_login.2
    );
    assert_eq!(
        pending_login.2["error"]["type"],
        "registration_pending_approval"
    );

    let wrong_pending_pw = request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/login",
        None,
        Some("https://niu.example.test"),
        json!({
            "email": "ada@example.test",
            "password": "attacker override passphrase"
        }),
    )
    .await;
    assert_eq!(wrong_pending_pw.0, StatusCode::UNAUTHORIZED);

    // Admin lists pending queue (never exposing password_hash).
    let queue = request(
        &app,
        Method::GET,
        "/api/v1/admin/registrations?status=pending",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(queue.0, StatusCode::OK, "{}", queue.2);
    assert_eq!(queue.2["counts"]["pending"], 1);
    assert_eq!(queue.2["data"].as_array().unwrap().len(), 1);
    let record = &queue.2["data"][0];
    assert_eq!(record["email"], "ada@example.test");
    assert_eq!(record["applicant_name"], "Ada Lovelace");
    assert!(record.get("password_hash").is_none());
    let request_id = record["id"].as_str().unwrap();

    // Admin approves registration -> atomically creates org + USD balance account + workspace + owner + credential
    // and scrubs stored password_hash from account_registration_requests.
    let approved = request(
        &app,
        Method::POST,
        &format!("/api/v1/admin/registrations/{request_id}/approve"),
        Some(ADMIN),
        None,
        json!({
            "expected_revision": "1",
            "organization_name": "Analytical Engine Corp",
            "workspace_name": "Primary Studio",
            "note": "Approved for preview cohort 1"
        }),
    )
    .await;
    assert_eq!(approved.0, StatusCode::OK, "{}", approved.2);
    assert_eq!(approved.2["data"]["status"], "approved");
    assert_eq!(
        approved.2["data"]["approved_organization_slug"],
        "analytical-engine-corp"
    );
    assert_eq!(
        approved.2["data"]["approved_workspace_slug"],
        "primary-studio"
    );

    let retained_hash: Option<String> = sqlx::query_scalar(
        "SELECT password_hash FROM account_registration_requests WHERE id = $1::uuid",
    )
    .bind(request_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(retained_hash.is_none());

    // Approved user signs in immediately with the password submitted during registration!
    let bearer_login = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        json!({
            "email": "ada@example.test",
            "password": "synthetic preview passphrase 1"
        }),
    )
    .await;
    assert_eq!(bearer_login.0, StatusCode::OK, "{}", bearer_login.2);
    let session_token = bearer_login.2["token"].as_str().unwrap();

    let session = request(
        &app,
        Method::GET,
        "/api/v1/session",
        Some(session_token),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(session.0, StatusCode::OK);
    assert_eq!(session.2["data"]["operator"]["role"], "owner");
    assert_eq!(session.2["data"]["profile"]["name"], "Ada Lovelace");

    // Re-registering an already-active email returns identical 202 without modifying existing account.
    let repeat_active = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Ada Repeat",
            "email": "ada@example.test",
            "password": "another long passphrase here"
        }),
    )
    .await;
    assert_eq!(repeat_active.0, StatusCode::ACCEPTED);

    // Rejection flow clears password_hash and allows a future re-application.
    let second_submit = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Grace Hopper",
            "email": "grace@example.test",
            "password": "compiler preview passphrase"
        }),
    )
    .await;
    assert_eq!(second_submit.0, StatusCode::ACCEPTED);
    let pending_list = request(
        &app,
        Method::GET,
        "/api/v1/admin/registrations?status=pending",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    let grace_id = pending_list.2["data"][0]["id"].as_str().unwrap().to_owned();
    let rejected = request(
        &app,
        Method::POST,
        &format!("/api/v1/admin/registrations/{grace_id}/reject"),
        Some(ADMIN),
        None,
        json!({ "expected_revision": "1", "note": "Need team details" }),
    )
    .await;
    assert_eq!(rejected.0, StatusCode::OK);
    assert_eq!(rejected.2["data"]["status"], "rejected");
    let rejected_hash: Option<String> = sqlx::query_scalar(
        "SELECT password_hash FROM account_registration_requests WHERE id = $1::uuid",
    )
    .bind(&grace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(rejected_hash.is_none());

    // Grace can re-submit fresh after rejection.
    let resubmit = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Grace Hopper",
            "email": "grace@example.test",
            "password": "compiler preview passphrase 2"
        }),
    )
    .await;
    assert_eq!(resubmit.0, StatusCode::ACCEPTED);

    // Admin disables registration -> public /auth/config & POST /auth/registrations reflect disabled.
    let policy_saved = request(
        &app,
        Method::PUT,
        "/api/v1/admin/registration",
        Some(ADMIN),
        None,
        json!({ "mode": "disabled", "expected_revision": "1" }),
    )
    .await;
    assert_eq!(policy_saved.0, StatusCode::OK);
    assert_eq!(policy_saved.2["data"]["mode"], "disabled");
    assert_eq!(policy_saved.2["data"]["revision"], "2");

    let blocked = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Alan Turing",
            "email": "alan@example.test",
            "password": "bletchley preview passphrase"
        }),
    )
    .await;
    assert_eq!(blocked.0, StatusCode::FORBIDDEN);
    assert_eq!(blocked.2["error"]["type"], "registration_disabled");

    // Platform audit events capture both policy updates and review actions cleanly.
    let audit = request(
        &app,
        Method::GET,
        "/api/v1/admin/audit?limit=20",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(audit.0, StatusCode::OK);
    let actions: Vec<&str> = audit.2["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["action"].as_str())
        .collect();
    assert!(actions.contains(&"registration_approved"), "{actions:?}");
    assert!(actions.contains(&"registration_rejected"), "{actions:?}");
    assert!(actions.contains(&"registration_disabled"), "{actions:?}");
    let filtered = request(
        &app,
        Method::GET,
        "/api/v1/admin/audit?limit=1&search=approved&labels=action%3Aregistration_approved",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(filtered.0, StatusCode::OK);
    assert_eq!(filtered.2["data"][0]["action"], "registration_approved");
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn initial_installation_setup_creates_first_platform_admin_once(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    // Without password auth configured, setup_required stays false.
    let disabled_app = router(state.clone());
    let disabled_cfg = request(
        &disabled_app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(disabled_cfg.0, StatusCode::OK);
    assert_eq!(disabled_cfg.2["password_login"], false);
    assert_eq!(disabled_cfg.2["setup_required"], false);

    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let app = router(state.clone());

    // Blank deployment with password auth enabled advertises setup_required = true.
    let initial_cfg = request(
        &app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(initial_cfg.0, StatusCode::OK);
    assert_eq!(initial_cfg.2["password_login"], true);
    assert_eq!(initial_cfg.2["setup_required"], true);

    // Wrong Origin is rejected with 403.
    let bad_origin = request(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some(ADMIN),
        Some("https://evil.example.test"),
        json!({
            "name": "Founder",
            "email": "founder@example.test",
            "password": "initial admin passphrase 123"
        }),
    )
    .await;
    assert_eq!(bad_origin.0, StatusCode::FORBIDDEN);

    // Wrong administrator Bearer token is rejected with 401.
    let bad_token = request(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some("wrong-admin-token"),
        Some("https://niu.example.test"),
        json!({
            "name": "Founder",
            "email": "founder@example.test",
            "password": "initial admin passphrase 123"
        }),
    )
    .await;
    assert_eq!(bad_token.0, StatusCode::UNAUTHORIZED);
    assert_eq!(bad_token.2["error"]["type"], "invalid_installation_token");

    // Short password is rejected with 400.
    let short_pw = request(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some(ADMIN),
        Some("https://niu.example.test"),
        json!({
            "name": "Founder",
            "email": "founder@example.test",
            "password": "short77"
        }),
    )
    .await;
    assert_eq!(short_pw.0, StatusCode::BAD_REQUEST);

    // Valid setup succeeds with 201, sets HttpOnly cookie, and activates platform admin mode.
    let created = request(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some(ADMIN),
        Some("https://niu.example.test"),
        json!({
            "name": "Founder Admin",
            "email": "Founder@Example.test",
            "password": "initial admin passphrase 123"
        }),
    )
    .await;
    assert_eq!(created.0, StatusCode::CREATED);
    assert_eq!(created.1["cache-control"], "no-store");
    let cookie = created.1["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("__Host-niu_member_session="));
    assert!(cookie.contains("HttpOnly"));
    assert!(
        created.2["data"]["session"]["operator_id"]
            .as_str()
            .is_some()
    );

    // Config now reports setup_required = false.
    let after_cfg = request(
        &app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(after_cfg.0, StatusCode::OK);
    assert_eq!(after_cfg.2["setup_required"], false);

    // Subsequent setup calls short-circuit with 409 Conflict EVEN with a wrong token (no token oracle!).
    let repeat = request(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some("wrong-probe-token"),
        None,
        json!({
            "name": "Second Admin",
            "email": "second@example.test",
            "password": "another admin passphrase 456"
        }),
    )
    .await;
    assert_eq!(repeat.0, StatusCode::CONFLICT);
    assert_eq!(
        repeat.2["error"]["type"],
        "installation_already_initialized"
    );

    // Verify the newly issued browser cookie grants active platform_admin immediately.
    let cookie_pair = cookie.split(';').next().unwrap();
    let session_req = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/session")
        .header("origin", "https://niu.example.test")
        .header("cookie", cookie_pair)
        .body(Body::empty())
        .unwrap();
    let session_res = app.clone().oneshot(session_req).await.unwrap();
    assert_eq!(session_res.status(), StatusCode::OK);
    let session_bytes = to_bytes(session_res.into_body(), 16384).await.unwrap();
    let session_body: Value = serde_json::from_slice(&session_bytes).unwrap();
    assert_eq!(session_body["data"]["kind"], "operator");
    assert_eq!(session_body["data"]["permissions"]["platform_admin"], true);
    assert_eq!(session_body["data"]["admin_mode"]["available"], true);
    assert_eq!(session_body["data"]["admin_mode"]["enabled"], true);
    assert_eq!(session_body["data"]["profile"]["name"], "Founder Admin");
    assert_eq!(
        session_body["data"]["profile"]["email"],
        "founder@example.test"
    );

    // Verify ordinary email+password sign-in works for the new admin account.
    let login_res = request(
        &app,
        Method::POST,
        "/api/v1/auth/browser/login",
        None,
        Some("https://niu.example.test"),
        json!({
            "email": "founder@example.test",
            "password": "initial admin passphrase 123"
        }),
    )
    .await;
    assert_eq!(login_res.0, StatusCode::OK);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn atomic_customer_onboarding_and_member_creation_roll_back_on_duplicate_email_and_accept_8_char_passwords(
    pool: PgPool,
) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let app = router(state.clone());

    let currency_res = request(
        &app,
        Method::PUT,
        "/api/v1/admin/currency",
        Some(ADMIN),
        None,
        json!({ "currency": "USD" }),
    )
    .await;
    assert_eq!(currency_res.0, StatusCode::OK, "{}", currency_res.2);

    async fn idempotent_request(
        app: &Router,
        method: Method,
        path: &str,
        idempotency_key: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {ADMIN}"))
            .header("origin", "https://niu.example.test");
        if let Some(key) = idempotency_key {
            req = req.header("idempotency-key", key);
        }
        let res = app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 32768).await.unwrap();
        let payload = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, payload)
    }

    // 1. 7-character password fails with 400 and commits zero rows.
    let too_short = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/admin/customers",
        Some("tiwater-short"),
        json!({
            "name": "Short Pw Org",
            "account_kind": "organization",
            "create_default_workspace": true,
            "owner": {
                "name": "Short Owner",
                "email": "short@tiwater.test",
                "password": "7-chars"
            }
        }),
    )
    .await;
    assert_eq!(too_short.0, StatusCode::BAD_REQUEST, "{}", too_short.1);
    let short_org_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM organizations WHERE name = 'Short Pw Org'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(short_org_count, 0);

    // 2. 8-character password succeeds atomically in a single transaction, creating
    //    organization + customer_balance_account + Default workspace + owner + credential + trial credit.
    let tiwater_payload = json!({
        "name": "Tiwater",
        "account_kind": "organization",
        "create_default_workspace": true,
        "owner": {
            "name": "Tiwater Owner",
            "email": "Owner@Tiwater.test",
            "password": "Secret88"
        },
        "trial_credit_nanos": "5000000000"
    });
    let created = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/admin/customers",
        Some("onboard-tiwater-1"),
        tiwater_payload.clone(),
    )
    .await;
    assert_eq!(created.0, StatusCode::CREATED, "{}", created.1);
    let data = &created.1["data"];
    let org_id = data["id"].as_str().unwrap().to_owned();
    let workspace_id = data["workspace_id"].as_str().unwrap().to_owned();
    let owner_id = data["owner_id"].as_str().unwrap().to_owned();
    assert_eq!(data["name"], "Tiwater");
    assert_eq!(data["slug"], "tiwater");
    assert_eq!(data["workspace_name"], "Default");
    assert_eq!(data["owner_email"], "owner@tiwater.test");
    assert_eq!(data["trial_credit_nanos"], "5000000000");

    // Owner can immediately sign in with the 8-character password.
    let owner_login = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        json!({ "email": "owner@tiwater.test", "password": "Secret88" }),
    )
    .await;
    assert_eq!(owner_login.0, StatusCode::OK, "{}", owner_login.2);

    // 3. Replaying the exact Idempotency-Key returns the identical result without double-crediting.
    let replay = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/admin/customers",
        Some("onboard-tiwater-1"),
        tiwater_payload,
    )
    .await;
    assert_eq!(replay.0, StatusCode::CREATED, "{}", replay.1);
    assert_eq!(replay.1, created.1);
    let balance_nanos: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(amount_nanos), 0)::bigint FROM customer_balance_entries WHERE organization_id = $1::uuid",
    )
    .bind(&org_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(balance_nanos, 5_000_000_000);

    // Reusing the same Idempotency-Key with a different payload returns 409 Conflict.
    let mismatched_replay = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/admin/customers",
        Some("onboard-tiwater-1"),
        json!({ "name": "Different Customer" }),
    )
    .await;
    assert_eq!(mismatched_replay.0, StatusCode::CONFLICT);

    // 4. Duplicate owner email fails with 409 registration_email_exists AND rolls back 100%
    //    (zero orphan organization, workspace, or operator rows).
    let duplicate_customer = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/admin/customers",
        Some("onboard-duplicate-email"),
        json!({
            "name": "Half Created Should Never Exist",
            "account_kind": "organization",
            "create_default_workspace": true,
            "owner": {
                "name": "Duplicate Email Owner",
                "email": "OWNER@tiwater.test",
                "password": "Secret88"
            },
            "trial_credit_nanos": "1000000000"
        }),
    )
    .await;
    assert_eq!(
        duplicate_customer.0,
        StatusCode::CONFLICT,
        "{}",
        duplicate_customer.1
    );
    assert_eq!(
        duplicate_customer.1["error"]["type"],
        "registration_email_exists"
    );
    let orphan_orgs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM organizations WHERE name = 'Half Created Should Never Exist'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let orphan_ops: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_operators WHERE name = 'Duplicate Email Owner'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(orphan_orgs, 0);
    assert_eq!(orphan_ops, 0);

    // 5. POST /api/v1/members with inline email + password rolls back on duplicate email
    //    and commits atomically on unique email.
    let dup_member = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/members",
        Some("dup-member-1"),
        json!({
            "organization_id": org_id,
            "project_id": workspace_id,
            "name": "Colliding Teammate",
            "role": "admin",
            "issue_session": false,
            "email": "owner@tiwater.test",
            "password": "Secret88"
        }),
    )
    .await;
    assert_eq!(dup_member.0, StatusCode::CONFLICT, "{}", dup_member.1);
    assert_eq!(dup_member.1["error"]["type"], "registration_email_exists");
    let colliding_ops: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_operators WHERE name = 'Colliding Teammate'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(colliding_ops, 0);

    let ok_member = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/members",
        Some("ok-member-1"),
        json!({
            "organization_id": org_id,
            "project_id": workspace_id,
            "name": "Atomic Teammate",
            "role": "admin",
            "issue_session": false,
            "email": "teammate@tiwater.test",
            "password": "TeamPass"
        }),
    )
    .await;
    assert_eq!(ok_member.0, StatusCode::CREATED, "{}", ok_member.1);
    let teammate_login = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some("https://niu.example.test"),
        json!({ "email": "teammate@tiwater.test", "password": "TeamPass" }),
    )
    .await;
    assert_eq!(teammate_login.0, StatusCode::OK, "{}", teammate_login.2);

    // 6. Exact regression test for the legacy "Tiwater" partial-setup bug:
    //    PUT /api/v1/members/{operator}/password with expected_revision = 0 succeeds on an
    //    unconfigured member (returning revision = 1), and returns registration_email_exists
    //    (never opaque conflict) if given an email already owned by another account.
    let legacy_member = idempotent_request(
        &app,
        Method::POST,
        "/api/v1/members",
        Some("legacy-member-1"),
        json!({
            "organization_id": org_id,
            "name": "Legacy Passwordless Owner",
            "role": "owner",
            "issue_session": false
        }),
    )
    .await;
    assert_eq!(legacy_member.0, StatusCode::CREATED, "{}", legacy_member.1);
    let legacy_id = legacy_member.1["operator"]["id"].as_str().unwrap();

    let email_collision = idempotent_request(
        &app,
        Method::PUT,
        &format!("/api/v1/members/{legacy_id}/password"),
        None,
        json!({
            "email": "owner@tiwater.test",
            "password": "Retry888",
            "expected_revision": 0
        }),
    )
    .await;
    assert_eq!(
        email_collision.0,
        StatusCode::CONFLICT,
        "{}",
        email_collision.1
    );
    assert_eq!(
        email_collision.1["error"]["type"],
        "registration_email_exists"
    );

    let retry_zero_rev = idempotent_request(
        &app,
        Method::PUT,
        &format!("/api/v1/members/{legacy_id}/password"),
        None,
        json!({
            "email": "recovered@tiwater.test",
            "password": "Retry888",
            "expected_revision": 0
        }),
    )
    .await;
    assert_eq!(retry_zero_rev.0, StatusCode::OK, "{}", retry_zero_rev.1);
    assert_eq!(retry_zero_rev.1, json!({ "revision": 1 }));
    assert_ne!(legacy_id, owner_id);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn administrator_issued_reset_link_is_scoped_single_use_and_revokes_sessions(pool: PgPool) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let make_member = |name: &'static str| {
        let store = store.clone();
        async move {
            store
                .create_operator(
                    OperatorScope {
                        organization_id: scope.organization_id,
                        project_id: Some(scope.project_id),
                    },
                    name,
                    OperatorRole::Viewer,
                    3600,
                    OperatorAuditActor::Installation,
                )
                .await
                .unwrap()
        }
    };
    let member = make_member("Reset viewer").await;
    let unconfigured = make_member("Reset unconfigured").await;
    let foreign_organization = Uuid::new_v4();
    sqlx::query("INSERT INTO organizations(id,name) VALUES($1,'Foreign reset organization')")
        .bind(foreign_organization)
        .execute(&pool)
        .await
        .unwrap();
    let foreign_owner = store
        .create_operator(
            OperatorScope {
                organization_id: foreign_organization,
                project_id: None,
            },
            "Foreign reset owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let password_path = format!("/api/v1/members/{}/password", member.operator_id);
    let issue_path = format!("{password_path}/reset");
    assert_eq!(
        request(
            &app,
            Method::PUT,
            &password_path,
            Some(ADMIN),
            None,
            json!({"email":"reset@example.test","password":"synthetic first passphrase"}),
        )
        .await
        .0,
        StatusCode::OK
    );
    // Setting a password revokes the member's earlier sessions; sign in to hold a live one.
    let signed_in = request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        json!({"email":"reset@example.test","password":"synthetic first passphrase"}),
    )
    .await;
    assert_eq!(signed_in.0, StatusCode::OK);
    let live_token = signed_in.2["token"].as_str().unwrap().to_owned();

    // Issuing is a management action: anonymous, foreign-scope and self-service callers are refused.
    for (credential, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(foreign_owner.token.as_str()), StatusCode::NOT_FOUND),
        (Some(live_token.as_str()), StatusCode::FORBIDDEN),
    ] {
        let denied = request(
            &app,
            Method::POST,
            &issue_path,
            credential,
            None,
            Value::Null,
        )
        .await;
        assert_eq!(denied.0, expected);
        assert!(denied.2.get("token").is_none());
    }
    // A member without password sign-in has nothing to reset.
    assert_eq!(
        request(
            &app,
            Method::POST,
            &format!(
                "/api/v1/members/{}/password/reset",
                unconfigured.operator_id
            ),
            Some(ADMIN),
            None,
            Value::Null,
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let first = request(
        &app,
        Method::POST,
        &issue_path,
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(first.0, StatusCode::CREATED);
    assert_eq!(first.1["cache-control"], "no-store");
    let first_token = first.2["token"].as_str().unwrap().to_owned();
    assert!(first_token.starts_with("niu_reset_"));
    assert!(first.2["expires_at_unix"].as_i64().unwrap() > 0);
    // Only a digest is stored.
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM member_password_reset_tokens WHERE operator_id=$1",
    )
    .bind(member.operator_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, 1);

    // Re-issuing replaces the earlier unredeemed link.
    let second = request(
        &app,
        Method::POST,
        &issue_path,
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    let second_token = second.2["token"].as_str().unwrap().to_owned();
    assert_ne!(first_token, second_token);
    let reset_path = "/api/v1/auth/password/reset";
    let invalid_link = request(
        &app,
        Method::POST,
        reset_path,
        None,
        None,
        json!({"token":first_token,"password":"synthetic replacement passphrase"}),
    )
    .await;
    assert_eq!(invalid_link.0, StatusCode::BAD_REQUEST);
    assert_eq!(invalid_link.1["cache-control"], "no-store");
    // Malformed and unknown secrets are indistinguishable from a replaced one.
    for token in [
        "not-a-reset-token".to_owned(),
        format!("niu_reset_{}", "0".repeat(64)),
    ] {
        let rejected = request(
            &app,
            Method::POST,
            reset_path,
            None,
            None,
            json!({"token":token,"password":"synthetic replacement passphrase"}),
        )
        .await;
        assert_eq!(rejected.0, StatusCode::BAD_REQUEST);
        assert_eq!(rejected.2, invalid_link.2);
    }
    // A password-policy failure does not consume the link.
    assert_eq!(
        request(
            &app,
            Method::POST,
            reset_path,
            None,
            None,
            json!({"token":second_token,"password":"short"}),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    // The member is still signed in before redemption.
    assert_eq!(
        request(
            &app,
            Method::GET,
            "/api/v1/session",
            Some(&live_token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );

    let redeemed = request(
        &app,
        Method::POST,
        reset_path,
        None,
        None,
        json!({"token":second_token,"password":"synthetic replacement passphrase"}),
    )
    .await;
    assert_eq!(redeemed.0, StatusCode::OK);
    assert_eq!(redeemed.2, json!({"sign_in_required":true}));
    // Every existing session ends; the old password stops working and the new one signs in.
    assert_eq!(
        request(
            &app,
            Method::GET,
            "/api/v1/session",
            Some(&live_token),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            None,
            json!({"email":"reset@example.test","password":"synthetic first passphrase"}),
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            None,
            json!({"email":"reset@example.test","password":"synthetic replacement passphrase"}),
        )
        .await
        .0,
        StatusCode::OK
    );
    // A spent link cannot be replayed.
    assert_eq!(
        request(
            &app,
            Method::POST,
            reset_path,
            None,
            None,
            json!({"token":second_token,"password":"synthetic replay passphrase"}),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let events: Vec<(String,)> = sqlx::query_as(
        "SELECT action FROM operator_audit_events WHERE target_operator_id=$1 AND action IN ('password_reset_issued','password_changed') ORDER BY created_at, id",
    )
    .bind(member.operator_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    let issued = events
        .iter()
        .filter(|event| event.0 == "password_reset_issued")
        .count();
    assert_eq!(issued, 2);
    // An expired link is refused even though its secret is otherwise valid.
    let third = request(
        &app,
        Method::POST,
        &issue_path,
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    let third_token = third.2["token"].as_str().unwrap().to_owned();
    sqlx::query("UPDATE member_password_reset_tokens SET expires_at_unix = extract(epoch FROM now())::bigint - 1 WHERE operator_id=$1 AND used_at IS NULL")
        .bind(member.operator_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(
            &app,
            Method::POST,
            reset_path,
            None,
            None,
            json!({"token":third_token,"password":"synthetic late passphrase"}),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn self_service_and_admin_email_password_reset_uses_resend_and_never_enumerates(
    pool: PgPool,
) {
    use axum::routing::post as axum_post;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct MockResend {
        sent: Arc<Mutex<Vec<Value>>>,
        status: Arc<Mutex<StatusCode>>,
    }
    let mock = MockResend {
        sent: Arc::new(Mutex::new(Vec::new())),
        status: Arc::new(Mutex::new(StatusCode::OK)),
    };
    let mock_router = Router::new()
        .route(
            "/emails",
            axum_post(
                |axum::extract::State(cap): axum::extract::State<MockResend>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let status = *cap.status.lock().unwrap();
                    if status.is_success() {
                        cap.sent.lock().unwrap().push(body);
                    }
                    status
                },
            ),
        )
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let member = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Email reset member",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();

    // Without mailer configured, capability is false and /forgot returns 501.
    let no_mail_app = router(state.clone());
    let cfg_off = request(
        &no_mail_app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(cfg_off.0, StatusCode::OK);
    assert_eq!(cfg_off.2["password_reset_email"], false);
    let forgot_off = request(
        &no_mail_app,
        Method::POST,
        "/api/v1/auth/password/forgot",
        None,
        None,
        json!({"email": "anyone@example.test"}),
    )
    .await;
    assert_eq!(forgot_off.0, StatusCode::NOT_IMPLEMENTED);

    // Enable mock Resend mailer.
    state.email = Some(Arc::new(crate::email::Mailer::for_test(
        format!("http://{addr}/emails"),
        "re_test_key".to_owned(),
        "Niu <no-reply@niu.io>".to_owned(),
    )));
    let app = router(state);
    let cfg_on = request(
        &app,
        Method::GET,
        "/api/v1/auth/config",
        None,
        None,
        Value::Null,
    )
    .await;
    assert_eq!(cfg_on.2["password_reset_email"], true);

    assert_eq!(
        request(
            &app,
            Method::PUT,
            &format!("/api/v1/members/{}/password", member.operator_id),
            Some(ADMIN),
            None,
            json!({"email": "email-reset@example.test", "password": "synthetic initial passphrase"}),
        )
        .await
        .0,
        StatusCode::OK
    );

    // Unknown email gets the exact same 202 and sends zero emails.
    let unknown = request(
        &app,
        Method::POST,
        "/api/v1/auth/password/forgot",
        None,
        None,
        json!({"email": "nobody@example.test"}),
    )
    .await;
    assert_eq!(unknown.0, StatusCode::ACCEPTED);
    assert_eq!(unknown.2, json!({"status": "accepted"}));
    assert_eq!(unknown.1["cache-control"], "no-store");
    assert!(mock.sent.lock().unwrap().is_empty());

    // Active account gets the same 202 and receives a working single-use reset link.
    let known = request(
        &app,
        Method::POST,
        "/api/v1/auth/password/forgot",
        None,
        None,
        json!({"email": "EMAIL-RESET@example.test"}),
    )
    .await;
    assert_eq!(known.0, StatusCode::ACCEPTED);
    assert_eq!(known.2, unknown.2);
    let sent = mock.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["to"], json!(["email-reset@example.test"]));
    let text = sent[0]["text"].as_str().unwrap();
    let prefix = "https://niu.example.test/reset-password#token=";
    let start = text.find(prefix).unwrap() + prefix.len();
    let emailed_token: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    assert!(emailed_token.starts_with("niu_reset_"));

    // Redeem the emailed link and sign in with the new password.
    let redeemed = request(
        &app,
        Method::POST,
        "/api/v1/auth/password/reset",
        None,
        None,
        json!({"token": emailed_token, "password": "synthetic emailed replacement"}),
    )
    .await;
    assert_eq!(redeemed.0, StatusCode::OK);
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            None,
            json!({"email": "email-reset@example.test", "password": "synthetic emailed replacement"}),
        )
        .await
        .0,
        StatusCode::OK
    );

    // Admin can also trigger send_email=true directly.
    let admin_emailed = request(
        &app,
        Method::POST,
        &format!("/api/v1/members/{}/password/reset", member.operator_id),
        Some(ADMIN),
        None,
        json!({"send_email": true}),
    )
    .await;
    assert_eq!(admin_emailed.0, StatusCode::CREATED);
    assert_eq!(admin_emailed.2["emailed"], true);
    assert_eq!(mock.sent.lock().unwrap().len(), 2);

    // Upstream delivery failure returns 503 and rolls back the unmailed token.
    *mock.status.lock().unwrap() = StatusCode::BAD_GATEWAY;
    let failed = request(
        &app,
        Method::POST,
        "/api/v1/auth/password/forgot",
        None,
        None,
        json!({"email": "email-reset@example.test"}),
    )
    .await;
    assert_eq!(failed.0, StatusCode::SERVICE_UNAVAILABLE);
    let unredeemed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM member_password_reset_tokens WHERE operator_id=$1 AND used_at IS NULL",
    )
    .bind(member.operator_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unredeemed, 0);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn registration_lifecycle_emails_receipt_approval_and_rejection_without_enumeration(
    pool: PgPool,
) {
    #[derive(Clone)]
    struct MockResend {
        sent: Arc<Mutex<Vec<Value>>>,
        status: Arc<Mutex<StatusCode>>,
    }
    let mock = MockResend {
        sent: Arc::new(Mutex::new(Vec::new())),
        status: Arc::new(Mutex::new(StatusCode::OK)),
    };
    let resend_app = Router::new()
        .route(
            "/emails",
            axum::routing::post(
                |axum::extract::State(m): axum::extract::State<MockResend>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let status = *m.status.lock().unwrap();
                    if status.is_success() {
                        m.sent.lock().unwrap().push(body);
                    }
                    status
                },
            ),
        )
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, resend_app).await;
    });

    let mut state = test_state(Some(ADMIN.to_owned()), pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    state.email = Some(Arc::new(crate::email::Mailer::for_test(
        format!("http://{addr}/emails"),
        "re_test_key".to_owned(),
        "Niu <no-reply@niu.io>".to_owned(),
    )));
    let app = router(state);

    // Enable approval_required registration policy.
    let policy = request(
        &app,
        Method::GET,
        "/api/v1/admin/registration",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(policy.0, StatusCode::OK);
    let rev = policy.2["data"]["revision"].as_str().unwrap().to_string();
    assert_eq!(
        request(
            &app,
            Method::PUT,
            "/api/v1/admin/registration",
            Some(ADMIN),
            None,
            json!({"mode": "approval_required", "expected_revision": rev}),
        )
        .await
        .0,
        StatusCode::OK
    );

    // First submission creates a request and sends one receipt email.
    let submit1 = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Ada Lovelace",
            "email": "ada-reg@example.test",
            "password": "synthetic registration passphrase",
            "organization_name": "Analytical Engine"
        }),
    )
    .await;
    assert_eq!(submit1.0, StatusCode::ACCEPTED);
    assert_eq!(mock.sent.lock().unwrap().len(), 1);
    assert_eq!(
        mock.sent.lock().unwrap()[0]["to"],
        json!(["ada-reg@example.test"])
    );

    // Duplicate submission returns identical 202 and does NOT send another email (anti-enumeration).
    let submit_dup = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Ada Duplicate",
            "email": "ada-reg@example.test",
            "password": "synthetic registration passphrase"
        }),
    )
    .await;
    assert_eq!(submit_dup.0, StatusCode::ACCEPTED);
    assert_eq!(submit_dup.2, submit1.2);
    assert_eq!(mock.sent.lock().unwrap().len(), 1);

    // Submit a second applicant to test rejection email.
    let submit2 = request(
        &app,
        Method::POST,
        "/api/v1/auth/registrations",
        None,
        Some("https://niu.example.test"),
        json!({
            "name": "Bob Applicant",
            "email": "bob-reg@example.test",
            "password": "synthetic registration passphrase 2"
        }),
    )
    .await;
    assert_eq!(submit2.0, StatusCode::ACCEPTED);
    assert_eq!(mock.sent.lock().unwrap().len(), 2);

    // List pending registrations and approve Ada, reject Bob.
    let queue = request(
        &app,
        Method::GET,
        "/api/v1/admin/registrations?status=pending",
        Some(ADMIN),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(queue.0, StatusCode::OK);
    let rows = queue.2["data"].as_array().unwrap();
    let ada = rows
        .iter()
        .find(|r| r["email"] == "ada-reg@example.test")
        .unwrap();
    let bob = rows
        .iter()
        .find(|r| r["email"] == "bob-reg@example.test")
        .unwrap();

    let approved = request(
        &app,
        Method::POST,
        &format!(
            "/api/v1/admin/registrations/{}/approve",
            ada["id"].as_str().unwrap()
        ),
        Some(ADMIN),
        None,
        json!({"expected_revision": ada["revision"].as_str().unwrap()}),
    )
    .await;
    assert_eq!(approved.0, StatusCode::OK, "{}", approved.2);
    assert_eq!(approved.2["notification_sent"], true);

    let rejected = request(
        &app,
        Method::POST,
        &format!(
            "/api/v1/admin/registrations/{}/reject",
            bob["id"].as_str().unwrap()
        ),
        Some(ADMIN),
        None,
        json!({
            "expected_revision": bob["revision"].as_str().unwrap(),
            "note": "Internal-only admin screening note"
        }),
    )
    .await;
    assert_eq!(rejected.0, StatusCode::OK, "{}", rejected.2);
    assert_eq!(rejected.2["notification_sent"], true);

    let emails = mock.sent.lock().unwrap().clone();
    assert_eq!(emails.len(), 4);
    assert_eq!(emails[2]["to"], json!(["ada-reg@example.test"]));
    assert!(
        emails[2]["text"]
            .as_str()
            .unwrap()
            .contains("https://niu.example.test/login")
    );
    assert_eq!(emails[3]["to"], json!(["bob-reg@example.test"]));
    assert!(
        !emails[3]["text"]
            .as_str()
            .unwrap()
            .contains("Internal-only admin screening note")
    );
}
